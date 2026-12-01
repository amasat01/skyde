//! The target root: the files of the host a target names, reached with shell commands through
//! the transport the host's connector opens (this Mac or an SSH host alike).

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use skyde_core::error::{Error, Result};
use skyde_core::protocol::events::{Dir, DirEntry, File as FileEvent, Match};
use skyde_core::protocol::{Root, Target, TargetKind};
use skyde_core::transport::{Progress, RUN_TIMEOUT, Transport};

use crate::local::skipped_for_find;
use skyde_core::shell::{host_path, quote};

use crate::shell::HASH_FN;
use crate::types::{DIR_CAP, FILE_CAP, SEARCH_FILE_CAP, SEARCH_LINE_CAP, SEARCH_MATCHES, XFER_CAP};

/// The working folder of a target: its `cwd`, else the host's home.
#[must_use]
pub fn cwd_of(target: &Target) -> String {
    target
        .cwd
        .clone()
        .filter(|c| !c.is_empty())
        .unwrap_or_else(|| "~".into())
}

/// How a page names a host in events: its name, or its kind when it has none.
#[must_use]
pub fn label(target: &Target) -> String {
    match (&target.host, target.kind) {
        (Some(host), _) if !host.is_empty() => host.clone(),
        (_, TargetKind::Ssh) => "ssh".into(),
        (_, TargetKind::Local) => "local".into(),
    }
}

/// `on_host!(host, &target, t => work(t))`: await `work` on a [`Link`] to the target's host,
/// release the link, and give the work's result; a failure to open the link returns early.
macro_rules! on_host {
    ($host:expr, $target:expr, $t:ident => $work:expr) => {{
        let link = skyde_core::shared::Link::open($host, $target).await?;
        let $t = link.transport();
        let outcome = $work.await;
        link.release().await;
        outcome
    }};
}
pub(crate) use on_host;

/// Fail with "folder not found on the host" unless `folder` exists there.
async fn need_folder(t: &dyn Transport, folder: &str) -> Result<()> {
    let out = t
        .run(&format!("test -d {}", host_path(folder)), None, RUN_TIMEOUT)
        .await?;
    if out.status == 0 {
        Ok(())
    } else {
        Err(Error::refused(format!(
            "folder not found on the host: {folder}"
        )))
    }
}

/// The `dir` event of `path` on the host (one round trip: `pwd -P` resolves the folder, `ls
/// -1p` marks folders with a trailing slash; only a failed `cd` is an error).
///
/// # Errors
/// The folder does not exist.
pub async fn list_dir(t: &dyn Transport, target: &Target, path: &str) -> Result<Dir> {
    let shown = if path.is_empty() { "~" } else { path };
    let command = format!(
        "cd {} || exit 3; pwd -P; ls -1pL 2>/dev/null; exit 0",
        host_path(shown)
    );
    let out = t.run(&command, None, RUN_TIMEOUT).await?;
    if out.status != 0 {
        return Err(Error::refused(format!(
            "folder not found on the host: {shown}"
        )));
    }
    let mut lines = out.stdout.lines();
    let here = lines.next().unwrap_or_default().to_owned();
    let mut entries: Vec<(bool, String)> = lines
        .filter(|n| !n.is_empty())
        .map(|n| (n.ends_with('/'), n.trim_end_matches('/').to_owned()))
        .collect();
    entries.sort_by_key(|(dir, name)| (!dir, name.to_lowercase(), name.clone()));
    let parent = match here.rsplit_once('/') {
        Some(("", _)) => "/".to_owned(),
        Some((up, _)) => up.to_owned(),
        None => String::new(),
    };
    Ok(Dir {
        root: Root::Target,
        host: label(target),
        path: here,
        folder: None,
        parent,
        truncated: entries.len() > DIR_CAP,
        entries: entries
            .into_iter()
            .take(DIR_CAP)
            .map(|(dir, name)| DirEntry { name, dir })
            .collect(),
        tag: None,
    })
}

/// The `file` event of a text file of the host (relative paths: against the target's folder).
///
/// # Errors
/// The file is missing, a folder, or binary.
pub async fn read_file(t: &dyn Transport, target: &Target, path: &str) -> Result<FileEvent> {
    // exit 4 = binary: the first 8 KB must be unchanged by deleting NUL bytes
    let head = r#"head -c 8192 "$f""#;
    let command = format!(
        "{HASH_FN}; cd {} || exit 3; f={}; [ -f \"$f\" ] || exit 3; \
         [ \"$({head} | wc -c)\" = \"$({head} | LC_ALL=C tr -d '\\000' | wc -c)\" ] || exit 4; \
         wc -c < \"$f\"; h \"$f\"; head -c {FILE_CAP} \"$f\"",
        host_path(&cwd_of(target)),
        host_path(path),
    );
    let out = t.run(&command, None, RUN_TIMEOUT).await?;
    match out.status {
        0 => {}
        4 => return Err(Error::refused(format!("not a text file: {path}"))),
        _ => {
            return Err(Error::refused(format!(
                "file not found on the host: {path}"
            )));
        }
    }
    let (size, rest) = out.stdout.split_once('\n').unwrap_or_default();
    let (hash, text) = rest.split_once('\n').unwrap_or_default();
    let size: u64 = size
        .trim()
        .parse()
        .map_err(|_| Error::refused(format!("{path}: unreadable size")))?;
    Ok(FileEvent {
        root: Root::Target,
        host: label(target),
        path: path.into(),
        text: text.into(),
        size,
        hash: hash.into(),
        truncated: size > FILE_CAP as u64,
        tag: None,
    })
}

/// Write `text` to a host file in one command and return its hash: the file is copied to a
/// temporary name (keeping its permissions), overwritten there and renamed, but only while its
/// hash still equals `base`.
///
/// # Errors
/// The folder is missing, the path is a folder, the file changed, or the write failed.
pub async fn write_file(
    t: &dyn Transport,
    target: &Target,
    path: &str,
    text: &str,
    base: Option<&str>,
) -> Result<String> {
    let command = format!(
        "{HASH_FN}; cd {} || exit 3; f={}; [ -d \"$f\" ] && exit 4; d=$(dirname \"$f\"); \
         [ -d \"$d\" ] || exit 3; cur=; [ -f \"$f\" ] && cur=$(h \"$f\"); \
         [ \"$cur\" = {} ] || exit 5; tmp=\"$f.skyde-save.$$\"; \
         {{ [ ! -f \"$f\" ] || cp -p \"$f\" \"$tmp\"; }} && cat > \"$tmp\" && h \"$tmp\" \
         && mv \"$tmp\" \"$f\" || {{ rm -f \"$tmp\"; exit 6; }}",
        host_path(&cwd_of(target)),
        host_path(path),
        quote(base.unwrap_or("")),
    );
    let out = t.run(&command, Some(text), RUN_TIMEOUT).await?;
    let reason = match out.status {
        0 => return Ok(out.stdout.trim().to_owned()),
        3 => "folder not found on the host",
        4 => "is a folder",
        5 => {
            return Err(Error::Changed(format!(
                "{path}: changed on disk; reload it or keep your version"
            )));
        }
        6 => "cannot write on the host",
        _ => "write failed",
    };
    Err(Error::refused(format!("{path}: {reason}")))
}

/// The hash of each file in `paths` on the host (`None` when missing or unreadable), in one
/// command.
///
/// # Errors
/// The folder is missing.
pub async fn hashes(
    t: &dyn Transport,
    target: &Target,
    paths: &[String],
) -> Result<Vec<Option<String>>> {
    let cwd = cwd_of(target);
    let names: Vec<String> = paths.iter().map(|p| host_path(p)).collect();
    // an empty line stands for a missing or unreadable file; the order is the request's
    let command = format!(
        "{HASH_FN}; cd {} || exit 3; for f in {}; do printf \"%s\\n\" \"$([ -f \"$f\" ] && h \"$f\")\"; done",
        host_path(&cwd),
        names.join(" "),
    );
    let out = t.run(&command, None, RUN_TIMEOUT).await?;
    if out.status != 0 {
        return Err(Error::refused(format!(
            "folder not found on the host: {cwd}"
        )));
    }
    let mut lines = out.stdout.lines();
    Ok(paths
        .iter()
        .map(|_| {
            lines
                .next()
                .filter(|l| !l.is_empty())
                .map(ToOwned::to_owned)
        })
        .collect())
}

/// The one shell command that searches the host folder `cwd` like the workspace search does.
#[must_use]
pub fn search_command(cwd: &str, query: &str, case: bool) -> String {
    let (names, paths) = skipped_for_find();
    let pruned: Vec<String> = names
        .iter()
        .map(|n| format!("-name {}", quote(n)))
        .chain(
            paths
                .iter()
                .map(|p| format!("-path {}", quote(&format!("./{p}")))),
        )
        .collect();
    format!(
        "cd {} || exit 3; find . \\( {} \\) -prune -o -type f -size -{}c -print0 \
         | xargs -0 grep -HInF{} -e {} | head -n {}",
        host_path(cwd),
        pruned.join(" -o "),
        SEARCH_FILE_CAP + 1,
        if case { "" } else { "i" },
        quote(query),
        SEARCH_MATCHES + 1,
    )
}

/// `path:line:text` of the host's grep, the path relative to the searched folder (`./` first).
#[must_use]
pub fn parse_grep_line(line: &str) -> Option<Match> {
    let rest = line.strip_prefix("./")?;
    let mut from = 1;
    while let Some(offset) = rest.get(from..)?.find(':') {
        let colon = from + offset;
        let after = &rest[colon + 1..];
        let digits = after.bytes().take_while(u8::is_ascii_digit).count();
        if digits > 0 && after.as_bytes().get(digits) == Some(&b':') {
            return Some(Match {
                path: rest[..colon].to_owned(),
                line: after[..digits].parse().ok()?,
                text: after[digits + 1..].chars().take(SEARCH_LINE_CAP).collect(),
            });
        }
        from = colon + 1;
    }
    None
}

/// Plain-text search of the host folder of `target`: the matches (at most [`SEARCH_MATCHES`])
/// and whether there were more.
///
/// # Errors
/// The folder is missing.
pub async fn search(
    t: &dyn Transport,
    target: &Target,
    query: &str,
    case: bool,
) -> Result<(Vec<Match>, bool)> {
    let cwd = cwd_of(target);
    let out = t
        .run(
            &search_command(&cwd, query, case),
            None,
            std::time::Duration::from_secs(60),
        )
        .await?;
    if out.status == 3 {
        return Err(Error::refused(format!(
            "folder not found on the host: {cwd}"
        )));
    }
    let mut found: Vec<Match> = out.stdout.lines().filter_map(parse_grep_line).collect();
    let truncated = found.len() > SEARCH_MATCHES;
    found.truncate(SEARCH_MATCHES);
    Ok((found, truncated))
}

/// Why a transfer did not happen, as the route answers it.
#[derive(Debug)]
pub enum Refused {
    /// The destination file exists and `overwrite` was not asked (409).
    Exists,
    /// The folder or file is missing on the host (404).
    Missing(String),
    /// Anything else (502).
    Other(Error),
}

impl From<Error> for Refused {
    fn from(error: Error) -> Self {
        Self::Other(error)
    }
}

/// Create `<folder>/<rel>` on the host (a dropped empty folder); `folder` must exist.
///
/// # Errors
/// The folder is missing (`Missing`) or the command failed.
pub async fn mkdir(t: &dyn Transport, folder: &str, rel: &str) -> Result<(), Refused> {
    need_folder(t, folder)
        .await
        .map_err(|e| Refused::Missing(e.to_string()))?;
    t.run(
        &format!("mkdir -p {}", host_path(&format!("{folder}/{rel}"))),
        None,
        RUN_TIMEOUT,
    )
    .await?;
    Ok(())
}

/// Copy the local file to `<folder>/<rel>/<name>` on the host, reporting progress.
///
/// # Errors
/// The folder is missing, the file exists without `overwrite`, or the copy failed.
pub async fn upload(
    t: &dyn Transport,
    folder: &str,
    rel: &str,
    name: &str,
    local: &Path,
    overwrite: bool,
    progress: Progress<'_>,
) -> Result<(), Refused> {
    need_folder(t, folder)
        .await
        .map_err(|e| Refused::Missing(e.to_string()))?;
    let into = if rel.is_empty() {
        folder.to_owned()
    } else {
        format!("{folder}/{rel}")
    };
    if !rel.is_empty() {
        t.run(&format!("mkdir -p {}", host_path(&into)), None, RUN_TIMEOUT)
            .await?;
    }
    let dest = format!("{into}/{name}");
    if !overwrite
        && t.run(&format!("test -e {}", host_path(&dest)), None, RUN_TIMEOUT)
            .await?
            .status
            == 0
    {
        return Err(Refused::Exists);
    }
    t.send(local, &dest, Some(progress)).await?;
    Ok(())
}

/// Pull the host file `path` to the local file `into`.
///
/// # Errors
/// The file is missing (`Missing`), over the transfer cap, or the copy failed.
pub async fn download(t: &dyn Transport, path: &str, into: &Path) -> Result<(), Refused> {
    let out = t
        .run(
            &format!("[ -f {0} ] && wc -c < {0}", host_path(path)),
            None,
            RUN_TIMEOUT,
        )
        .await?;
    if out.status != 0 {
        return Err(Refused::Missing(format!(
            "file not found on the host: {path}"
        )));
    }
    let size: u64 = out.stdout.trim().parse().unwrap_or(0);
    if size > XFER_CAP {
        return Err(Refused::Other(Error::refused(format!(
            "{path} is over the {} GB limit",
            XFER_CAP >> 30
        ))));
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64());
    t.get(path, into, now).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_grep_line_gives_path_line_and_text_even_with_colons_in_all_three() {
        let found = parse_grep_line("./a:b/c.txt:12:x:3:y").unwrap_or_else(|| unreachable!());
        assert_eq!(
            (found.path.as_str(), found.line, found.text.as_str()),
            ("a:b/c.txt", 12, "x:3:y")
        );
        assert!(parse_grep_line("Binary file matches").is_none());
        assert!(parse_grep_line("./nolinenumber:text").is_none());
    }

    #[test]
    fn the_search_command_prunes_what_a_workspace_search_skips() {
        let command = search_command("~/proj", "it's", false);
        assert!(command.contains("-name .git -o -name node_modules -o -name __pycache__"));
        assert!(
            command.contains("-path ./.skyde/renders") || command.contains("'./.skyde/renders'")
        );
        assert!(command.contains(r"grep -HInFi -e 'it'\''s'")); // one word, skyde_core::shell::quote
        assert!(command.starts_with("cd \"$HOME\"/proj"));
    }

    #[test]
    fn a_host_is_named_by_its_alias_else_its_kind() {
        let mut target = Target {
            kind: TargetKind::Ssh,
            ..Target::default()
        };
        assert_eq!(label(&target), "ssh");
        target.host = Some("box".into());
        assert_eq!(label(&target), "box");
    }
}
