//! Drives the stills renderer on real `WebKit`: a two-page document of 320 x 180 (blue with a red
//! bottom-right corner, then green) must come back as a two-page PDF of 320 x 180 pt and as two
//! pictures of the asked size, each page showing the colours the document declares.
//!
//! `WebKit` and `AppKit` need the process's main thread, which libtest does not give its tests, so
//! this target has no harness: `main` is the test.
#![cfg(target_os = "macos")]
#![allow(unsafe_code, reason = "AppKit and PDFKit are unsafe FFI")]

#[path = "../src/stills.rs"]
mod stills;

use objc2::rc::Retained;
use objc2::{AnyThread, MainThreadMarker};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSBitmapImageRep, NSCalibratedRGBColorSpace,
    NSColorSpace, NSGraphicsContext, NSImage, NSPDFImageRep,
};
use objc2_core_foundation::{CGPoint, CGSize};
use objc2_foundation::{NSData, NSDate, NSRect, NSRunLoop};
use objc2_pdf_kit::{PDFDisplayBox, PDFDocument};
use serde_json::{Value, json};
use tokio::sync::oneshot;

use stills::Rendered;

/// The document: both pages sit at the viewport's origin and `show(i)` displays page `i` only.
const DOCUMENT: &str = r#"<!doctype html><meta charset="utf-8">
<style>
  html, body { margin: 0; overflow: hidden; }
  .page { display: none; position: relative; width: 320px; height: 180px; }
  #p0 { background: rgb(0, 0, 255); }
  #p0 i { position: absolute; right: 0; bottom: 0; width: 40px; height: 40px; background: rgb(255, 0, 0); }
  #p1 { background: rgb(0, 200, 0); }
</style>
<div class="page" id="p0"><i></i></div><div class="page" id="p1"></div>
<script>
  window.skydeStills = {
    ready: Promise.resolve(),
    show: (index) => {
      document.querySelectorAll(".page").forEach((page, i) => {
        page.style.display = i === index ? "block" : "none";
      });
      return new Promise((done) => setTimeout(done, 50)); // rAF never fires in a window that is not shown
    },
  };
</script>"#;

/// How far a drawn colour channel may be from the declared one (colour management rounding).
const TOLERANCE: f64 = 6.0;

/// Draw the document in the `form` members and wait for the outcome, running the main run loop
/// meanwhile.
fn draw(mtm: MainThreadMarker, form: &Value) -> Rendered {
    let mut body = json!({"document": DOCUMENT, "width": 320, "height": 180, "count": 2});
    body.as_object_mut()
        .expect("a JSON object")
        .extend(form.as_object().expect("a JSON object").clone());
    let request = stills::Request::parse(&body).expect("a valid request");
    let (done, mut finished) = oneshot::channel();
    stills::render(mtm, request, done);
    let run_loop = NSRunLoop::currentRunLoop();
    for _ in 0..600 {
        if let Ok(outcome) = finished.try_recv() {
            return outcome.expect("the drawing succeeds");
        }
        run_loop.runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(0.05));
    }
    panic!("the drawing did not finish in 30 s");
}

/// `image` drawn into a fresh 8-bit sRGB bitmap of `width` x `height` pixels, so that its samples
/// are the colours as sRGB states them whatever space the image came in.
fn in_srgb(image: &NSImage, width: u32, height: u32) -> Retained<NSBitmapImageRep> {
    let (wide, high) = (
        isize::try_from(width).expect("a small size"),
        isize::try_from(height).expect("a small size"),
    );
    // SAFETY: AppKit drawing on the main thread into a bitmap this function owns.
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
        .expect("a bitmap")
        .bitmapImageRepByRetaggingWithColorSpace(&NSColorSpace::sRGBColorSpace())
        .expect("a bitmap tagged sRGB");
        NSGraphicsContext::saveGraphicsState_class();
        NSGraphicsContext::setCurrentContext(
            NSGraphicsContext::graphicsContextWithBitmapImageRep(&bitmap).as_deref(),
        );
        image.drawInRect(NSRect::new(
            CGPoint::ZERO,
            CGSize::new(f64::from(width), f64::from(height)),
        ));
        NSGraphicsContext::restoreGraphicsState_class();
        bitmap
    }
}

/// The stored colour (red, green, blue, 0 to 255) at pixel (`x`, `y`) from the top left of
/// `bitmap`, read from its samples as they are (`AppKit`'s colour conversions would blur the oracle:
/// a PNG's samples are what a viewer shows).
fn pixel(bitmap: &NSBitmapImageRep, x: isize, y: isize) -> [f64; 3] {
    let at = usize::try_from(y * bitmap.bytesPerRow() + x * bitmap.samplesPerPixel())
        .expect("a pixel inside the bitmap");
    // SAFETY: the offset is inside the bitmap's single plane, which lives as long as `bitmap`.
    let samples = unsafe { std::slice::from_raw_parts(bitmap.bitmapData().add(at), 3) };
    [0, 1, 2].map(|channel| f64::from(samples[channel]))
}

/// Assert that `bitmap` shows `expected` at (`x`, `y`).
fn expect_colour(bitmap: &NSBitmapImageRep, x: isize, y: isize, expected: [f64; 3], what: &str) {
    let got = pixel(bitmap, x, y);
    let off = got
        .iter()
        .zip(expected)
        .map(|(got, wanted)| (got - wanted).abs())
        .fold(0.0, f64::max);
    assert!(
        off <= TOLERANCE,
        "{what}: drew {got:?}, the document declares {expected:?}"
    );
}

/// Check the colours both pages must show, in bitmaps of `width` x `height` pixels.
fn check_pages(first: &NSBitmapImageRep, second: &NSBitmapImageRep, width: isize, height: isize) {
    expect_colour(
        first,
        width / 2,
        height / 2,
        [0.0, 0.0, 255.0],
        "page 1 centre",
    );
    expect_colour(first, 4, 4, [0.0, 0.0, 255.0], "page 1 top-left corner");
    expect_colour(
        first,
        width - 4,
        height - 4,
        [255.0, 0.0, 0.0],
        "page 1 bottom-right corner",
    );
    expect_colour(
        second,
        width / 2,
        height / 2,
        [0.0, 200.0, 0.0],
        "page 2 centre",
    );
}

/// A bitmap read from encoded image bytes (TIFF or PNG).
fn bitmap_of(bytes: &[u8]) -> Retained<NSBitmapImageRep> {
    NSBitmapImageRep::initWithData(NSBitmapImageRep::alloc(), &NSData::with_bytes(bytes))
        .expect("readable image bytes")
}

/// The PDF has two pages of 320 x 180 pt, each showing its declared colours when `PDFKit` draws it.
fn pdf_has_two_pages_of_the_declared_size_and_colours(mtm: MainThreadMarker) {
    let Rendered::Pdf(bytes) = draw(mtm, &json!({"form": "pdf"})) else {
        panic!("a PDF was asked for");
    };
    let data = NSData::with_bytes(&bytes);
    // SAFETY: PDFKit calls on the main thread with live objects.
    let document =
        unsafe { PDFDocument::initWithData(PDFDocument::alloc(), &data) }.expect("a readable PDF");
    assert_eq!(unsafe { document.pageCount() }, 2, "page count");
    let bitmaps: Vec<_> = (0..2)
        .map(|index| {
            let page = unsafe { document.pageAtIndex(index) }.expect("the page");
            let bounds = unsafe { page.boundsForBox(PDFDisplayBox::MediaBox) };
            assert_eq!(
                (bounds.size.width, bounds.size.height),
                (320.0, 180.0),
                "page size in pt"
            );
            // the page drawn by AppKit's PDF representation, which keeps the file's own colours
            let pdf = NSPDFImageRep::imageRepWithData(&data).expect("a PDF image");
            pdf.setCurrentPage(isize::try_from(index).expect("a small index"));
            let image = NSImage::initWithSize(NSImage::alloc(), pdf.size());
            image.addRepresentation(&pdf);
            in_srgb(&image, 320, 180)
        })
        .collect();
    check_pages(&bitmaps[0], &bitmaps[1], 320, 180);
}

/// Two PNGs of the asked pixel size, each showing its declared colours.
fn png_has_two_pictures_of_the_asked_size_and_colours(mtm: MainThreadMarker) {
    let Rendered::Pngs(pages) = draw(mtm, &json!({"form": "png", "pixels": [640, 360]})) else {
        panic!("pictures were asked for");
    };
    assert_eq!(pages.len(), 2, "picture count");
    let bitmaps: Vec<_> = pages.iter().map(|bytes| bitmap_of(bytes)).collect();
    for bitmap in &bitmaps {
        assert_eq!(
            (bitmap.pixelsWide(), bitmap.pixelsHigh()),
            (640, 360),
            "size in pixels"
        );
    }
    check_pages(&bitmaps[0], &bitmaps[1], 640, 360);
}

fn main() {
    let mtm = MainThreadMarker::new().expect("the test target runs on the main thread");
    NSApplication::sharedApplication(mtm)
        .setActivationPolicy(NSApplicationActivationPolicy::Prohibited);
    pdf_has_two_pages_of_the_declared_size_and_colours(mtm);
    println!("test pdf_has_two_pages_of_the_declared_size_and_colours ... ok");
    png_has_two_pictures_of_the_asked_size_and_colours(mtm);
    println!("test png_has_two_pictures_of_the_asked_size_and_colours ... ok");
}
