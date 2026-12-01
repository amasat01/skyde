//! What a deck brings into a workspace: the files it references and its old snapshots.
//!
//! The host makes the workspace; this module only names what is copied into it, from the deck.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;
use skyde_service::Error;

use crate::deckfile::deck_frontmatter;
use crate::paths::{basename, dirname, is_inside, normpath, realpath, relpath, text};
use crate::pytext::{is_space, is_word};
use crate::themes::is_url;

/// The media a deck shows and the host serves next to it (the host's list of served types).
const MEDIA_EXT: [&str; 11] = [
    "png", "jpg", "jpeg", "gif", "svg", "webp", "mp4", "webm", "mov", "woff2", "css",
];

/// What a plain deck brings into a workspace.
#[derive(Debug, Default)]
pub struct WorkspaceCopy {
    /// Path in the workspace (relative to the deck's folder) to the file it is copied from.
    pub files: Vec<(String, String)>,
    /// Path in the workspace to the folder it is copied from (the host walks each).
    pub trees: Vec<(String, String)>,
    /// The `template:` value the workspace's copy of the deck must carry (its template came from
    /// outside the deck's folder or was spelled as an absolute path), none when the deck's own
    /// value stays.
    pub template: Option<String>,
}

/// Set `key` of an ordered list of pairs; an existing key keeps its place.
fn put(list: &mut Vec<(String, String)>, key: String, value: String) {
    match list.iter_mut().find(|(k, _)| *k == key) {
        Some(pair) => pair.1 = value,
        None => list.push((key, value)),
    }
}

/// The text of a deck file, byte-exact.
///
/// # Errors
/// The file cannot be read or is not UTF-8.
pub fn read_text(path: &Path) -> Result<String, Error> {
    let bytes = fs::read(path).map_err(|e| Error::Internal(format!("{}: {e}", path.display())))?;
    String::from_utf8(bytes).map_err(|e| Error::Internal(format!("{}: {e}", path.display())))
}

/// The text of a style sheet, unreadable bytes replaced.
fn read_lossy(path: &Path) -> Result<String, Error> {
    fs::read(path)
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .map_err(|e| Error::Internal(format!("{}: {e}", path.display())))
}

/// `word` with its `%XX` escapes decoded as UTF-8 (a broken one stays as it is).
fn unquote(word: &str) -> String {
    let bytes = word.as_bytes();
    let digit = |at: usize| bytes.get(at).and_then(|&b| char::from(b).to_digit(16));
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if let (b'%', Some(high), Some(low)) = (bytes[at], digit(at + 1), digit(at + 2)) {
            out.push(u8::try_from(high * 16 + low).unwrap_or_default());
            at += 3;
        } else {
            out.push(bytes[at]);
            at += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A letter as the case-blind comparisons of the deck rules read it (the four letters outside
/// ASCII that fold to ASCII ones are folded too).
fn fold(c: char) -> char {
    match c {
        '\u{131}' | '\u{130}' => 'i',
        '\u{17f}' => 's',
        '\u{212a}' => 'k',
        c => c.to_ascii_lowercase(),
    }
}

/// The length in characters of the media extension `chars` starts with, when a word boundary
/// follows it.
fn extension_at(chars: &[char]) -> Option<usize> {
    MEDIA_EXT.iter().find_map(|ext| {
        let length = ext.chars().count();
        let same =
            chars.len() >= length && ext.chars().zip(chars).all(|(want, &got)| fold(got) == want);
        (same && !chars.get(length).is_some_and(|&c| is_word(c))).then_some(length)
    })
}

fn is_media_char(c: char) -> bool {
    is_word(c) || "@%+./-".contains(c)
}

/// The path-like words of `body` that end in a media extension: a run of word characters and
/// `@%+./-` whose last `.ext` is a served extension standing at a word boundary.
fn media_words(body: &str) -> Vec<String> {
    let chars: Vec<char> = body.chars().collect();
    let mut found = Vec::new();
    let mut at = 0;
    while at < chars.len() {
        if !is_media_char(chars[at]) {
            at += 1;
            continue;
        }
        let run_end = (at..chars.len())
            .find(|&n| !is_media_char(chars[n]))
            .unwrap_or(chars.len());
        // the longest word wins, so the last dot that starts a served extension ends it
        let end = (at + 1..run_end)
            .rev()
            .filter(|&dot| chars[dot] == '.')
            .find_map(|dot| extension_at(&chars[dot + 1..]).map(|length| dot + 1 + length));
        match end {
            Some(end) => {
                found.push(chars[at..end].iter().collect());
                at = end;
            }
            None => at = run_end,
        }
    }
    found
}

/// The `url(...)` references of a style sheet, quotes and surrounding space removed.
fn css_urls(sheet: &str) -> Vec<String> {
    let chars: Vec<char> = sheet.chars().collect();
    let mut found = Vec::new();
    let mut at = 0;
    while at < chars.len() {
        let after = at + 4;
        if !chars[at..].starts_with(&['u', 'r', 'l', '(']) {
            at += 1;
            continue;
        }
        match css_url_at(&chars, after) {
            Some((reference, end)) => {
                found.push(reference);
                at = end;
            }
            None => at += 1,
        }
    }
    found
}

/// The reference and the end of the `url(` whose argument starts at `from`: optional space, an
/// optional quote, characters up to a quote or `)`, the same quote, optional space, `)`.
fn css_url_at(chars: &[char], from: usize) -> Option<(String, usize)> {
    let spaces = chars[from..].iter().take_while(|&&c| is_space(c)).count();
    // the space is given back one character at a time when the argument is empty without it
    (0..=spaces).rev().find_map(|skipped| {
        let start = from + skipped;
        let quote = chars
            .get(start)
            .copied()
            .filter(|c| matches!(c, '\'' | '"'));
        let body = start + usize::from(quote.is_some());
        let length = chars[body.min(chars.len())..]
            .iter()
            .take_while(|&&c| !matches!(c, '\'' | '"' | ')'))
            .count();
        let end = body + length;
        let closed = match quote {
            Some(q) => (chars.get(end) == Some(&q)).then_some(end + 1),
            None => Some(end),
        }?;
        let tail = closed
            + chars[closed.min(chars.len())..]
                .iter()
                .take_while(|&&c| is_space(c))
                .count();
        (length > 0 && chars.get(tail) == Some(&')'))
            .then(|| (chars[body..end].iter().collect(), tail + 1))
    })
}

/// The decks named by `include` fences: lines of three or more backticks, `{include}`, white
/// space and one word.
fn included_names(text: &str) -> Vec<&str> {
    text.split('\n')
        .filter_map(|line| {
            let rest = line.trim_start_matches('`');
            let named = rest.strip_prefix("{include}")?;
            let word = named.trim_start_matches([' ', '\t']);
            let word = word.trim_end_matches([' ', '\t']);
            let spaced = named.len() > word.len();
            let one_word = !word.is_empty() && !word.chars().any(is_space);
            (line.len() - rest.len() >= 3 && spaced && one_word).then_some(word)
        })
        .collect()
}

/// What the plain deck at `deck` brings into a workspace.
///
/// The files keep the layout they have relative to the deck's folder, so the deck text needs no
/// change. They are the included decks, the template (a `.pptx`), every media word of the deck
/// and its includes that names an existing file inside the folder (a percent-encoded name is
/// decoded first, as the host does when it serves it), and what the copied style sheets load
/// with `url(...)`. A template that is a whole Sphinx folder is a `trees` entry: the host walks
/// it. A template outside the deck's folder goes to `assets/<its name>` and the workspace's deck
/// is pointed there.
///
/// # Errors
/// A file cannot be read, or the template's place in the workspace is taken by another file.
pub fn referenced_files(deck: &Path) -> Result<WorkspaceCopy, Error> {
    let base = deck.parent().unwrap_or(Path::new("")).to_path_buf();
    let deck_text = read_text(deck)?;
    let mut copy = WorkspaceCopy::default();
    let mut texts = vec![deck_text.clone()];
    for name in included_names(&deck_text) {
        if name.ends_with(".md")
            && let Some((_, full)) = add(&base, &mut copy.files, name, false)
        {
            texts.push(read_text(Path::new(&full))?);
        }
    }
    for body in &texts {
        for word in media_words(body) {
            add(&base, &mut copy.files, &word, true);
        }
    }
    copy.template = place_template(&base, &deck_text, &mut copy)?;
    follow_style_sheets(&base, &mut copy.files)?;
    Ok(copy)
}

/// Record the file `rel` (relative to the deck's folder) when it exists inside it; its normal
/// path and real path.
fn add(
    base: &Path,
    files: &mut Vec<(String, String)>,
    rel: &str,
    encoded: bool,
) -> Option<(String, String)> {
    let rel = normpath(&if encoded {
        unquote(rel)
    } else {
        rel.to_owned()
    });
    let full = realpath(&base.join(&rel));
    if rel.starts_with('/') || !is_inside(base, &full) || !full.is_file() {
        return None;
    }
    put(files, rel.clone(), text(&full));
    Some((rel, text(&full)))
}

/// The template of the deck as a workspace copy carries it: a file or a Sphinx folder joins
/// `copy`; the answer is the value the copy's `template:` must hold when it is not the deck's own.
fn place_template(
    base: &Path,
    deck_text: &str,
    copy: &mut WorkspaceCopy,
) -> Result<Option<String>, Error> {
    let meta = deck_frontmatter(deck_text);
    let template = meta
        .get("template")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if template.is_empty() || is_url(template) {
        return Ok(None);
    }
    let full = realpath(&base.join(template));
    let mut target = normpath(template);
    let mut rewrite = None;
    if full.exists() && is_inside(base, &full) {
        // one layout, as `add` makes it
        target = relpath(&full, &realpath(base));
        if target != normpath(template) {
            rewrite = Some(target.clone());
        }
    } else if full.exists() {
        target = format!("assets/{}", basename(&text(&full)));
        let taken = copy
            .files
            .iter()
            .any(|(rel, _)| *rel == target || rel.starts_with(&format!("{target}/")));
        if taken {
            return Err(Error::refused(
                format!(
                    "{target} is taken by another file the deck references: rename the template \
                     or that file, then make the workspace"
                ),
                409,
            ));
        }
        rewrite = Some(target.clone());
    }
    if full.is_dir() {
        put(&mut copy.trees, target.clone(), text(&full));
    }
    if full.is_file() {
        put(&mut copy.files, target, text(&full));
    }
    Ok(rewrite)
}

/// Add what the copied style sheets load with `url(...)`, and what those sheets load in turn.
fn follow_style_sheets(base: &Path, files: &mut Vec<(String, String)>) -> Result<(), Error> {
    let mut followed: Vec<String> = Vec::new();
    let mut sheets: Vec<String> = files
        .iter()
        .filter(|(rel, _)| rel.ends_with(".css"))
        .map(|(rel, _)| rel.clone())
        .collect();
    while let Some(sheet) = sheets.pop() {
        followed.push(sheet.clone());
        let source = files
            .iter()
            .find(|(rel, _)| *rel == sheet)
            .map(|(_, full)| full.clone());
        let body = read_lossy(Path::new(source.as_deref().unwrap_or_default()))?;
        for reference in css_urls(&body) {
            let reference = reference.split(['?', '#']).next().unwrap_or_default();
            if reference.is_empty() || names_a_scheme_or_root(reference) {
                continue;
            }
            let joined = Path::new(dirname(&sheet)).join(reference);
            if let Some((rel, _)) = add(base, files, &text(&joined), true)
                && rel.ends_with(".css")
                && !followed.contains(&rel)
            {
                sheets.push(rel);
            }
        }
    }
    Ok(())
}

/// True when a reference is a `data:` or `http:` style URL, or starts at the root.
fn names_a_scheme_or_root(reference: &str) -> bool {
    if reference.starts_with('/') {
        return true;
    }
    let mut chars = reference.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars
            .find(|&c| !(is_word(c) || "+.-".contains(c)))
            .is_some_and(|c| c == ':')
}

/// `text` with the front matter's `template:` value replaced by `template`.
///
/// # Errors
/// The deck has no front matter to carry the template.
pub fn point_template_at(text: &str, template: &str) -> Result<String, Error> {
    let Some((start, end)) = front_matter_body(text) else {
        return Err(Error::Internal(format!(
            "ValueError({})",
            crate::pytext::quoted(
                "the deck has no front matter to carry a template: add a `---` block"
            )
        )));
    };
    let body = &text[start..end];
    let mut replaced = String::with_capacity(body.len());
    let mut done = false;
    for line in body.split_inclusive('\n') {
        let (content, newline) = line.strip_suffix('\n').map_or((line, ""), |c| (c, "\n"));
        if !done && content.starts_with("template:") {
            replaced.push_str(&["template: ", template, newline].concat());
            done = true;
        } else {
            replaced.push_str(line);
        }
    }
    Ok(format!("{}{replaced}{}", &text[..start], &text[end..]))
}

/// The byte range of the front matter's body: the text between a first `---` line and the next
/// `---` line (a blank body does not count).
fn front_matter_body(text: &str) -> Option<(usize, usize)> {
    let after_dashes = text.strip_prefix("---")?;
    let blank = after_dashes.len() - after_dashes.trim_start_matches([' ', '\t']).len();
    let rest = &after_dashes[blank..];
    let line_break = if rest.starts_with("\r\n") {
        2
    } else {
        usize::from(rest.starts_with('\n'))
    };
    if line_break == 0 {
        return None;
    }
    let start = 3 + blank + line_break;
    (start..=text.len())
        .find(|&at| text.is_char_boundary(at) && closes_front_matter(&text[at..]))
        .map(|end| (start, end))
}

/// True when `rest` starts with the line break and `---` line that end a front matter.
fn closes_front_matter(rest: &str) -> bool {
    let Some(after_break) = rest
        .strip_prefix("\r\n")
        .or_else(|| rest.strip_prefix('\n'))
    else {
        return false;
    };
    let Some(after_dashes) = after_break.strip_prefix("---") else {
        return false;
    };
    let tail = after_dashes.trim_start_matches([' ', '\t']);
    tail.is_empty() || tail.starts_with('\n') || tail.starts_with("\r\n")
}

/// `(name, text)` of the `<deck>.snapshots/` folder older app versions kept, oldest first.
///
/// A folder that is a link leading out of the deck's folder counts as empty.
///
/// # Errors
/// A snapshot cannot be read.
pub fn snapshots_oldest_first(deck: &Path) -> Result<Vec<(String, String)>, Error> {
    let folder = PathBuf::from(format!("{}.snapshots", deck.display()));
    let inside = deck
        .parent()
        .is_some_and(|parent| is_inside(parent, &folder));
    if !folder.is_dir() || !inside {
        return Ok(Vec::new());
    }
    let failed =
        |path: &Path, e: std::io::Error| Error::Internal(format!("{}: {e}", path.display()));
    let mut files: Vec<(u128, String)> = Vec::new();
    for entry in fs::read_dir(&folder)
        .map_err(|e| failed(&folder, e))?
        .flatten()
    {
        let path = entry.path();
        if entry.file_name().to_string_lossy().ends_with(".md") {
            let modified = fs::metadata(&path)
                .and_then(|meta| meta.modified())
                .map_err(|e| failed(&path, e))?;
            let since = modified.duration_since(std::time::UNIX_EPOCH);
            files.push((since.map_or(0, |d| d.as_nanos()), text(&path)));
        }
    }
    files.sort();
    files
        .into_iter()
        .map(|(_, path)| {
            let file = basename(&path);
            let name = file[..file.len() - ".md".len()].to_owned();
            read_text(Path::new(&path)).map(|body| (name, body))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_words_end_at_the_last_served_extension_of_the_longest_word() {
        assert_eq!(
            media_words("![a](x/pic.PNG) b.png.css, c.pngx d.jpeg."),
            ["x/pic.PNG", "b.png.css", "d.jpeg"]
        );
    }

    #[test]
    fn a_style_sheet_names_its_files_with_or_without_quotes() {
        assert_eq!(
            css_urls("a{b:url( 'f.woff2' )} c{d:url(g.png?x)} e{f:url()} h{i:url(\"k\")}"),
            ["f.woff2", "g.png?x", "k"]
        );
    }

    #[test]
    fn an_include_fence_names_one_deck_and_a_carriage_return_spoils_it() {
        assert_eq!(
            included_names(
                "```{include} a.md\n````{include}\tb.md  \n``{include} c.md\n```{include} d.md\r\n"
            ),
            ["a.md", "b.md"]
        );
    }

    #[test]
    fn the_template_line_of_the_front_matter_is_replaced_and_nothing_else() {
        let text = "---\r\ntitle: T\r\ntemplate: old\r\n---\r\n# One\n";
        assert_eq!(
            point_template_at(text, "new").ok().as_deref(),
            Some("---\r\ntitle: T\r\ntemplate: new\r\n---\r\n# One\n")
        );
        assert!(point_template_at("# One\n", "new").is_err());
    }

    #[test]
    fn percent_escapes_decode_as_utf8() {
        assert_eq!(unquote("a%20b%C3%A9%zz%2"), "a bé%zz%2");
    }
}
