//! Slide renders: the service asks the page for pictures and keeps them in `.skyde/renders/`.
//!
//! The page owns the one slide-to-PNG renderer. The service asks it for one slide at a time
//! through the host's generic page request `render {slide}`, answered with `{number, total, png}`
//! (`png` is base64): one request never carries more than one picture. The menu item
//! (`slides/render`) writes the files; the agent tool `render` answers one picture as image
//! content.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};
use skyde_service::Error;

use crate::Ctx;
use crate::pytext::{self, b64decode, member};

/// Where the pictures are kept, below the workspace folder.
const RENDERS: &str = ".skyde/renders";
/// The largest slide picture the service accepts, in bytes.
const MAX_PNG: usize = 20 << 20;
const NO_WORKSPACE: &str = "only a workspace keeps slide renders";

/// The PNG bytes of slide `slide` (from 1) and the deck's slide count, drawn by the connected page.
///
/// # Errors
/// The page did not draw it (409): no editor page connected, the page cannot draw, no answer in
/// time, or a picture over the size limit.
async fn picture(ctx: &Ctx, slide: i64) -> Result<(Vec<u8>, u64), Error> {
    let answer = ctx
        .link
        .request(
            "host/page_request",
            json!({"kind": "render", "params": {"slide": slide}}),
        )
        .await
        .map_err(|e| Error::refused(e.to_string(), 409))?;
    let png = b64decode(pytext::string(member(&answer, "png")?)?)?;
    if png.len() > MAX_PNG {
        return Err(Error::refused(
            format!(
                "slide {slide}'s render is over the {} MB limit",
                MAX_PNG >> 20
            ),
            409,
        ));
    }
    let total = member(&answer, "total")?.as_u64().ok_or_else(|| {
        Error::Internal(format!(
            "TypeError: {} is not a slide count",
            pytext::repr(&answer["total"])
        ))
    })?;
    Ok((png, total))
}

/// The pictures of `slides` (numbers from 1) by number; none draws every slide.
async fn pictures(ctx: &Ctx, slides: Option<Vec<i64>>) -> Result<BTreeMap<i64, Vec<u8>>, Error> {
    let mut pngs = BTreeMap::new();
    if let Some(numbers) = slides {
        for number in numbers {
            pngs.insert(number, picture(ctx, number).await?.0);
        }
        return Ok(pngs);
    }
    let (first, total) = picture(ctx, 1).await?;
    pngs.insert(1, first);
    for number in 2..=i64::try_from(total).unwrap_or(i64::MAX) {
        pngs.insert(number, picture(ctx, number).await?.0);
    }
    Ok(pngs)
}

fn failed(path: &Path, e: &std::io::Error) -> Error {
    Error::Internal(format!("{}: {e}", path.display()))
}

/// Make `folder` hold exactly `pngs` (as `<number>.png`).
///
/// The new set is written beside it and swapped in, so no picture of an older render remains.
fn replace_set(folder: &Path, pngs: &BTreeMap<i64, Vec<u8>>) -> Result<(), Error> {
    let beside = |suffix: &str| Path::new(&format!("{}{suffix}", folder.display())).to_path_buf();
    let (staging, old) = (beside(".new"), beside(".old"));
    // what an interrupted swap left would block this one
    for leftover in [&staging, &old] {
        if leftover.exists() {
            fs::remove_dir_all(leftover).map_err(|e| failed(leftover, &e))?;
        }
    }
    fs::create_dir_all(&staging).map_err(|e| failed(&staging, &e))?;
    for (number, png) in pngs {
        let file = staging.join(format!("{number}.png"));
        fs::write(&file, png).map_err(|e| failed(&file, &e))?;
    }
    if folder.exists() {
        fs::rename(folder, &old).map_err(|e| failed(folder, &e))?;
    }
    fs::rename(&staging, folder).map_err(|e| failed(folder, &e))?;
    // the swap is done; the next one clears a leftover
    let _ = fs::remove_dir_all(&old);
    Ok(())
}

/// Write each of `pngs` as `<number>.png` in `folder` through a temporary name and a rename.
fn replace_some(folder: &Path, pngs: &BTreeMap<i64, Vec<u8>>) -> Result<(), Error> {
    fs::create_dir_all(folder).map_err(|e| failed(folder, &e))?;
    for (number, png) in pngs {
        let target = folder.join(format!("{number}.png"));
        let part = folder.join(format!("{number}.png.part"));
        fs::write(&part, png).map_err(|e| failed(&part, &e))?;
        fs::rename(&part, &target).map_err(|e| failed(&target, &e))?;
    }
    Ok(())
}

/// The slide numbers of a `slides` member: none (every slide) or a non-empty list from 1.
fn slide_numbers(asked: &Value) -> Result<Option<Vec<i64>>, Error> {
    if asked.is_null() {
        return Ok(None);
    }
    let Some(list) = asked.as_array().filter(|list| !list.is_empty()) else {
        return Err(Error::refused(
            "slides is a list of slide numbers from 1",
            400,
        ));
    };
    let numbers: Option<Vec<i64>> = list
        .iter()
        .map(|n| n.as_i64().filter(|n| *n >= 1))
        .collect();
    numbers
        .map(Some)
        .ok_or_else(|| Error::refused("a slide number is a whole number from 1", 400))
}

/// `slides/render {slides?}`: write the pictures into `.skyde/renders/`; `{written: [paths]}`.
///
/// `slides` are 1-based numbers; none means every slide and replaces the whole folder, else only
/// those files are replaced. The folder is git-ignored and never mirrored, so it is written
/// directly, not through the host's save path.
///
/// # Errors
/// The folder is no workspace (409), `slides` is malformed (400), or the page did not draw (409).
pub async fn render(params: &Value, ctx: &Ctx) -> Result<Value, Error> {
    let workspace = Path::new(&ctx.workspace);
    if !workspace.join(".skyde").join("workspace.json").is_file() {
        return Err(Error::refused(NO_WORKSPACE, 409));
    }
    let asked = slide_numbers(&params["slides"])?;
    let every = asked.is_none();
    let pngs = pictures(ctx, asked).await?;
    let folder = workspace.join(RENDERS);
    if every {
        replace_set(&folder, &pngs)?;
    } else {
        replace_some(&folder, &pngs)?;
    }
    let written: Vec<String> = pngs.keys().map(|n| format!("{RENDERS}/{n}.png")).collect();
    Ok(json!({"written": written}))
}

/// The agent tool `render {index}` (slide index from 0): the picture as `{image: base64}`.
///
/// # Errors
/// The page did not draw the slide (409).
pub async fn tool(arguments: &Value, ctx: &Ctx) -> Result<Value, Error> {
    let index = member(arguments, "index")?.as_i64().ok_or_else(|| {
        Error::Internal(format!(
            "TypeError: {} is not a slide index",
            pytext::repr(&arguments["index"])
        ))
    })?;
    // the render pair counts slides from 1
    let (png, _) = picture(ctx, index + 1).await?;
    Ok(json!({"image": STANDARD.encode(png)}))
}
