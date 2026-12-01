//! The setup code a kernel runs at every connect: the one home of the workspace environment.
//!
//! It names the workspace and the target, puts them first on the import path (the workspace
//! before the target) and changes the working folder. The folders it set before (read back from
//! `os.environ`) leave the path first, so switching workspace or target leaves no stale entry.
//! It is a function that is deleted, so the user's namespace stays clean.

const TEMPLATE: &str = "def _skyde_setup(workspace, target, cwd):
    import os, sys
    folders = [f for f in (workspace, target) if f]
    for old in (os.environ.pop(\"SKYDE_WORKSPACE\", None), os.environ.get(\"SKYDE_TARGET\")):
        while old in sys.path:
            sys.path.remove(old)
    os.environ[\"SKYDE_TARGET\"] = target
    if workspace:
        os.environ[\"SKYDE_WORKSPACE\"] = workspace
    for folder in reversed(folders):
        while folder in sys.path:
            sys.path.remove(folder)
        sys.path.insert(0, folder)
    os.chdir(cwd)
_skyde_setup(@WORKSPACE@, @TARGET@, @CWD@); del _skyde_setup";

use std::fmt::Write;

/// `text` as a Python string literal.
#[must_use]
pub fn py_repr(text: &str) -> String {
    let quote = if text.contains('\'') && !text.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::from(quote);
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if c.is_control() => {
                let _ = write!(out, "\\x{:02x}", u32::from(c)); // writing to a String cannot fail
            }
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

/// The code for a workspace open: `workspace` is its folder as the kernel's host sees it (`None`
/// when it has no path there), `target` the target folder, `own` whether the kernel works in the
/// workspace rather than the target.
#[must_use]
pub fn workspace_code(workspace: Option<&str>, target: &str, own: bool) -> String {
    let cwd = if own {
        workspace.unwrap_or(target)
    } else {
        target
    };
    TEMPLATE
        .replace(
            "@WORKSPACE@",
            &workspace.map_or_else(|| "None".to_owned(), py_repr),
        )
        .replace("@TARGET@", &py_repr(target))
        .replace("@CWD@", &py_repr(cwd))
}

/// The code for no workspace: a plain deck only changes to its working folder.
#[must_use]
pub fn plain_code(cwd: &str) -> String {
    format!("import os; os.chdir({})", py_repr(cwd))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn python_literals_quote_like_python() {
        assert_eq!(py_repr("a b"), "'a b'");
        assert_eq!(py_repr("it's"), "\"it's\"");
        assert_eq!(py_repr("both ' \""), "'both \\' \"'");
        assert_eq!(py_repr("a\\b\n"), "'a\\\\b\\n'");
    }

    #[test]
    fn a_workspace_kernel_works_in_the_target_unless_it_chose_the_workspace() {
        let code = workspace_code(Some("/w"), "/t", false);
        assert!(code.ends_with("_skyde_setup('/w', '/t', '/t'); del _skyde_setup"));
        assert!(workspace_code(Some("/w"), "/t", true).contains("'/w', '/t', '/w'"));
        assert!(workspace_code(None, "/t", true).contains("None, '/t', '/t'"));
        assert_eq!(plain_code("/d"), "import os; os.chdir('/d')");
    }
}
