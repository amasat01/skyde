//! The host aliases of the user's ssh config, for `GET /api/hosts`.

use std::path::{Path, PathBuf};

use axum::Json;
use axum::extract::State;
use axum::routing::get;
use serde_json::{Value, json};
use skyde_core::Host;
use std::sync::Arc;

/// How many levels of `Include` are followed: a loop of includes must not recurse forever.
const MAX_INCLUDE_DEPTH: usize = 5;

/// The route `GET /api/hosts`: `{hosts: [alias, ...]}` from `~/.ssh/config`.
pub fn routes() -> axum::Router<Arc<Host>> {
    axum::Router::new().route("/api/hosts", get(hosts))
}

async fn hosts(State(_host): State<Arc<Host>>) -> Json<Value> {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default();
    let config = home.join(".ssh/config");
    let found = tokio::task::spawn_blocking(move || ssh_hosts(&config, &home, 0))
        .await
        .unwrap_or_default();
    Json(json!({ "hosts": found }))
}

/// One `Host` block of an ssh config: the patterns it applies to and its options in file order.
/// Options before the first `Host` line form a block that applies to every host.
#[derive(Debug, Default)]
struct Block {
    patterns: Vec<String>,
    options: Vec<(String, Vec<String>)>,
}

/// The blocks of `path`, `Include`d files followed in place (relative ones are taken from the
/// folder of `path`). A file that cannot be read has no blocks. A `Match` line opens a block that
/// applies to no host: its conditions are not evaluated.
fn blocks(path: &Path, home: &Path, depth: usize) -> Vec<Block> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut found = vec![Block {
        patterns: vec!["*".into()],
        options: Vec::new(),
    }];
    for line in text.lines() {
        let Some((keyword, words)) = split_line(line) else {
            continue;
        };
        match keyword.to_ascii_lowercase().as_str() {
            "host" => found.push(Block {
                patterns: words,
                options: Vec::new(),
            }),
            "match" => found.push(Block::default()),
            "include" if depth < MAX_INCLUDE_DEPTH => {
                for pattern in words {
                    for file in expand(&pattern, path, home) {
                        found.extend(blocks(&file, home, depth + 1));
                    }
                }
            }
            "include" => {}
            _ => {
                if let Some(block) = found.last_mut() {
                    block.options.push((keyword.to_ascii_lowercase(), words));
                }
            }
        }
    }
    found
}

/// The aliases a `Host` line of `path` names, followed into `Include`d files; patterns (`*`, `?`,
/// `!`) are not aliases and are skipped. A file that cannot be read has no hosts. Each alias is
/// listed once, in order of appearance.
#[must_use]
pub fn ssh_hosts(path: &Path, home: &Path, depth: usize) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    blocks(path, home, depth)
        .into_iter()
        .skip(1) // the leading block of options before any `Host` line
        .flat_map(|block| block.patterns)
        .filter(|alias| !is_pattern(alias) && seen.insert(alias.clone()))
        .collect()
}

/// What connecting to one alias needs, as the config states it (first value of an option wins,
/// as in OpenSSH; `IdentityFile` accumulates).
#[derive(Debug, PartialEq)]
pub struct Settings {
    /// The machine to connect to (`HostName`, else the alias itself).
    pub hostname: String,
    /// The port (default 22).
    pub port: u16,
    /// The login name (`User`, else the local user's).
    pub user: String,
    /// The private key files to offer, in order; the usual `~/.ssh/id_*` when none is named.
    pub identity_files: Vec<PathBuf>,
    /// The authentication methods to try, in order (default: publickey, keyboard-interactive,
    /// password).
    pub methods: Vec<String>,
    /// The file the host's key must be listed in.
    pub known_hosts: PathBuf,
}

/// The settings of `alias` in the config at `path` (`~/.ssh/config` of `home`).
#[must_use]
pub fn settings(alias: &str, path: &Path, home: &Path) -> Settings {
    let matching: Vec<Block> = blocks(path, home, 0)
        .into_iter()
        .filter(|block| applies(&block.patterns, alias))
        .collect();
    let options = || matching.iter().flat_map(|block| block.options.iter());
    let first = |key: &str| {
        options()
            .find(|(name, words)| name == key && !words.is_empty())
            .map(|(_, words)| words.join(" "))
    };
    let tilde = |text: &str| match text.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None => PathBuf::from(text),
    };
    let mut identity_files: Vec<PathBuf> = options()
        .filter(|(name, _)| name == "identityfile")
        .flat_map(|(_, words)| words.iter().map(|word| tilde(word)))
        .collect();
    if identity_files.is_empty() {
        let usual = ["id_rsa", "id_ecdsa", "id_ed25519"];
        identity_files = usual
            .iter()
            .map(|name| home.join(".ssh").join(name))
            .collect();
    }
    let mut methods: Vec<String> = first("preferredauthentications").map_or_else(
        || {
            vec![
                "publickey".into(),
                "keyboard-interactive".into(),
                "password".into(),
            ]
        },
        |list| {
            list.split(',')
                .map(|method| method.trim().to_owned())
                .collect()
        },
    );
    if first("pubkeyauthentication").is_some_and(|value| value.eq_ignore_ascii_case("no")) {
        methods.retain(|method| method != "publickey");
    }
    Settings {
        hostname: first("hostname").unwrap_or_else(|| alias.to_owned()),
        port: first("port")
            .and_then(|port| port.parse().ok())
            .unwrap_or(22),
        user: first("user").unwrap_or_else(local_user),
        identity_files,
        methods,
        known_hosts: first("userknownhostsfile")
            .and_then(|files| files.split_whitespace().next().map(str::to_owned))
            .map_or_else(|| home.join(".ssh/known_hosts"), |file| tilde(&file)),
    }
}

/// The name of the user this host runs as.
fn local_user() -> String {
    ["USER", "LOGNAME"]
        .iter()
        .find_map(|name| std::env::var(name).ok().filter(|user| !user.is_empty()))
        .unwrap_or_else(|| "root".to_owned())
}

/// Whether a block with `patterns` applies to `alias`: one pattern matches it and no `!`
/// pattern does.
fn applies(patterns: &[String], alias: &str) -> bool {
    let negated = |pattern: &String| {
        pattern
            .strip_prefix('!')
            .is_some_and(|rest| wildcard(rest, alias))
    };
    patterns.iter().any(|pattern| wildcard(pattern, alias)) && !patterns.iter().any(negated)
}

/// Whether `text` matches `pattern`, where `*` is any run of characters and `?` any one.
fn wildcard(pattern: &str, text: &str) -> bool {
    let (pattern, text): (Vec<char>, Vec<char>) =
        (pattern.chars().collect(), text.chars().collect());
    // reachable[j]: the pattern read so far matches the first j characters of the text
    let mut reachable = vec![false; text.len() + 1];
    reachable[0] = true;
    for symbol in pattern {
        let mut next = vec![false; text.len() + 1];
        next[0] = symbol == '*' && reachable[0];
        for j in 1..=text.len() {
            next[j] = match symbol {
                '*' => next[j - 1] || reachable[j],
                '?' => reachable[j - 1],
                c => reachable[j - 1] && text[j - 1] == c,
            };
        }
        reachable = next;
    }
    reachable[text.len()]
}

/// A config line as its keyword and arguments: the keyword ends at white space or `=`, one `=`
/// may separate it from the arguments, and a `#` starts a comment. `None` for an empty line.
fn split_line(line: &str) -> Option<(String, Vec<String>)> {
    let content = line.split('#').next().unwrap_or_default().trim();
    let end = content
        .find(|c: char| c.is_whitespace() || c == '=')
        .unwrap_or(content.len());
    let (keyword, rest) = content.split_at(end);
    if keyword.is_empty() {
        return None;
    }
    let rest = rest.trim_start();
    let rest = rest.strip_prefix('=').unwrap_or(rest);
    Some((
        keyword.to_owned(),
        rest.split_whitespace().map(str::to_owned).collect(),
    ))
}

fn is_pattern(alias: &str) -> bool {
    alias.contains(['*', '?', '!'])
}

/// The files an `Include` pattern names, sorted; `~` is the home folder and a relative pattern
/// starts at the folder of the including file.
fn expand(pattern: &str, including: &Path, home: &Path) -> Vec<PathBuf> {
    let pattern = match pattern.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None => PathBuf::from(pattern),
    };
    let full = if pattern.is_absolute() {
        pattern
    } else {
        including.parent().unwrap_or(Path::new("")).join(pattern)
    };
    let Some(full) = full.to_str() else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = glob::glob(full)
        .map(|paths| paths.filter_map(std::result::Result::ok).collect())
        .unwrap_or_default();
    files.sort();
    files
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a broken fixture fails the test loudly")]

    use super::*;

    fn plant(dir: &Path, name: &str, text: &str) -> PathBuf {
        let path = dir.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        path
    }

    #[test]
    fn aliases_come_from_host_lines_without_patterns_comments_or_repeats() {
        let dir = tempfile::tempdir().unwrap();
        let config = plant(
            dir.path(),
            "config",
            "Host alpha beta # note\nHost *\n\tHost\tgamma\nhost=delta\nHost = eps\nHost !skip alpha a?\n\
             # Host hidden\nHostName 1.2.3.4\n",
        );
        assert_eq!(
            ssh_hosts(&config, dir.path(), 0),
            ["alpha", "beta", "gamma", "delta", "eps"]
        );
    }

    #[test]
    fn include_follows_relative_absolute_tilde_and_wildcard_paths_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        plant(home, "conf.d/b.conf", "Host from-b\n");
        plant(home, "conf.d/a.conf", "Host from-a\n");
        plant(home, "abs.conf", "Host from-abs\n");
        plant(home, "tilde.conf", "Host from-tilde\n");
        let config = plant(
            home,
            ".ssh/config",
            &format!(
                "Host first\nInclude ../conf.d/*.conf\nInclude {}\nInclude ~/tilde.conf\nInclude missing\nHost last\n",
                home.join("abs.conf").display()
            ),
        );
        assert_eq!(
            ssh_hosts(&config, home, 0),
            [
                "first",
                "from-a",
                "from-b",
                "from-abs",
                "from-tilde",
                "last"
            ]
        );
    }

    #[test]
    fn a_loop_of_includes_stops_at_the_depth_limit() {
        let dir = tempfile::tempdir().unwrap();
        let config = plant(dir.path(), "loop.conf", "Host once\nInclude loop.conf\n");
        assert_eq!(ssh_hosts(&config, dir.path(), 0), ["once"]);
    }

    #[test]
    fn a_missing_config_lists_no_host() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            ssh_hosts(&dir.path().join("none"), dir.path(), 0),
            Vec::<String>::new()
        );
    }

    #[test]
    fn the_settings_of_an_alias_take_the_first_value_and_every_identity_file() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let config = plant(
            home,
            ".ssh/config",
            "Host box\n\tHostName=10.0.0.5\n  Port 2222\n  User demo\n  IdentityFile ~/.ssh/a\n\
             Host *\n  Port 9\n  User other\n  IdentityFile /k/b\n  PreferredAuthentications password\n\
             \x20 PubkeyAuthentication no\nHost !box *.lan\n  User lan\n",
        );
        let found = settings("box", &config, home);
        assert_eq!(
            (found.hostname.as_str(), found.port, found.user.as_str()),
            ("10.0.0.5", 2222, "demo")
        );
        assert_eq!(
            found.identity_files,
            [home.join(".ssh/a"), PathBuf::from("/k/b")]
        );
        assert_eq!(found.methods, ["password"]);
        assert_eq!(found.known_hosts, home.join(".ssh/known_hosts"));
        let other = settings("gate.lan", &config, home);
        assert_eq!(
            (other.hostname.as_str(), other.port, other.user.as_str()),
            ("gate.lan", 9, "other")
        );
    }

    #[test]
    fn an_alias_without_a_config_gets_the_defaults_and_the_usual_keys() {
        let dir = tempfile::tempdir().unwrap();
        let found = settings("x", &dir.path().join("none"), dir.path());
        assert_eq!(found.port, 22);
        assert_eq!(
            found.methods,
            ["publickey", "keyboard-interactive", "password"]
        );
        assert_eq!(found.identity_files.len(), 3);
    }

    #[test]
    fn a_wildcard_matches_runs_and_single_characters() {
        assert!(wildcard("*", "a") && wildcard("a*c", "abbc") && wildcard("a?c", "abc"));
        assert!(!wildcard("a?c", "ac") && !wildcard("a*c", "abd") && wildcard("*.lan", "x.lan"));
    }
}
