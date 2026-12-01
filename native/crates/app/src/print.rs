//! The native PDF export: `WebKit`'s print operation on the window's web view, saved to a file the
//! user picks. Paper is the page size the document's print style states, margins are zero and
//! backgrounds are printed (they are slide content).
//!
//! Every function here runs on the main thread, the only one `AppKit`'s views and panels allow.

use std::cell::RefCell;
use std::ffi::c_void;

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{AnyThread, DefinedClass, MainThreadMarker, define_class, msg_send, sel};
use objc2_app_kit::{
    NSPaperOrientation, NSPrintInfo, NSPrintJobSavingURL, NSPrintSaveJob, NSWindow,
};
use objc2_foundation::{NSObject, NSObjectProtocol, NSSize, NSString, NSURL};
use objc2_web_kit::WKWebView;
use tauri::webview::PlatformWebview;
use tokio::sync::oneshot;

use crate::paper::Paper;
use crate::saving::ask_destination;

/// How an export ended.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// The PDF was written to the user's file, at this path.
    Saved(String),
    /// The user closed the save panel.
    Cancelled,
    /// The print operation did not complete.
    Failed(String),
}

/// The export in flight: who waits for its outcome and the file it is saved to.
struct Pending {
    waiting: oneshot::Sender<Outcome>,
    path: String,
}

type Done = RefCell<Option<Pending>>;

define_class!(
    /// The print operation's delegate: told when the operation ended, it reports the outcome.
    #[unsafe(super(NSObject))]
    #[ivars = Done]
    struct PrintDone;

    impl PrintDone {
        #[unsafe(method(printOperationDidRun:success:contextInfo:))]
        fn did_run(&self, _operation: *mut AnyObject, success: bool, _info: *mut c_void) {
            report(self.ivars(), |path| {
                if success {
                    Outcome::Saved(path)
                } else {
                    Outcome::Failed("the print operation did not complete".to_owned())
                }
            });
        }
    }

    unsafe impl NSObjectProtocol for PrintDone {}
);

thread_local! {
    /// The delegate of the running operation: AppKit does not keep it alive.
    static RUNNING: RefCell<Option<Retained<PrintDone>>> = const { RefCell::new(None) };
}

/// Send the outcome `of` the export's file path to whoever waits, once.
fn report(done: &Done, of: impl FnOnce(String) -> Outcome) {
    if let Some(pending) = done.borrow_mut().take() {
        // the waiting request may have gone: nobody is left to tell
        let _ = pending.waiting.send(of(pending.path));
    }
}

/// Ask the user where to save `file_name`, then print the web view there as a PDF; the outcome
/// goes to `done` when the operation ends.
pub(crate) fn export_pdf(
    platform: &PlatformWebview,
    paper: Option<Paper>,
    file_name: &str,
    done: oneshot::Sender<Outcome>,
) {
    if MainThreadMarker::new().is_none() {
        let _ = done.send(Outcome::Failed("not on the main thread".to_owned()));
        return;
    }
    let Some(path) = ask_destination(file_name) else {
        let _ = done.send(Outcome::Cancelled); // nobody waiting is fine
        return;
    };
    let path = path.to_string_lossy().into_owned();
    let target = NSURL::fileURLWithPath(&NSString::from_str(&path));
    let done: Done = RefCell::new(Some(Pending {
        waiting: done,
        path,
    }));
    // SAFETY: the pointers are the window's own web view and window, which Tauri keeps alive
    // while this closure runs on the main thread.
    let (view, window) = unsafe {
        (
            &*platform.inner().cast::<WKWebView>(),
            &*platform.ns_window().cast::<NSWindow>(),
        )
    };
    start(view, window, paper, &target, done);
}

/// Start the print operation of `view` into the file `target`.
fn start(view: &WKWebView, window: &NSWindow, paper: Option<Paper>, target: &NSURL, done: Done) {
    // SAFETY: AppKit and WebKit calls on the main thread with live objects; the delegate is kept
    // in `RUNNING` until the next export and its selector has the signature AppKit calls.
    unsafe {
        view.configuration()
            .preferences()
            .setShouldPrintBackgrounds(true);
        let info = NSPrintInfo::sharedPrintInfo();
        if let Some(paper) = paper {
            info.setPaperSize(NSSize::new(paper.width, paper.height));
            // the combination the print probe proved: a wide page is a landscape paper
            let wide = paper.width > paper.height;
            info.setOrientation(if wide {
                NSPaperOrientation::Landscape
            } else {
                NSPaperOrientation::Portrait
            });
        }
        info.setTopMargin(0.0);
        info.setBottomMargin(0.0);
        info.setLeftMargin(0.0);
        info.setRightMargin(0.0);
        info.setJobDisposition(NSPrintSaveJob);
        info.dictionary().insert(NSPrintJobSavingURL, target);
        let operation = view.printOperationWithPrintInfo(&info);
        operation.setShowsPrintPanel(false);
        operation.setShowsProgressPanel(false);
        if let Some(printed) = operation.view() {
            // WebKit prints blank pages for a view without a frame
            let frame = view.frame();
            printed.setFrame(frame);
        }
        let this = PrintDone::alloc().set_ivars(done);
        let delegate: Retained<PrintDone> = msg_send![super(this), init];
        RUNNING.with(|running| *running.borrow_mut() = Some(delegate.clone()));
        operation.runOperationModalForWindow_delegate_didRunSelector_contextInfo(
            window,
            Some(&delegate),
            Some(sel!(printOperationDidRun:success:contextInfo:)),
            std::ptr::null_mut(),
        );
    }
}
