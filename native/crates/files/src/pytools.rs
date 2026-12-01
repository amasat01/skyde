//! Lint and format of Python text with the tools on the file's host.
//!
//! The workspace root runs on this Mac, the target root on the host the target names (one shell
//! command through its transport). Lint is `ruff` when the host has it, else Python's own syntax
//! check; format is `ruff` only. The text comes from the page, so a file is checked the way it
//! will be saved; its path only names it (ruff finds its configuration from it).

use serde_json::Value;
use skyde_core::error::{Error, Result};
use skyde_core::protocol::events::{Diagnostic, LintTool};
use skyde_core::transport::{RUN_TIMEOUT, RunOutput, Transport};

use skyde_core::shell::{host_path, quote};

/// The exit status of the host command when its folder is missing.
const NO_FOLDER: i32 = 3;
/// The shell's status for a command it does not find.
const NO_RUFF: i32 = 127;

/// Reads the Python text on stdin and prints its syntax error, if any, as the same JSON list
/// ruff gives. `argv[1]` is the file's name.
const SYNTAX_SCRIPT: &str = r#"
import json, sys
try:
    compile(sys.stdin.read(), sys.argv[1], "exec")
except SyntaxError as e:
    found = {"line": e.lineno or 1, "col": e.offset or 1, "message": e.msg, "code": None}
    print(json.dumps([found]))
else:
    print("[]")
"#;

/// The diagnostics of `ruff check --output-format json` output.
///
/// # Errors
/// The text is not ruff's JSON.
pub fn ruff_findings(raw: &str) -> Result<Vec<Diagnostic>> {
    let list: Vec<Value> = serde_json::from_str(raw)?;
    let number = |value: &Value| u32::try_from(value.as_u64().unwrap_or(1)).unwrap_or(1);
    Ok(list
        .iter()
        .map(|d| Diagnostic {
            line: number(&d["location"]["row"]),
            col: number(&d["location"]["column"]),
            message: d["message"].as_str().unwrap_or_default().to_owned(),
            code: d["code"].as_str().map(ToOwned::to_owned),
        })
        .collect())
}

/// What a lint found and the tool that found it.
pub struct Linted {
    /// The tool that ran.
    pub tool: LintTool,
    /// The findings.
    pub diagnostics: Vec<Diagnostic>,
}

/// Run `command(quoted file name)` in `folder` with `text` on its standard input. Refused: a
/// file that is not Python; a missing folder is named.
async fn run_beside(
    t: &dyn Transport,
    folder: &str,
    path: &str,
    text: &str,
    command: impl Fn(&str) -> String,
) -> Result<RunOutput> {
    if !path.to_lowercase().ends_with(".py") && !path.to_lowercase().ends_with(".pyi") {
        return Err(Error::refused(format!(
            "{path}: not a Python file; only .py and .pyi are checked"
        )));
    }
    let shell = format!(
        "cd {} || exit {NO_FOLDER}; {}",
        host_path(folder),
        command(&quote(path))
    );
    let out = t.run(&shell, Some(text), RUN_TIMEOUT).await?;
    if out.status == NO_FOLDER && out.stdout.is_empty() {
        return Err(Error::refused(format!(
            "folder not found on the host: {folder}"
        )));
    }
    Ok(out)
}

/// The findings of `text` as the file `path` in `folder` of the transport's host.
///
/// # Errors
/// The file is not Python, the folder is missing, or the tool failed.
pub async fn lint(t: &dyn Transport, folder: &str, path: &str, text: &str) -> Result<Linted> {
    let ruff = run_beside(t, folder, path, text, |name| {
        format!("ruff check --output-format json --stdin-filename {name} -")
    })
    .await?;
    if ruff.status == NO_RUFF {
        let python = r#""$(command -v python3 || command -v python)""#;
        let syntax = run_beside(t, folder, path, text, |name| {
            format!("{python} -c {} {name}", quote(SYNTAX_SCRIPT))
        })
        .await?;
        if syntax.status != 0 {
            return Err(Error::refused(format!(
                "Python's syntax check failed on the host: {}",
                syntax.stderr.trim()
            )));
        }
        return Ok(Linted {
            tool: LintTool::Syntax,
            diagnostics: ruff_findings(&syntax.stdout)?,
        });
    }
    if ruff.status > 1 {
        // ruff exits 1 when it has findings
        return Err(Error::refused(format!(
            "ruff failed on {path}: {}",
            ruff.stderr.trim()
        )));
    }
    Ok(Linted {
        tool: LintTool::Ruff,
        diagnostics: ruff_findings(&ruff.stdout)?,
    })
}

/// `text` formatted by `ruff format` as the file `path` in `folder`.
///
/// # Errors
/// The host has no ruff, the text does not parse, or the file is not Python.
pub async fn format(t: &dyn Transport, folder: &str, path: &str, text: &str) -> Result<String> {
    let out = run_beside(t, folder, path, text, |name| {
        format!("ruff format --stdin-filename {name} -")
    })
    .await?;
    match out.status {
        0 => Ok(out.stdout),
        NO_RUFF => Err(Error::refused(format!(
            "ruff is not installed on the host: install it to format {path}"
        ))),
        _ => Err(Error::refused(format!(
            "ruff could not format {path}: {}",
            out.stderr.trim()
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ruff_json_becomes_positioned_findings() {
        let raw = r#"[{"location":{"row":1,"column":8},"message":"unused","code":"F401"},
                      {"location":{"row":2,"column":1},"message":"syntax","code":null}]"#;
        let found = ruff_findings(raw).unwrap();
        assert_eq!(
            (found[0].line, found[0].col, found[0].code.as_deref()),
            (1, 8, Some("F401"))
        );
        assert_eq!(found[1].code, None);
        assert!(ruff_findings("not json").is_err());
    }
}
