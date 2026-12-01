//! The size caps and the file-type allow-lists of the files part, in one place.

/// Entries a folder listing returns.
pub const DIR_CAP: usize = 500;
/// Bytes of a text file `read_file` returns.
pub const FILE_CAP: usize = 256 << 10;
/// Bytes at the start of a file looked at for a NUL byte.
pub const BINARY_PROBE: usize = 8192;
/// Files one watch set may hold.
pub const WATCH_MAX: usize = 20;
/// Matches a search returns.
pub const SEARCH_MATCHES: usize = 200;
/// Files larger than this (bytes) are not searched.
pub const SEARCH_FILE_CAP: u64 = 1 << 20;
/// Characters of a matching line kept.
pub const SEARCH_LINE_CAP: usize = 200;
/// The largest file uploaded to or downloaded from a host, in bytes.
pub const XFER_CAP: u64 = 2 << 30;
/// Longest file or folder name component (the usual file-system limit).
pub const MAX_NAME: usize = 255;
/// Longest relative folder path of a dropped folder.
pub const MAX_REL: usize = 1024;

/// Extensions served from the file root under `/files/` (pictures, videos, fonts, styles).
const MEDIA_FILE_EXT: [&str; 11] = [
    "png", "jpg", "jpeg", "gif", "svg", "webp", "mp4", "webm", "mov", "woff2", "css",
];

/// True when `/files/` may serve a file with this name.
#[must_use]
pub fn is_media_file(name: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(_, ext)| MEDIA_FILE_EXT.contains(&ext.to_ascii_lowercase().as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_pictures_videos_fonts_and_styles_are_media() {
        assert!(is_media_file("sub/pic.PNG") && is_media_file("a.woff2"));
        assert!(!is_media_file("secret.env") && !is_media_file("talk.md") && !is_media_file("png"));
    }
}
