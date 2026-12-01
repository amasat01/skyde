//! The shell pieces several of this part's host commands share (quoting is `skyde_core::shell`).

/// A shell function `h FILE` that prints the file's SHA-256 as hex (GNU or BSD tool; nothing when
/// the file is unreadable).
pub const HASH_FN: &str =
    r#"h() { { sha256sum "$1" 2>/dev/null || shasum -a 256 "$1"; } | cut -d" " -f1; }"#;
