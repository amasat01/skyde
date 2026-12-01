//! Quoting of values put into the POSIX shell text a [`Transport`](crate::transport::Transport)
//! runs: every part that builds a command quotes through here.

/// `text` as one shell word: unchanged when it holds only characters the shell leaves alone,
/// else in single quotes.
#[must_use]
pub fn quote(text: &str) -> String {
    let safe = |c: char| c.is_ascii_alphanumeric() || "@%+=:,./-_".contains(c);
    if !text.is_empty() && text.chars().all(safe) {
        return text.to_owned();
    }
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// A host path as one shell word: `~` and `~/x` expand to the host's home, any other path is
/// quoted as it is.
#[must_use]
pub fn host_path(path: &str) -> String {
    match path.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => {
            format!("\"$HOME\"{}", quote(rest))
        }
        _ => quote(path),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_is_quoted_only_when_the_shell_would_change_it() {
        assert_eq!(quote("=skyde-a:shell"), "=skyde-a:shell");
        assert_eq!(quote(""), "''");
        assert_eq!(quote("a b"), "'a b'");
        assert_eq!(quote("it's"), r"'it'\''s'");
        assert_eq!(quote("$HOME;rm"), "'$HOME;rm'");
    }

    #[test]
    fn a_tilde_path_expands_in_the_hosts_home_and_other_paths_are_quoted() {
        assert_eq!(host_path("~"), "\"$HOME\"''");
        assert_eq!(host_path("~/my dir"), "\"$HOME\"'/my dir'");
        assert_eq!(host_path("~other/x"), "'~other/x'");
        assert_eq!(host_path("/a b"), "'/a b'");
    }
}
