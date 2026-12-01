//! The .pptx export: the presentation a page's export post
//! describes, written as Office Open XML.
//!
//! The deck's `.pptx` template is copied (its masters, layouts and theme) without its slides and
//! the new slides are added to it; with none, a presentation of our own is written first.
//!
//! A slide uses the template layout the slide view shows for its `layout` value, and its text
//! fills that layout's placeholders (see `slide::build_slide`). A template without a layout for
//! the value refuses the export by name; without a template every slide uses the Blank layout.

mod assemble;
mod highlight;
mod markup;
mod pieces;
mod shape;
mod slide;

use std::path::Path;

use serde_json::Value;
use skyde_service::Error;

use self::assemble::{Base, Layout, Look, NewSlide, skeleton};
use self::slide::{Media, Style, build_slide};
use crate::themes::is_powerpoint_file;
use crate::themes::pptx::{layout_name, load_theme};
use crate::theming::named_template;

/// True when `path` lies inside the folder `base`, symbolic links resolved.
fn is_inside(base: &Path, path: &Path) -> bool {
    match (base.canonicalize(), path.canonicalize()) {
        (Ok(base), Ok(path)) => path.starts_with(base),
        _ => false,
    }
}

/// The package every export starts from, with the template's theme JSON (the one the slide view
/// reads) when there is a template: the `PowerPoint` template the deck names, relative to its
/// folder as the slide view reads it; a deck that names none gets a presentation of our own with the page's
/// fonts and colours.
///
/// # Errors
/// The deck names a `PowerPoint` template that is missing or unreadable.
fn open_base(spec: &Value, deck_dir: &Path, style: &Style) -> Result<(Base, Option<Value>), Error> {
    let template = spec["template"].as_str().unwrap_or_default();
    if is_powerpoint_file(Path::new(template)) {
        let path = named_template(template, deck_dir)?;
        let bytes = std::fs::read(&path)
            .map_err(|defect| Error::refused(format!("cannot read {template}: {defect}"), 400))?;
        return Ok((Base::open(bytes)?, Some(load_theme(&path)?)));
    }
    let look = Look {
        head: style.head_name.clone(),
        body: style.body_name.clone(),
        fg: style.fg.clone().unwrap_or_else(|| "000000".to_owned()),
        bg: style.bg.clone().unwrap_or_else(|| "FFFFFF".to_owned()),
    };
    Ok((Base::open(assemble::zip_parts(&skeleton(&look))?)?, None))
}

/// The layout a slide whose `layout:` value is `wanted` is written on: with a template the layout
/// the slide view shows for it (`layout_name`); without one the presentation's own Blank layout.
///
/// # Errors
/// The template has no layout for `wanted`; the message names it and lists the template's own.
fn slide_layout<'a>(
    base: &'a Base,
    theme: Option<&Value>,
    wanted: &str,
) -> Result<&'a Layout, Error> {
    let Some(theme) = theme else {
        return base
            .layout_named("Blank")
            .ok_or_else(|| Error::refused("the presentation has no Blank layout", 500));
    };
    layout_name(theme, wanted)
        .and_then(|name| base.layout_named(name))
        .ok_or_else(|| {
            let known: Vec<&str> = theme["layouts"]
                .as_object()
                .map_or_else(Vec::new, |layouts| {
                    layouts.keys().map(String::as_str).collect()
                });
            Error::refused(
                format!(
                    "the template has no layout \"{wanted}\" (its layouts: {})",
                    known.join(", ")
                ),
                400,
            )
        })
}

/// The .pptx bytes of the presentation `spec` describes: `{template, slides: [{notes, items:
/// [{type, rect, stage, images, diagram, text, id, code, for, opts, shape, role}], layout}]}`
/// as the page sends it (`layout` the layout the slide view uses, `default` when the slide names
/// none; `role` the box an item belongs to; `rect` the item's own place and `stage` where the slide view lays it out, `images`
/// and `diagram` the places of its pictures there), rects in percent of the slide, and optionally
/// the page's look: `fg`, `bg`, `panel` colours, `fonts: {head, body, code}` and `hl: {keyword,
/// string, number, comment, func, type}` syntax colours. Relative
/// images are read from `deck_dir` and nothing outside it, the template as the slide view reads it;
/// `outputs` are the deck's saved cell outputs by cell id.
///
/// # Errors
/// The template or an image cannot be read, or the post does not fit; the message names it.
pub fn build(spec: &Value, deck_dir: &Path, outputs: &Value) -> Result<Vec<u8>, Error> {
    let style = Style::of(spec);
    let (mut base, theme) = open_base(spec, deck_dir, &style)?;
    let slides = spec["slides"]
        .as_array()
        .ok_or_else(|| Error::refused("the export has no slides list", 400))?;
    let mut media = Media::default();
    let mut built: Vec<NewSlide> = Vec::new();
    let mut asked = pieces::Asked::default();
    for slide in slides {
        let layout = slide_layout(
            &base,
            theme.as_ref(),
            slide["layout"].as_str().unwrap_or_default(),
        )?;
        asked.ask(layout, slide)?;
        built.push(build_slide(
            slide,
            &style,
            deck_dir,
            outputs,
            &mut media,
            [base.width, base.height],
            layout,
        )?);
    }
    base.place_pieces(&asked.plan())?;
    base.finish(&built, &media.items)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a failed unwrap is the test's failure")]

    use std::io::Read as _;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use serde_json::json;

    use super::*;
    use crate::themes::pptx::tests::fixtures::{LAYOUT_PICTURE, corp_with_layout_picture};

    /// The slide size of the fixture template, in EMU.
    const SLIDE: [i64; 2] = [12_192_000, 6_858_000];

    /// The EMU of `percent` of `whole`, in whole-number arithmetic (the oracle for the export's).
    fn emu(whole: i64, percent: i64) -> i64 {
        whole * percent / 100
    }

    /// A slide on the layout "Title Only" posting the template members `template`.
    fn slide(template: &Value) -> Value {
        json!({"layout": "Title Only", "template": template, "items": []})
    }

    /// The parts `names` of the .pptx the deck `slides` exports on the fixture template.
    fn exported(slides: &[Value], names: &[&str]) -> Result<Vec<String>, Error> {
        // one folder per call: the tests run side by side
        static CALLS: AtomicUsize = AtomicUsize::new(0);
        let folder = std::env::temp_dir().join(format!(
            "pieces-{}-{}",
            std::process::id(),
            CALLS.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("corp.pptx"), corp_with_layout_picture()).unwrap();
        let spec = json!({"template": "corp.pptx", "slides": slides});
        let built = build(&spec, &folder, &json!({}));
        std::fs::remove_dir_all(&folder).unwrap();
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(built?)).unwrap();
        Ok(names
            .iter()
            .map(|name| {
                let mut text = String::new();
                archive
                    .by_name(name)
                    .unwrap()
                    .read_to_string(&mut text)
                    .unwrap();
                text
            })
            .collect())
    }

    const LAYOUT: &str = "ppt/slideLayouts/slideLayout6.xml";
    const MASTER: &str = "ppt/slideMasters/slideMaster1.xml";

    #[test]
    fn a_moved_layout_picture_is_written_at_the_posted_place_in_emu() {
        let post = json!({"Layout-Logo": [10, 20, 30, 15]});
        let [xml] = exported(&[slide(&post)], &[LAYOUT])
            .unwrap()
            .try_into()
            .unwrap();
        let tree = crate::themes::pptx::xml::Node::parse(xml.as_bytes(), "layout").unwrap();
        let pic = tree
            .at("cSld/spTree")
            .unwrap()
            .children("pic")
            .find(|pic| {
                pic.at("nvPicPr/cNvPr").and_then(|n| n.attr("name")) == Some(LAYOUT_PICTURE.0)
            })
            .unwrap();
        let attr =
            |path: &str, name: &str| pic.at(path).unwrap().attr(name).unwrap().parse::<i64>();
        assert_eq!(attr("spPr/xfrm/off", "x"), Ok(emu(SLIDE[0], 10)));
        assert_eq!(attr("spPr/xfrm/off", "y"), Ok(emu(SLIDE[1], 20)));
        assert_eq!(attr("spPr/xfrm/ext", "cx"), Ok(emu(SLIDE[0], 30)));
        assert_eq!(attr("spPr/xfrm/ext", "cy"), Ok(emu(SLIDE[1], 15)));
    }

    #[test]
    fn a_hidden_layout_picture_is_absent_and_the_masters_stays() {
        let post = json!({"Layout-Logo": "hidden"});
        let [layout, master] = exported(&[slide(&post)], &[LAYOUT, MASTER])
            .unwrap()
            .try_into()
            .unwrap();
        assert!(!layout.contains(LAYOUT_PICTURE.0), "{layout}");
        assert!(master.contains("<p:pic>"));
    }

    /// The frame of the top-level picture named `name` in the layout or master `xml`, in EMU:
    /// `[x, y, cx, cy]`; none when it has no such picture.
    fn picture_frame(xml: &str, name: &str) -> Option<[i64; 4]> {
        let tree = crate::themes::pptx::xml::Node::parse(xml.as_bytes(), "a part").unwrap();
        let pic = tree
            .at("cSld/spTree")?
            .children("pic")
            .find(|pic| pic.at("nvPicPr/cNvPr").and_then(|n| n.attr("name")) == Some(name))?;
        let number = |path: &str, attr: &str| pic.at(path)?.attr(attr)?.parse().ok();
        Some([
            number("spPr/xfrm/off", "x")?,
            number("spPr/xfrm/off", "y")?,
            number("spPr/xfrm/ext", "cx")?,
            number("spPr/xfrm/ext", "cy")?,
        ])
    }

    /// The `id` of every shape in `xml`.
    fn shape_ids(xml: &str) -> Vec<String> {
        let tree = crate::themes::pptx::xml::Node::parse(xml.as_bytes(), "a part").unwrap();
        tree.descendants()
            .into_iter()
            .filter(|node| node.name == "cNvPr")
            .filter_map(|node| node.attr("id").map(str::to_owned))
            .collect()
    }

    const TITLE_SLIDE: &str = "ppt/slideLayouts/slideLayout1.xml";

    #[test]
    fn a_layout_that_moves_its_masters_picture_takes_over_the_master_and_another_layout_keeps_it() {
        let moved = slide(&json!({"pic": [50, 50, 10, 10]}));
        let other = json!({"layout": "Title Slide", "items": []});
        let [layout, other_layout, master, rels] = exported(
            &[moved, other],
            &[
                LAYOUT,
                TITLE_SLIDE,
                MASTER,
                "ppt/slideLayouts/_rels/slideLayout6.xml.rels",
            ],
        )
        .unwrap()
        .try_into()
        .unwrap();
        // the moved layout shows its own copy at the posted place, beneath its own picture
        let want = [
            emu(SLIDE[0], 50),
            emu(SLIDE[1], 50),
            emu(SLIDE[0], 10),
            emu(SLIDE[1], 10),
        ];
        assert_eq!(picture_frame(&layout, "pic"), Some(want));
        assert!(layout.contains("showMasterSp=\"0\""), "{layout}");
        assert!(layout.find("name=\"pic\"").unwrap() < layout.find(LAYOUT_PICTURE.0).unwrap());
        // the master's other artwork came along, and no shape id repeats
        assert!(layout.contains("name=\"Band\""), "{layout}");
        let ids = shape_ids(&layout);
        let unique: std::collections::HashSet<_> = ids.iter().collect();
        assert_eq!(ids.len(), unique.len(), "{ids:?}");
        // the copy's image is reached by a relationship of the layout
        let embed = layout
            .split("r:embed=\"")
            .nth(1)
            .and_then(|rest| rest.split('"').next())
            .unwrap();
        assert!(rels.contains(&format!("Id=\"{embed}\"")), "{rels}");
        // the other layout keeps the master: its picture is the master's, at the master's place
        assert!(picture_frame(&other_layout, "pic").is_none());
        assert!(!other_layout.contains("showMasterSp=\"0\""));
        assert_eq!(
            picture_frame(&master, "pic"),
            Some([10, 10, 300_000, 300_000])
        );
    }

    #[test]
    fn a_layout_that_hides_its_masters_picture_loses_it_and_the_master_keeps_it() {
        let [layout, master] = exported(&[slide(&json!({"pic": "hidden"}))], &[LAYOUT, MASTER])
            .unwrap()
            .try_into()
            .unwrap();
        assert!(picture_frame(&layout, "pic").is_none() && layout.contains("name=\"Band\""));
        assert!(picture_frame(&master, "pic").is_some());
    }

    #[test]
    fn slides_of_one_layout_that_place_a_picture_differently_are_refused_by_its_name() {
        let slides = [
            slide(&json!({"Layout-Logo": [10, 20, 30, 15]})),
            slide(&json!({"Layout-Logo": [11, 20, 30, 15]})),
        ];
        let defect = exported(&slides, &[LAYOUT]).unwrap_err().to_string();
        assert!(defect.contains("Layout-Logo"), "{defect}");
    }

    #[test]
    fn a_member_that_is_no_place_is_refused_by_its_name() {
        let defect = exported(&[slide(&json!({"Layout-Logo": [1, 2]}))], &[LAYOUT])
            .unwrap_err()
            .to_string();
        assert!(defect.contains("Layout-Logo"), "{defect}");
    }

    #[test]
    fn a_footer_style_member_sets_the_size_colour_font_and_weight_of_its_run() {
        let post = json!({"footer_size": 14, "footer_color": "#335E6F",
                          "footer_font": "Arial", "footer_bold": true});
        let footer = json!({"type": "md", "role": "footer", "text": "Live code demo",
                            "stage": {"x": 4, "y": 93, "w": 40, "h": 5}});
        let deck = json!({"layout": "Title Only", "template": post, "items": [footer]});
        let [xml] = exported(&[deck], &["ppt/slides/slide1.xml"])
            .unwrap()
            .try_into()
            .unwrap();
        // 14 stage px of a 1920 px stage on a slide of SLIDE[0] EMU (12700 EMU a point)
        let points: f64 = 14.0 * (12_192_000.0 / 12_700.0) / 1920.0;
        assert!(
            xml.contains(&format!("sz=\"{}\"", (points * 100.0).round())),
            "{xml}"
        );
        assert!(
            xml.contains("335E6F") && xml.contains("typeface=\"Arial\"") && xml.contains("b=\"1\""),
            "{xml}"
        );
    }

    #[test]
    fn a_footer_align_and_valign_member_set_the_paragraph_and_the_anchor() {
        let post = json!({"footer_align": "center", "footer_valign": "bottom"});
        let footer = json!({"type": "md", "role": "footer", "text": "Live code demo",
                            "stage": {"x": 4, "y": 93, "w": 40, "h": 5}});
        let deck = json!({"layout": "Title Only", "template": post, "items": [footer]});
        let [xml] = exported(&[deck], &["ppt/slides/slide1.xml"])
            .unwrap()
            .try_into()
            .unwrap();
        assert!(
            xml.contains("algn=\"ctr\"") && xml.contains("anchor=\"b\""),
            "{xml}"
        );
        let plain = json!({"layout": "Title Only", "template": {"footer_align": "right"},
                           "items": [{"type": "md", "role": "footer", "text": "x",
                                      "stage": {"x": 4, "y": 93, "w": 40, "h": 5}}]});
        let [xml] = exported(&[plain], &["ppt/slides/slide1.xml"])
            .unwrap()
            .try_into()
            .unwrap();
        assert!(
            xml.contains("algn=\"r\"") && !xml.contains("anchor=\"b\""),
            "{xml}"
        );
    }
}
