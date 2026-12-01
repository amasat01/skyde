//! `skyde-host run-check <deck>`: run every cell of a document headlessly through the same session
//! the page uses, print a pass/fail/time table and fail on any failure.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use serde_json::{Value, json};
use skyde_core::Host;
use skyde_core::error::{Error, Result};
use skyde_core::pages::Frame;
use skyde_core::protocol::{Target, TargetKind};

use crate::session::Session;

/// The help text of the sub-command.
pub const HELP: &str = "usage: skyde-host run-check [-h] [--target TARGET] [--python PYTHON] [--save] deck\n\n\
Run every cell of a document headlessly: connect to the target, run the cells in order, print\n\
a pass/fail/time table and exit 1 on any failure. Outputs are written only with --save.\n\n\
positional arguments:\n  deck               the document to run\n\n\
options:\n  -h, --help         show this help\n  --target TARGET    local or an ssh alias (default: local)\n  \
--python PYTHON    the host's python with ipykernel (default: the app's own Python for local,\n                     python3 over ssh)\n  \
--save             write the outputs into the deck's outputs sidecar\n";

/// The command line of the sub-command.
#[derive(Debug, PartialEq)]
pub struct Args {
    /// The document.
    pub deck: PathBuf,
    /// `local` or an ssh alias.
    pub target: String,
    /// The host's Python with ipykernel.
    pub python: Option<String>,
    /// Write the outputs into the sidecar.
    pub save: bool,
}

/// What a command line asks for.
#[derive(Debug, PartialEq)]
pub enum Parsed {
    /// Run the document.
    Run(Args),
    /// Print the help text.
    Help,
}

/// Parse the arguments after `run-check`.
///
/// # Errors
/// The usage line plus the problem: an unknown option, a missing value or no deck.
pub fn parse(mut args: impl Iterator<Item = String>) -> std::result::Result<Parsed, String> {
    let (mut deck, mut target, mut python, mut save) = (None, "local".to_owned(), None, false);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => return Ok(Parsed::Help),
            "--save" => save = true,
            "--target" | "--python" => {
                let value = args.next().ok_or_else(|| format!("{arg} needs a value"))?;
                if arg == "--target" {
                    target = value;
                } else {
                    python = Some(value);
                }
            }
            other if other.starts_with('-') => return Err(format!("unknown option {other}")),
            _ if deck.is_some() => return Err(format!("unexpected argument {arg}")),
            _ => deck = Some(PathBuf::from(arg)),
        }
    }
    let deck = deck.ok_or("the deck is required")?;
    Ok(Parsed::Run(Args {
        deck,
        target,
        python,
        save,
    }))
}

/// A cell of the document, as its plugin lists it.
#[derive(Debug, Clone)]
pub struct CellPlan {
    /// The cell's id.
    pub id: String,
    /// Its code.
    pub code: String,
    /// Seconds before the run is cut off.
    pub timeout: Option<f64>,
    /// A language other than python.
    pub lang: Option<String>,
}

/// One cell's result: its id, status, milliseconds and first error line.
pub type Row = (String, String, f64, String);

/// The target of a run: this Mac in the deck's folder, or an ssh alias; a session of its own.
#[must_use]
pub fn target_of(args: &Args, app_python: &str) -> Target {
    let local = args.target == "local";
    let deck_folder = std::fs::canonicalize(&args.deck).ok().and_then(|path| {
        path.parent()
            .map(|folder| folder.to_string_lossy().into_owned())
    });
    Target {
        kind: if local {
            TargetKind::Local
        } else {
            TargetKind::Ssh
        },
        host: (!local).then(|| args.target.clone()),
        python: Some(args.python.clone().unwrap_or_else(|| {
            if local {
                app_python.to_owned()
            } else {
                "python3".to_owned()
            }
        })),
        session: Some(format!("skydecheck{}", std::process::id())),
        cwd: if local { deck_folder } else { None },
        env_file: None,
        outputs: None,
    }
}

/// Connect to `target` and run `cells` in order through a session: the rows and every event.
///
/// # Errors
/// The target cannot be reached, so no cell ran.
pub async fn execute_cells(
    host: &Arc<Host>,
    target: Target,
    cells: &[CellPlan],
) -> Result<(Vec<Row>, Vec<Value>)> {
    let session = Session::new(host.config.state_dir.join("media"));
    let page = host.pages.open(true);
    session
        .connect(host, target, None)
        .await
        .map_err(|e| Error::refused(e.to_string()))?;
    let mut events = Vec::new();
    let mut rows = Vec::new();
    for cell in cells {
        let started = Instant::now();
        let sent = session
            .execute(
                host,
                &cell.id,
                &cell.code,
                cell.timeout,
                cell.lang.as_deref(),
            )
            .await;
        if let Err(error) = sent {
            rows.push((
                cell.id.clone(),
                "error".to_owned(),
                ms(started),
                error.to_string(),
            ));
            continue;
        }
        let done = loop {
            let Some(frames) = page.next_batch().await else {
                break None;
            };
            let found = frames.into_iter().filter_map(|f| {
                if let Frame::Event(e) = f {
                    Some(e)
                } else {
                    None
                }
            });
            let mut done = None;
            for event in found {
                if event["ev"] == "done" && event["cell"] == cell.id.as_str() {
                    done = Some(event.clone());
                }
                events.push(event);
            }
            if done.is_some() {
                break done;
            }
        };
        let Some(done) = done else {
            return Err(Error::refused("the host's page queue closed"));
        };
        rows.push((
            cell.id.clone(),
            done["status"].as_str().unwrap_or("error").to_owned(),
            done["ms"].as_f64().unwrap_or(0.0),
            first_error(&events, &cell.id),
        ));
    }
    session.shutdown_kernel(host).await?;
    session.disconnect(host).await;
    Ok((rows, events))
}

fn ms(started: Instant) -> f64 {
    started.elapsed().as_secs_f64() * 1e3
}

/// The first line of the cell's error output, `Name: value`; empty without one.
fn first_error(events: &[Value], cell: &str) -> String {
    events
        .iter()
        .find(|e| e["ev"] == "output" && e["cell"] == cell && e["type"] == "error")
        .map(|e| {
            format!(
                "{}: {}",
                e["content"]["ename"].as_str().unwrap_or("None"),
                e["content"]["evalue"].as_str().unwrap_or("None")
            )
        })
        .and_then(|text| text.lines().next().map(str::to_owned))
        .unwrap_or_default()
}

/// Print one line per cell and the summary; the failed rows.
pub fn print_table(rows: &[Row], say: &mut impl FnMut(&str)) -> usize {
    let width = rows.iter().map(|r| r.0.len()).chain([4]).max().unwrap_or(4);
    say(&format!(
        "{:<width$}  {:<8} {:>8}  first error",
        "cell", "status", "ms"
    ));
    for (id, status, millis, error) in rows {
        say(&format!("{id:<width$}  {status:<8} {millis:8.0}  {error}"));
    }
    let bad = rows.iter().filter(|r| r.1 != "ok").count();
    let failed = if bad > 0 {
        format!(", {bad} failed")
    } else {
        String::new()
    };
    say(&format!(
        "{}/{} cells ok{failed}",
        rows.len() - bad,
        rows.len()
    ));
    bad
}

/// The outputs of the run as the sidecar file's JSON: the outputs of each cell.
#[must_use]
pub fn sidecar(events: &[Value]) -> Value {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(0));
    let mut cells = serde_json::Map::new();
    for event in events.iter().filter(|e| e["ev"] == "output") {
        let list = cells
            .entry(event["cell"].as_str().unwrap_or_default())
            .or_insert_with(|| json!([]));
        let mut kept = json!({"ts": stamp});
        for key in ["ev", "cell", "type", "content"] {
            kept[key] = event[key].clone();
        }
        list.as_array_mut()
            .into_iter()
            .for_each(|all| all.push(kept.clone()));
    }
    Value::Object(cells)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(line: &str) -> impl Iterator<Item = String> {
        line.split_whitespace()
            .map(String::from)
            .collect::<Vec<_>>()
            .into_iter()
    }

    #[test]
    fn the_command_line_names_the_deck_target_python_and_save() {
        let Ok(Parsed::Run(run)) = parse(args("d.md --target box --python py3 --save")) else {
            panic!("not a run");
        };
        assert_eq!(
            (run.target.as_str(), run.python.as_deref(), run.save),
            ("box", Some("py3"), true)
        );
        assert_eq!(parse(args("--help")), Ok(Parsed::Help));
        assert!(
            parse(args("")).is_err()
                && parse(args("d.md --wat")).is_err()
                && parse(args("d.md --target")).is_err()
        );
    }

    #[test]
    fn the_table_has_a_line_per_cell_and_a_summary_that_counts_failures() {
        let rows = vec![
            ("a".to_owned(), "ok".to_owned(), 12.0, String::new()),
            (
                "b".to_owned(),
                "error".to_owned(),
                3.0,
                "ValueError: boom".to_owned(),
            ),
        ];
        let mut lines = Vec::new();
        let bad = print_table(&rows, &mut |line| lines.push(line.to_owned()));
        assert_eq!(bad, 1);
        assert!(lines[2].ends_with("ValueError: boom"));
        assert_eq!(lines[3], "1/2 cells ok, 1 failed");
    }

    #[test]
    fn the_sidecar_groups_outputs_by_cell() {
        let events = vec![
            json!({"ev": "output", "cell": "a", "type": "stream", "content": {"text": "x"}}),
            json!({"ev": "done", "cell": "a"}),
        ];
        let side = sidecar(&events);
        assert_eq!(side["a"][0]["content"]["text"], "x");
        assert!(side["a"][0]["ts"].is_u64());
    }
}
