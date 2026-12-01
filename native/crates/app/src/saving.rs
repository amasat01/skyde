//! Where the window's exports go: the save panel that asks the user for the place of a file, and
//! Finder showing a saved file. Every export of the window (the PDF, a page's download) is saved
//! where the user chose, and the page then names that place.
//!
//! Every function here runs on the main thread, the only one `AppKit`'s panels allow.

use std::path::PathBuf;

use objc2::MainThreadMarker;
use objc2_app_kit::{NSModalResponseOK, NSSavePanel, NSWorkspace};
use objc2_foundation::{NSArray, NSString, NSURL};

/// Ask the user where to save a file named `file_name`; `None` when the panel was cancelled or
/// this is not the main thread. The panel opens in the folder the user chose last.
pub(crate) fn ask_destination(file_name: &str) -> Option<PathBuf> {
    let mtm = MainThreadMarker::new()?;
    let panel = NSSavePanel::savePanel(mtm);
    panel.setNameFieldStringValue(&NSString::from_str(file_name));
    if panel.runModal() != NSModalResponseOK {
        return None;
    }
    panel
        .URL()?
        .path()
        .map(|path| PathBuf::from(path.to_string()))
}

/// Show the file at `path` selected in a Finder window.
pub(crate) fn reveal(path: &str) {
    let url = NSURL::fileURLWithPath(&NSString::from_str(path));
    NSWorkspace::sharedWorkspace()
        .activateFileViewerSelectingURLs(&NSArray::from_retained_slice(&[url]));
}
