//! The stills renderer: draws the pages of a self-contained HTML document the way the screen does
//! and returns them as one PDF or as one PNG per page.
//!
//! The document is loaded in a web view of one page's size in a window that is never shown, its
//! `window.skydeStills` object is awaited (`ready`, then `show(i)` per page), and the web view's
//! own `createPDF` / `takeSnapshot` capture each page. Those two draw with screen media, which
//! the print path does not.
//!
//! Every function here runs on the main thread, whose run loop also drives the web view's
//! callbacks: [`render`] returns at once and the outcome arrives on the channel it was given.

use std::cell::RefCell;
use std::rc::Rc;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSBackingStoreType, NSBitmapImageFileType, NSBitmapImageRep, NSCalibratedRGBColorSpace,
    NSColorSpace, NSCompositingOperation, NSGraphicsContext, NSImage, NSWindow, NSWindowStyleMask,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{
    NSData, NSDictionary, NSError, NSObject, NSObjectProtocol, NSRect, NSString,
};
use objc2_pdf_kit::PDFDocument;
use objc2_web_kit::{
    WKContentWorld, WKNavigation, WKNavigationDelegate, WKPDFConfiguration,
    WKSnapshotConfiguration, WKWebView, WKWebViewConfiguration,
};
use serde_json::Value;
use tokio::sync::oneshot;

/// The largest side of a page or a picture, in px.
const MAX_PIXELS: u64 = 16_384;
const MAX_SIDE: f64 = 16_384.0;

/// What a request asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Form {
    /// One PDF holding every page.
    Pdf,
    /// One PNG per page, each of exactly this many pixels.
    Png { width: u32, height: u32 },
}

/// A parsed `POST /api/app/stills` body.
#[derive(Debug)]
pub(crate) struct Request {
    /// The self-contained HTML document.
    pub(crate) document: String,
    /// One page in CSS pixels.
    pub(crate) width: f64,
    pub(crate) height: f64,
    /// The number of pages.
    pub(crate) count: usize,
    pub(crate) form: Form,
}

impl Request {
    /// Read the body's members.
    ///
    /// # Errors
    /// The reason a member is missing or out of range.
    pub(crate) fn parse(body: &Value) -> Result<Self, String> {
        // a page is at most as large as a picture may be: a larger one is not a slide page
        let number = |key: &str| {
            body[key]
                .as_f64()
                .filter(|value| (1.0..=MAX_SIDE).contains(value))
                .ok_or_else(|| format!("`{key}` must be a number from 1 to {MAX_SIDE}"))
        };
        let document = body["document"]
            .as_str()
            .ok_or("`document` must be a string")?
            .to_owned();
        let count = body["count"]
            .as_u64()
            .filter(|count| *count >= 1)
            .and_then(|count| usize::try_from(count).ok())
            .ok_or("`count` must be a whole number of at least 1")?;
        let form = match body["form"].as_str() {
            Some("pdf") => Form::Pdf,
            Some("png") => {
                let pixel = |index: usize| {
                    body["pixels"][index]
                        .as_u64()
                        .filter(|pixels| (1..=MAX_PIXELS).contains(pixels))
                        .and_then(|pixels| u32::try_from(pixels).ok())
                        .ok_or("`pixels` must be [width, height], each 1 to 16384")
                };
                Form::Png {
                    width: pixel(0)?,
                    height: pixel(1)?,
                }
            }
            _ => return Err("`form` must be \"pdf\" or \"png\"".to_owned()),
        };
        Ok(Self {
            document,
            width: number("width")?,
            height: number("height")?,
            count,
            form,
        })
    }
}

/// The pages as the request asked for them.
#[derive(Debug)]
pub(crate) enum Rendered {
    /// The bytes of one PDF.
    Pdf(Vec<u8>),
    /// The bytes of one PNG per page, in page order.
    Pngs(Vec<Vec<u8>>),
}

/// The channel a rendering reports on, once.
pub(crate) type Done = oneshot::Sender<Result<Rendered, String>>;

/// Told once whether the document's navigation ended well.
type Navigated = Box<dyn FnOnce(Result<(), String>)>;

define_class!(
    /// The web view's navigation delegate: reports how loading the document ended.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = RefCell<Option<Navigated>>]
    struct Loading;

    unsafe impl NSObjectProtocol for Loading {}

    unsafe impl WKNavigationDelegate for Loading {
        #[unsafe(method(webView:didFinishNavigation:))]
        fn did_finish(&self, _view: &WKWebView, _navigation: Option<&WKNavigation>) {
            self.report(Ok(()));
        }

        #[unsafe(method(webView:didFailNavigation:withError:))]
        fn did_fail(&self, _view: &WKWebView, _navigation: Option<&WKNavigation>, error: &NSError) {
            self.report(Err(describe(error)));
        }

        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        fn did_fail_provisional(
            &self,
            _view: &WKWebView,
            _navigation: Option<&WKNavigation>,
            error: &NSError,
        ) {
            self.report(Err(describe(error)));
        }
    }
);

impl Loading {
    /// Pass the outcome on, the first time only.
    fn report(&self, outcome: Result<(), String>) {
        if let Some(navigated) = self.ivars().borrow_mut().take() {
            navigated(outcome);
        }
    }
}

/// An error's own words.
fn describe(error: &NSError) -> String {
    error.localizedDescription().to_string()
}

/// One rendering in flight. Each callback of the web view holds a share of it, so it lives until
/// the last page is captured or something fails.
struct Job {
    request: Request,
    view: Retained<WKWebView>,
    /// The window the web view lives in; kept so the web view stays attached.
    _window: Retained<NSWindow>,
    /// The navigation delegate; dropped with the outcome, which also ends the cycle through the
    /// closure it holds.
    delegate: RefCell<Option<Retained<Loading>>>,
    /// The bytes of each captured page so far (a one-page PDF, or a PNG).
    captured: RefCell<Vec<Vec<u8>>>,
    done: RefCell<Option<Done>>,
}

/// Start drawing `request`; `done` gets the pages, or why they could not be drawn.
pub(crate) fn render(mtm: MainThreadMarker, request: Request, done: Done) {
    let frame = NSRect::new(CGPoint::ZERO, CGSize::new(request.width, request.height));
    // SAFETY: AppKit and WebKit objects made and used on the main thread only.
    let (window, view) = unsafe {
        let window = NSWindow::initWithContentRect_styleMask_backing_defer(
            mtm.alloc(),
            frame,
            NSWindowStyleMask::Borderless,
            NSBackingStoreType::Buffered,
            false,
        );
        let view = WKWebView::initWithFrame_configuration(
            mtm.alloc(),
            frame,
            &WKWebViewConfiguration::new(mtm),
        );
        window.setContentView(Some(&view));
        (window, view)
    };
    let document = NSString::from_str(&request.document);
    let job = Rc::new(Job {
        request,
        view,
        _window: window,
        delegate: RefCell::new(None),
        captured: RefCell::default(),
        done: RefCell::new(Some(done)),
    });
    let navigated: Navigated = {
        let job = Rc::clone(&job);
        Box::new(move |outcome| match outcome {
            Ok(()) => job.run_script("await window.skydeStills.ready", |job| job.show_page(0)),
            Err(error) => job.fail(&format!("the document did not load: {error}")),
        })
    };
    let delegate = Loading::alloc(mtm).set_ivars(RefCell::new(Some(navigated)));
    // SAFETY: `init` of an NSObject subclass.
    let delegate: Retained<Loading> = unsafe { msg_send![super(delegate), init] };
    // SAFETY: main thread; WebKit holds its delegate weakly, so the job keeps it.
    unsafe {
        job.view
            .setNavigationDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        job.view.loadHTMLString_baseURL(&document, None);
    }
    *job.delegate.borrow_mut() = Some(delegate);
}

/// The value a `WebKit` completion handler delivered, or the error's words.
///
/// # Safety
/// `value` and `error` are the two pointers of one completion handler call: each null or valid
/// for the duration of the call.
unsafe fn delivered<'a, T>(value: *mut T, error: *mut NSError) -> Result<&'a T, String> {
    // SAFETY: as the caller states.
    unsafe {
        match (value.as_ref(), error.as_ref()) {
            (Some(value), _) => Ok(value),
            (None, Some(error)) => Err(describe(error)),
            (None, None) => Err("WebKit gave neither a result nor an error".to_owned()),
        }
    }
}

impl Job {
    /// Run `body` as an async function in the page, wait for its promise, then continue with
    /// `next`; a script error ends the rendering.
    fn run_script(self: &Rc<Self>, body: &str, next: impl FnOnce(&Rc<Self>) + 'static) {
        let job = Rc::clone(self);
        let next = RefCell::new(Some(next));
        let handler = RcBlock::new(move |_value: *mut AnyObject, error: *mut NSError| {
            // SAFETY: WebKit's pointers, valid during this call.
            if let Some(error) = unsafe { error.as_ref() } {
                job.fail(&format!("the page's script failed: {}", describe(error)));
            } else if let Some(next) = next.borrow_mut().take() {
                next(&job);
            }
        });
        // SAFETY: main thread; the world is the page's own, there are no arguments.
        unsafe {
            self.view
                .callAsyncJavaScript_arguments_inFrame_inContentWorld_completionHandler(
                    &NSString::from_str(body),
                    None,
                    None,
                    &WKContentWorld::pageWorld(MainThreadMarker::from(&*self.view)),
                    Some(&handler),
                );
        }
    }

    /// Put page `index` alone in the view and capture it; past the last page, finish.
    fn show_page(self: &Rc<Self>, index: usize) {
        if index == self.request.count {
            self.finish();
            return;
        }
        let body = format!("await window.skydeStills.show({index})");
        self.run_script(&body, move |job| job.capture(index));
    }

    /// Capture the page on screen in the form asked for, then go on to the next.
    fn capture(self: &Rc<Self>, index: usize) {
        let job = Rc::clone(self);
        let rect = CGRect::new(
            CGPoint::ZERO,
            CGSize::new(self.request.width, self.request.height),
        );
        let mtm = MainThreadMarker::from(&*self.view);
        // SAFETY: main thread; the handlers' pointers are read only inside their call.
        unsafe {
            match self.request.form {
                Form::Pdf => {
                    let config = WKPDFConfiguration::new(mtm);
                    config.setRect(rect);
                    let handler = RcBlock::new(move |data: *mut NSData, error: *mut NSError| {
                        let bytes = delivered(data, error).map(NSData::to_vec);
                        job.captured_page(index, bytes);
                    });
                    self.view
                        .createPDFWithConfiguration_completionHandler(Some(&config), &handler);
                }
                Form::Png { width, height } => {
                    let config = WKSnapshotConfiguration::new(mtm);
                    config.setRect(rect);
                    let handler = RcBlock::new(move |image: *mut NSImage, error: *mut NSError| {
                        let bytes =
                            delivered(image, error).and_then(|image| png_of(image, width, height));
                        job.captured_page(index, bytes);
                    });
                    self.view
                        .takeSnapshotWithConfiguration_completionHandler(Some(&config), &handler);
                }
            }
        }
    }

    /// Keep the bytes of page `index`, or end the rendering with what went wrong.
    fn captured_page(self: &Rc<Self>, index: usize, bytes: Result<Vec<u8>, String>) {
        match bytes {
            Ok(bytes) => {
                self.captured.borrow_mut().push(bytes);
                self.show_page(index + 1);
            }
            Err(error) => self.fail(&format!("page {} could not be drawn: {error}", index + 1)),
        }
    }

    /// Send the captured pages in the form asked for.
    fn finish(&self) {
        let pages = std::mem::take(&mut *self.captured.borrow_mut());
        let outcome = match self.request.form {
            Form::Pdf => join_pdf(&pages).map(Rendered::Pdf),
            Form::Png { .. } => Ok(Rendered::Pngs(pages)),
        };
        self.report(outcome);
    }

    /// End the rendering with `reason`.
    fn fail(&self, reason: &str) {
        self.report(Err(reason.to_owned()));
    }

    /// Send `outcome` once and let go of the delegate, which ends the job's reference cycle.
    fn report(&self, outcome: Result<Rendered, String>) {
        if let Some(done) = self.done.borrow_mut().take() {
            // the waiting request may have gone: nobody is left to tell
            let _ = done.send(outcome);
        }
        // SAFETY: main thread; clearing a delegate.
        unsafe { self.view.setNavigationDelegate(None) };
        self.delegate.borrow_mut().take();
    }
}

/// The one-page PDFs `pages` joined, in order, into one document's bytes.
fn join_pdf(pages: &[Vec<u8>]) -> Result<Vec<u8>, String> {
    // SAFETY: PDFKit calls on the main thread with live objects; `index` is at most the joined
    // document's current page count.
    unsafe {
        let joined = PDFDocument::new();
        for (index, bytes) in pages.iter().enumerate() {
            let single =
                PDFDocument::initWithData(PDFDocument::alloc(), &NSData::with_bytes(bytes))
                    .ok_or_else(|| format!("page {} is not a PDF", index + 1))?;
            let page = single
                .pageAtIndex(0)
                .ok_or_else(|| format!("page {} has no page", index + 1))?;
            joined.insertPage_atIndex(&page, index);
        }
        joined
            .dataRepresentation()
            .map(|data| data.to_vec())
            .ok_or_else(|| "the joined PDF could not be written".to_owned())
    }
}

/// `image` drawn into a bitmap of exactly `width` x `height` pixels, as PNG bytes.
fn png_of(image: &NSImage, width: u32, height: u32) -> Result<Vec<u8>, String> {
    let to_int = |pixels: u32| isize::try_from(pixels).map_err(|error| error.to_string());
    let (wide, high) = (to_int(width)?, to_int(height)?);
    // SAFETY: AppKit drawing on the main thread into a bitmap this function owns; the graphics
    // state is saved before and restored after.
    unsafe {
        let bitmap = NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(),
            std::ptr::null_mut(),
            wide,
            high,
            8,
            4,
            true,
            false,
            NSCalibratedRGBColorSpace,
            0,
            0,
        )
        .ok_or("the bitmap could not be made")?
        // tagged sRGB before drawing, so drawing converts the snapshot's display colours to the
        // sRGB the page's CSS colours are in
        .bitmapImageRepByRetaggingWithColorSpace(&NSColorSpace::sRGBColorSpace())
        .ok_or("the bitmap could not be tagged sRGB")?;
        let context = NSGraphicsContext::graphicsContextWithBitmapImageRep(&bitmap)
            .ok_or("the bitmap has no drawing context")?;
        NSGraphicsContext::saveGraphicsState_class();
        NSGraphicsContext::setCurrentContext(Some(&context));
        let area = NSRect::new(
            CGPoint::ZERO,
            CGSize::new(f64::from(width), f64::from(height)),
        );
        image.drawInRect_fromRect_operation_fraction(
            area,
            NSRect::ZERO,
            NSCompositingOperation::Copy,
            1.0,
        );
        NSGraphicsContext::restoreGraphicsState_class();
        bitmap
            .representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())
            .map(|data| data.to_vec())
            .ok_or_else(|| "the bitmap could not be encoded as PNG".to_owned())
    }
}

#[cfg(test)]
mod tests {
    // full paths: tests/stills.rs includes this file without the test harness, where a `use`
    // for these tests alone would be unused
    #[test]
    fn a_pdf_and_a_png_request_are_read_with_their_sizes() {
        let pdf = super::Request::parse(
            &serde_json::json!({"document": "<p>", "width": 1920, "height": 1080,
            "count": 2, "form": "pdf"}),
        )
        .unwrap();
        assert_eq!(
            (pdf.width, pdf.height, pdf.count, pdf.form),
            (1920.0, 1080.0, 2, super::Form::Pdf)
        );
        let png = super::Request::parse(
            &serde_json::json!({"document": "<p>", "width": 1920, "height": 1080,
            "count": 1, "form": "png", "pixels": [3840, 2160]}),
        )
        .unwrap();
        assert_eq!(
            png.form,
            super::Form::Png {
                width: 3840,
                height: 2160
            }
        );
    }

    #[test]
    fn a_request_that_is_not_a_set_of_slide_pages_is_refused_by_its_member() {
        let base = serde_json::json!({"document": "<p>", "width": 1920, "height": 1080, "count": 1,
            "form": "png", "pixels": [1920, 1080]});
        for (key, value, named) in [
            ("document", serde_json::json!(null), "`document`"),
            ("width", serde_json::json!(0), "`width`"),
            ("height", serde_json::json!(20_000), "`height`"),
            ("count", serde_json::json!(0), "`count`"),
            ("form", serde_json::json!("gif"), "`form`"),
            ("pixels", serde_json::json!([1920]), "`pixels`"),
            ("pixels", serde_json::json!([0, 1080]), "`pixels`"),
        ] {
            let mut body = base.clone();
            body[key] = value;
            let refused = super::Request::parse(&body).unwrap_err();
            assert!(refused.starts_with(named), "{key}: {refused}");
        }
    }
}
