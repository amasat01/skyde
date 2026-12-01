//! The deck file on disk: its front matter and its code fences.

use serde_json::{Map, Value};

use crate::pytext::{is_space, is_word, splitlines, strip};

/// A fenced block of a deck: the text after the opening backticks, the leading `:key: value` lines
/// and the remaining lines.
#[derive(Debug)]
pub struct Block {
    /// The text after the opening backticks, stripped (`{code-cell} python`).
    pub info: String,
    /// The `:key: value` option lines, in order; a repeated key keeps its last value.
    pub options: Map<String, Value>,
    /// The remaining lines joined by newlines.
    pub code: String,
}

impl Block {
    /// The option `key` as text, when the block has it.
    #[must_use]
    pub fn option(&self, key: &str) -> Option<&str> {
        self.options.get(key).and_then(Value::as_str)
    }
}

/// The flat `key: value` pairs of the deck's leading front matter, between the first two `---`
/// lines; empty when there is none.
#[must_use]
pub fn deck_frontmatter(text: &str) -> Map<String, Value> {
    let lines = splitlines(text);
    let mut meta = Map::new();
    if lines.first().is_none_or(|first| strip(first) != "---") {
        return meta;
    }
    let Some(close) = lines[1..].iter().position(|line| strip(line) == "---") else {
        return meta;
    };
    for body in &lines[1..=close] {
        let (key, value) = body.split_once(':').unwrap_or((body, ""));
        if !strip(key).is_empty() {
            let value = strip(value).trim_matches(|c| c == '"' || c == '\'');
            meta.insert(strip(key).to_owned(), Value::from(value));
        }
    }
    meta
}

/// The code fences of a deck, in order.
///
/// This is the page's rule (frontend/deck.js), so the service and the page see the same blocks:
/// only runs of three or more backticks fence (`~~~` does not); a fence closes at a bare line of at
/// least as many backticks and runs to the end of the text when none comes; a fence is not read
/// from inside another one.
#[must_use]
pub fn fenced_blocks(text: &str) -> Vec<Block> {
    let lines = split_lines_of_a_deck(text);
    let mut blocks = Vec::new();
    let mut at = 0;
    while at < lines.len() {
        let line = lines[at];
        at += 1;
        let ticks = line.bytes().take_while(|&b| b == b'`').count();
        if ticks < 3 {
            continue;
        }
        let end = (at..lines.len())
            .find(|&n| closes(lines[n], ticks))
            .unwrap_or(lines.len());
        let mut options = Map::new();
        let mut first_code = at;
        while first_code < end {
            let Some((key, value)) = option_line(lines[first_code]) else {
                break;
            };
            options.insert(key.to_owned(), Value::from(value));
            first_code += 1;
        }
        blocks.push(Block {
            info: strip(&line[ticks..]).to_owned(),
            options,
            code: lines[first_code..end].join("\n"),
        });
        at = end + 1;
    }
    blocks
}

/// The lines of a deck as the page splits them: at `\n`, a `\r` before it belonging to the break.
fn split_lines_of_a_deck(text: &str) -> Vec<&str> {
    let mut lines: Vec<&str> = text.split('\n').collect();
    let last = lines.len() - 1;
    for line in &mut lines[..last] {
        *line = line.strip_suffix('\r').unwrap_or(line);
    }
    lines
}

/// True when `line` closes a fence opened with `ticks` backticks: that many or more, then only
/// white space.
fn closes(line: &str, ticks: usize) -> bool {
    let run = line.bytes().take_while(|&b| b == b'`').count();
    run >= ticks && line[run..].chars().all(is_space)
}

/// `(key, value)` of an option line `:key: value`.
fn option_line(line: &str) -> Option<(&str, &str)> {
    let rest = line.strip_prefix(':')?;
    let (key, value) = rest.split_once(':')?;
    if key.is_empty() || !key.chars().all(|c| is_word(c) || c == '-') {
        return None;
    }
    Some((key, strip(value)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fence_runs_to_a_bare_line_of_as_many_backticks_and_a_longer_one_hides_shorter_ones() {
        let found = fenced_blocks("````py\n```x\n:a: b\n````\n```{code-cell}\n:id: k\n1\n");
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].code, "```x\n:a: b");
        assert_eq!(
            (found[1].option("id"), found[1].code.as_str()),
            (Some("k"), "1\n")
        );
    }

    #[test]
    fn the_front_matter_is_the_flat_pairs_between_the_first_two_rules() {
        let meta = deck_frontmatter("---\na: 'x'\n: skipped\nb:c\n---\nz: 1\n");
        assert_eq!(Value::Object(meta), serde_json::json!({"a": "x", "b": "c"}));
        assert!(deck_frontmatter("# no front matter\n---\n").is_empty());
    }
}
