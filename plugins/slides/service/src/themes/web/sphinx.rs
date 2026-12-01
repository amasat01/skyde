//! A Sphinx folder as a theme source: its `conf.py` is READ (never run) for the few literal values
//! that matter, and the page to sample is its built `_build/html/index.html` or a minimal stand-in
//! build made in the cache, with the user's own interpreter.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

use super::{Asker, file_url};
use skyde_service::Error;

/// The `conf.py` settings the importer reads.
const CONF_KEYS: [&str; 10] = [
    "html_theme",
    "html_logo",
    "html_favicon",
    "html_static_path",
    "html_css_files",
    "templates_path",
    "project",
    "pygments_style",
    "source_suffix",
    "extensions",
];
/// Extensions that change how pages look: the only ones a retry keeps.
const LOOK_EXTENSIONS: [&str; 8] = [
    "sphinx_design",
    "sphinx_copybutton",
    "sphinx_togglebutton",
    "sphinx_book_theme",
    "pydata_sphinx_theme",
    "furo",
    "myst_parser",
    "sphinx_inline_tabs",
];
/// Seconds a Sphinx build may take.
const SPHINX_SECONDS: u64 = 180;

const SYNTH_RST: &str = "Sample page
===========

A paragraph with a `link <https://example.org>`_ and ``inline code``.

Second heading
--------------

* a bullet
* another bullet

1. a numbered item
2. another numbered item

Third heading
~~~~~~~~~~~~~

+-------+-------+
| head  | head  |
+=======+=======+
| cell  | cell  |
+-------+-------+

.. code-block:: python

   def greet(name):
       return \"hello \" + str(12)  # comment

   class Greeter: pass

.. note:: A note admonition.

.. warning:: A warning admonition.

.. toctree::

   page1
   page2
";
const SYNTH_MD: &str = "# Sample page

A paragraph with a [link](https://example.org) and `inline code`.

## Second heading

* a bullet
* another bullet

1. a numbered item
2. another numbered item

### Third heading

| head | head |
|------|------|
| cell | cell |

```python
def greet(name):
    return \"hello \" + str(12)  # comment

class Greeter: pass
```

```{note}
A note admonition.
```

```{warning}
A warning admonition.
```

```{toctree}
page1
page2
```
";

/// A reader of the Python literals of a `conf.py` statement.
struct Literal<'a> {
    text: &'a [u8],
    at: usize,
}

impl Literal<'_> {
    /// Skip spaces, newlines, comments and backslash continuations.
    fn skip(&mut self) {
        while let Some(&c) = self.text.get(self.at) {
            if c == b'#' {
                while self.text.get(self.at).is_some_and(|&b| b != b'\n') {
                    self.at += 1;
                }
            } else if c.is_ascii_whitespace() || c == b'\\' {
                self.at += 1;
            } else {
                break;
            }
        }
    }

    fn eat(&mut self, byte: u8) -> bool {
        self.skip();
        let found = self.text.get(self.at) == Some(&byte);
        self.at += usize::from(found);
        found
    }

    /// One literal value: a string (adjacent ones joined), number, `True`/`False`/`None`, list,
    /// tuple or dict. Anything else (a name, a call, a set, bytes) is not a literal.
    fn value(&mut self) -> Option<Value> {
        self.skip();
        match *self.text.get(self.at)? {
            b'[' => self.items(b']').map(Value::Array),
            b'(' => {
                self.at += 1;
                let mut items = Vec::new();
                let mut comma = false;
                while !self.eat(b')') {
                    items.push(self.value()?);
                    comma = self.eat(b',');
                    if !comma && !self.eat_peek(b')') {
                        return None;
                    }
                }
                if comma || items.len() != 1 {
                    Some(Value::Array(items))
                } else {
                    items.pop()
                }
            }
            b'{' => self.dict(),
            b'"' | b'\'' => self.string(),
            b'r' | b'R' | b'u' | b'U'
                if matches!(self.text.get(self.at + 1), Some(b'"' | b'\'')) =>
            {
                self.at += 1;
                self.string()
            }
            b'-' | b'+' | b'0'..=b'9' | b'.' => self.number(),
            _ => self.word(),
        }
    }

    fn eat_peek(&mut self, byte: u8) -> bool {
        self.skip();
        self.text.get(self.at) == Some(&byte)
    }

    fn items(&mut self, close: u8) -> Option<Vec<Value>> {
        self.at += 1;
        let mut items = Vec::new();
        while !self.eat(close) {
            items.push(self.value()?);
            if !self.eat(b',') && !self.eat_peek(close) {
                return None;
            }
        }
        Some(items)
    }

    fn dict(&mut self) -> Option<Value> {
        self.at += 1;
        let mut map = Map::new();
        while !self.eat(b'}') {
            let key = self.value()?;
            if !self.eat(b':') {
                return None;
            }
            let value = self.value()?;
            map.insert(
                key.as_str().map_or_else(|| key.to_string(), str::to_owned),
                value,
            );
            if !self.eat(b',') && !self.eat_peek(b'}') {
                return None;
            }
        }
        Some(Value::Object(map))
    }

    fn string(&mut self) -> Option<Value> {
        let mut out = String::new();
        loop {
            self.skip();
            let quote = *self
                .text
                .get(self.at)
                .filter(|c| matches!(c, b'"' | b'\''))?;
            let triple = self.text[self.at..].starts_with(&[quote; 3]);
            self.at += if triple { 3 } else { 1 };
            let mut bytes = Vec::new();
            loop {
                let c = *self.text.get(self.at)?;
                if c == quote && (!triple || self.text[self.at..].starts_with(&[quote; 3])) {
                    self.at += if triple { 3 } else { 1 };
                    break;
                }
                if c == b'\\' {
                    let escaped = *self.text.get(self.at + 1)?;
                    bytes.push(match escaped {
                        b'n' => b'\n',
                        b't' => b'\t',
                        b'\n' => {
                            self.at += 2;
                            continue;
                        }
                        other => other,
                    });
                    self.at += 2;
                } else if c == b'\n' && !triple {
                    return None;
                } else {
                    bytes.push(c);
                    self.at += 1;
                }
            }
            out.push_str(&String::from_utf8_lossy(&bytes));
            self.skip();
            if !matches!(self.text.get(self.at), Some(b'"' | b'\'')) {
                return Some(Value::String(out));
            }
        }
    }

    fn number(&mut self) -> Option<Value> {
        let start = self.at;
        while self
            .text
            .get(self.at)
            .is_some_and(|c| c.is_ascii_digit() || b"+-.eE_".contains(c))
        {
            self.at += 1;
        }
        let text = std::str::from_utf8(&self.text[start..self.at])
            .ok()?
            .replace('_', "");
        let number = text.parse::<i64>().map(Value::from).ok();
        number.or_else(|| {
            text.parse::<f64>()
                .ok()
                .and_then(serde_json::Number::from_f64)
                .map(Value::Number)
        })
    }

    fn word(&mut self) -> Option<Value> {
        let start = self.at;
        while self
            .text
            .get(self.at)
            .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_')
        {
            self.at += 1;
        }
        match &self.text[start..self.at] {
            b"True" => Some(Value::Bool(true)),
            b"False" => Some(Value::Bool(false)),
            b"None" => Some(Value::Null),
            _ => None,
        }
    }
}

/// The top-level statements of a Python file as text: each starts on a line that begins in
/// column 0, outside any bracket or string, and runs up to the next such line.
fn statements(source: &str) -> Vec<&str> {
    let (mut starts, mut depth) = (vec![0_usize], 0_i32);
    let (mut quote, mut triple, mut continued) = (None::<u8>, false, false);
    let bytes = source.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        let c = bytes[at];
        if let Some(q) = quote {
            if c == b'\\' {
                at += 1;
            } else if c == q && (!triple || bytes[at..].starts_with(&[q; 3])) {
                at += if triple { 2 } else { 0 };
                quote = None;
            }
        } else if c == b'#' {
            while bytes.get(at + 1).is_some_and(|&b| b != b'\n') {
                at += 1;
            }
        } else if c == b'"' || c == b'\'' {
            triple = bytes[at..].starts_with(&[c; 3]);
            quote = Some(c);
            at += if triple { 2 } else { 0 };
        } else if b"([{".contains(&c) {
            depth += 1;
        } else if b")]}".contains(&c) {
            depth -= 1;
        } else if c == b'\\' && bytes.get(at + 1) == Some(&b'\n') {
            continued = true;
            at += 1;
        } else if c == b'\n' {
            let next = bytes.get(at + 1).copied();
            let begins = next.is_some_and(|n| !n.is_ascii_whitespace() && n != b'#');
            if depth == 0 && !continued && begins {
                starts.push(at + 1);
            }
            continued = false;
        }
        at += 1;
    }
    starts.push(source.len());
    starts.windows(2).map(|w| &source[w[0]..w[1]]).collect()
}

/// The literal values of the interesting `conf.py` assignments. `conf.py` is NEVER executed: an
/// assignment whose value is not a plain literal is left out.
#[must_use]
pub fn parse_conf(source: &str) -> Map<String, Value> {
    let mut found = Map::new();
    for statement in statements(source) {
        let name_end = statement
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(0);
        let (name, rest) = statement.split_at(name_end);
        let Some(value) = rest
            .trim_start()
            .strip_prefix('=')
            .filter(|v| !v.starts_with('='))
        else {
            continue;
        };
        let mut reader = Literal {
            text: value.as_bytes(),
            at: 0,
        };
        let parsed = reader.value().filter(|_| {
            reader.skip();
            reader.at >= reader.text.len()
        });
        if let (true, Some(parsed)) = (CONF_KEYS.contains(&name), parsed) {
            found.insert(name.to_owned(), parsed);
        }
    }
    found
}

/// The absolute path of `rel` under `root`, or `None` when it escapes the folder or is a URL.
fn inside(root: &Path, rel: &Value) -> Option<PathBuf> {
    let rel = rel.as_str()?;
    let is_url = rel
        .split_once("://")
        .is_some_and(|(s, _)| !s.is_empty() && s.bytes().all(|b| b.is_ascii_lowercase()));
    if is_url {
        return None;
    }
    let resolved = root.join(rel).canonicalize().ok()?;
    resolved
        .starts_with(root.canonicalize().ok()?)
        .then_some(resolved)
}

/// Copy `from` (a file or folder) to `to`, leaving out `node_modules` and `.git`.
fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    if from.is_dir() {
        std::fs::create_dir_all(to)?;
        for entry in std::fs::read_dir(from)? {
            let entry = entry?;
            if !["node_modules", ".git"].contains(&entry.file_name().to_string_lossy().as_ref()) {
                copy_tree(&entry.path(), &to.join(entry.file_name()))?;
            }
        }
        Ok(())
    } else {
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::copy(from, to).map(|_| ())
    }
}

/// The source of a MINIMAL stand-in for the folder under `work/src`: its `conf.py`, only what it
/// references (static files, templates, logo, favicon; never outside the folder) and one index
/// exercising the styled elements with two stub pages (so the sidebar renders).
fn write_stand_in(folder: &Path, src: &Path, conf: &Map<String, Value>) -> std::io::Result<()> {
    std::fs::create_dir_all(src)?;
    std::fs::copy(folder.join("conf.py"), src.join("conf.py"))?;
    let listed = |key: &str| {
        conf.get(key)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    };
    let mut references = [listed("html_static_path"), listed("templates_path")].concat();
    references.extend(
        ["html_logo", "html_favicon"]
            .iter()
            .filter_map(|k| conf.get(*k).cloned()),
    );
    let real_root = folder.canonicalize()?;
    for reference in references {
        if let Some(source) = inside(folder, &reference).filter(|s| s.exists()) {
            let relative = source.strip_prefix(&real_root).unwrap_or(&source);
            copy_tree(&source, &src.join(relative))?;
        }
    }
    let suffixes: Vec<String> = match conf.get("source_suffix") {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect(),
        Some(Value::Object(map)) => map.keys().cloned().collect(),
        Some(Value::String(one)) if !one.is_empty() => vec![one.clone()],
        _ => vec![".rst".to_owned()],
    };
    let markdown = !suffixes.is_empty() && suffixes.iter().all(|s| s == ".md");
    let (extension, index) = if markdown {
        (".md", SYNTH_MD)
    } else {
        (".rst", SYNTH_RST)
    };
    let stub = |title: &str| {
        if markdown {
            format!("# {title}\n\nA stub page.\n")
        } else {
            format!("{title}\n{}\n\nA stub page.\n", "=".repeat(title.len()))
        }
    };
    for (name, text) in [
        ("index", index.to_owned()),
        ("page1", stub("Page one")),
        ("page2", stub("Page two")),
    ] {
        std::fs::write(src.join(format!("{name}{extension}")), text)?;
    }
    Ok(())
}

/// One Sphinx build of `src` into `out` by the user's interpreter, asked of the host
/// (`host/run_local`): the exit code and the end of stderr when it failed.
async fn run_sphinx(
    ask: &dyn Asker,
    python: &str,
    extra: &[String],
    (src, out, work): (&Path, &Path, &Path),
) -> Result<Option<String>, Error> {
    let mut args = ["-m", "sphinx", "-b", "html", "-q"]
        .map(str::to_owned)
        .to_vec();
    args.extend(extra.iter().cloned());
    args.extend([
        src.to_string_lossy().into_owned(),
        out.to_string_lossy().into_owned(),
    ]);
    let answer = ask
        .ask(
            "host/run_local",
            json!({"python": python, "args": args, "cwd": work, "timeout": SPHINX_SECONDS,
                   "env": {"PYTHONDONTWRITEBYTECODE": "1"}}),
        )
        .await
        .map_err(|error| Error::Internal(format!("sphinx build did not run: {error}")))?;
    if answer["code"].as_i64() == Some(0) {
        return Ok(None);
    }
    let stderr = answer["stderr"].as_str().unwrap_or_default().trim();
    let lines: Vec<&str> = stderr.lines().collect();
    Ok(Some(lines[lines.len().saturating_sub(8)..].join(" | ")))
}

/// A stand-in build of the folder: (its `index.html` as a `file:` URL, the extensions dropped by
/// the retry). A failed build is retried once with only the look-affecting extensions.
///
/// # Errors
/// The stand-in cannot be written, or the build fails twice or times out.
pub(super) async fn synthetic(
    folder: &Path,
    work: &Path,
    python: &str,
    conf: &Map<String, Value>,
    ask: &dyn Asker,
) -> Result<(String, Vec<String>), Error> {
    let (src, out) = (work.join("src"), work.join("html"));
    write_stand_in(folder, &src, conf).map_err(|error| {
        Error::Internal(format!("the stand-in build could not be written: {error}"))
    })?;
    let paths = (src.as_path(), out.as_path(), work);
    let mut failure = run_sphinx(ask, python, &[], paths).await?;
    let mut dropped = Vec::new();
    if let (Some(_), Some(Value::Array(extensions))) = (&failure, conf.get("extensions")) {
        let names: Vec<&str> = extensions.iter().filter_map(Value::as_str).collect();
        let keep: HashSet<&str> = names
            .iter()
            .copied()
            .filter(|e| LOOK_EXTENSIONS.contains(e))
            .collect();
        dropped = names
            .iter()
            .filter(|e| !keep.contains(*e))
            .map(|e| (*e).to_owned())
            .collect();
        let kept: Vec<&str> = names.iter().copied().filter(|e| keep.contains(e)).collect();
        // a failed first build may leave a partial output behind
        let _ = std::fs::remove_dir_all(&out);
        failure = run_sphinx(
            ask,
            python,
            &["-D".into(), format!("extensions={}", kept.join(","))],
            paths,
        )
        .await?;
    }
    match failure {
        Some(lines) => Err(Error::Internal(format!("sphinx build failed: {lines}"))),
        None => Ok((file_url(&out.join("index.html")), dropped)),
    }
}

/// The page to sample, as (`file:` URL, dropped extensions): the folder's prebuilt
/// `_build/html/index.html` if there is one, else a stand-in build.
///
/// # Errors
/// The stand-in build failed.
pub(super) async fn page(
    folder: &Path,
    work: &Path,
    python: &str,
    conf: &Map<String, Value>,
    ask: &dyn Asker,
) -> Result<(String, Vec<String>), Error> {
    let built = folder.join("_build/html/index.html");
    if built.is_file() {
        return Ok((file_url(&built), Vec::new()));
    }
    synthetic(folder, work, python, conf, ask).await
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a failed unwrap is the test's failure")]

    use super::*;

    #[test]
    fn conf_py_is_parsed_never_executed() {
        let source = "open('/tmp/SIDE_EFFECT', 'w').write('x')\nproject = \"P\"\nhtml_theme = 'furo'\n\
                      html_static_path = [\"_static\"]\nhtml_logo = compute()\nextensions = [\"a\"]\n";
        let found = parse_conf(source);
        assert_eq!(
            Value::Object(found),
            json!({"project": "P", "html_theme": "furo", "html_static_path": ["_static"], "extensions": ["a"]})
        );
        assert!(!Path::new("/tmp/SIDE_EFFECT").exists());
    }

    #[test]
    fn literals_of_every_kind_are_read_across_lines_and_comments() {
        let source = "# c\nextensions = [\n    'sphinx_design',  # look\n    \"a\" \"b\",\n]\n\
                      def f():\n    project = 'inner'\nsource_suffix = {'.rst': 'restructuredtext', '.md': 'markdown'}\n\
                      html_static_path = ('_static',)\nproject = \"\"\"Tiny\nDocs\"\"\"\nhtml_favicon = None\n\
                      pygments_style: str = 'friendly'\nhtml_theme = f'{x}'\n";
        let found = parse_conf(source);
        assert_eq!(found["extensions"], json!(["sphinx_design", "ab"]));
        assert_eq!(
            found["source_suffix"],
            json!({".rst": "restructuredtext", ".md": "markdown"})
        );
        assert_eq!(found["html_static_path"], json!(["_static"]));
        assert_eq!(found["project"], "Tiny\nDocs");
        assert_eq!(found["html_favicon"], Value::Null);
        assert!(!found.contains_key("pygments_style") && !found.contains_key("html_theme"));
    }

    #[test]
    fn the_stand_in_holds_only_what_conf_py_names_and_three_pages() {
        let root = std::env::temp_dir().join(format!("skyde-sphinx-{}", std::process::id()));
        let (proj, work) = (root.join("proj"), root.join("work"));
        std::fs::create_dir_all(proj.join("_static")).unwrap();
        std::fs::create_dir_all(proj.join("big")).unwrap();
        std::fs::write(proj.join("_static/logo.svg"), "<svg/>").unwrap();
        std::fs::write(proj.join("_static/custom.css"), "p{}").unwrap();
        std::fs::write(proj.join("big/huge.rst"), "Huge\n====\n").unwrap();
        std::fs::write(
            proj.join("conf.py"),
            "html_logo = '_static/logo.svg'\nhtml_static_path = ['_static', '../out']\n",
        )
        .unwrap();
        let conf = parse_conf(&std::fs::read_to_string(proj.join("conf.py")).unwrap());
        write_stand_in(&proj, &work.join("src"), &conf).unwrap();
        let mut names: Vec<String> = std::fs::read_dir(work.join("src"))
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        let has_logo = work.join("src/_static/logo.svg").is_file();
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(
            names,
            ["_static", "conf.py", "index.rst", "page1.rst", "page2.rst"]
        );
        assert!(has_logo);
    }

    #[test]
    fn a_markdown_only_source_suffix_gets_markdown_pages() {
        let root = std::env::temp_dir().join(format!("skyde-sphinx-md-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("conf.py"), "").unwrap();
        let conf = parse_conf("source_suffix = ['.md']\n");
        write_stand_in(&root, &root.join("src"), &conf).unwrap();
        let index = std::fs::read_to_string(root.join("src/index.md")).unwrap();
        std::fs::remove_dir_all(&root).unwrap();
        assert!(index.starts_with("# Sample page"));
    }
}
