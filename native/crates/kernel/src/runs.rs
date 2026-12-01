//! The cells a kernel is running: which message belongs to which cell, when a run is finished,
//! and when an interrupt may be sent.
//!
//! Pure state: every method takes what arrived and returns the [`Effect`]s for the session to
//! apply, so the rules are tested without a kernel.

use std::collections::{HashMap, HashSet, VecDeque};
use std::time::Instant;

use serde_json::{Value, json};
use tokio::task::JoinHandle;

/// The message types of a cell's output.
const OUTPUTS: [&str; 6] = [
    "stream",
    "display_data",
    "execute_result",
    "error",
    "clear_output",
    "update_display_data",
];
/// Finished message-to-cell entries kept so late output (a thread) still finds its cell.
const KNOWN_CELLS: usize = 256;

/// What the session must do after a message was handled.
#[derive(Debug, PartialEq)]
pub enum Effect {
    /// Tell the pages.
    Event(Value),
    /// No cell is running any more: the kernel is idle.
    Idle,
    /// Send an interrupt to the kernel of this language (`None`: python).
    Interrupt(Option<String>),
}

/// How far the kernel is with one run.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Stage {
    /// Not begun: requests sent before it (the host's silent setup) may still be running.
    Queued,
    /// The kernel's `busy` status arrived: earlier requests are finished.
    Begun,
    /// The kernel's `idle` status arrived: the last output is out.
    Idle,
}

/// One execution that has not finished.
struct Run {
    cell: String,
    lang: Option<String>,
    began: Instant,
    reply: Option<Value>,
    stage: Stage,
    /// An interrupt was asked before the run began; it is sent when the run does.
    interrupt_when_started: bool,
    timed_out: bool,
    timer: Option<JoinHandle<()>>,
}

/// The runs, silent requests and message-to-cell routes of one session.
#[derive(Default)]
pub struct Runs {
    cell_of: HashMap<String, String>,
    known: VecDeque<String>,
    running: Vec<(String, Run)>,
    setups: HashSet<String>,
    inspects: HashSet<String>,
}

impl Runs {
    /// The cell a request was made for, if it is still known.
    #[must_use]
    pub fn cell_of(&self, msg_id: &str) -> Option<&str> {
        self.cell_of.get(msg_id).map(String::as_str)
    }

    /// The ids of the cells running now, oldest first (sent in `hello`).
    #[must_use]
    pub fn pending(&self) -> Vec<&str> {
        self.running
            .iter()
            .map(|(_, run)| run.cell.as_str())
            .collect()
    }

    /// A cell was sent as request `msg_id` to the kernel of `lang`; `timer` fires its timeout.
    pub fn start_cell(
        &mut self,
        msg_id: &str,
        cell: &str,
        lang: Option<&str>,
        timer: Option<JoinHandle<()>>,
    ) {
        self.cell_of.insert(msg_id.to_owned(), cell.to_owned());
        self.known.push_back(msg_id.to_owned());
        while self.known.len() > KNOWN_CELLS + self.running.len() {
            // only finished entries go: a running cell's output must still find its cell
            let finished = self
                .known
                .iter()
                .position(|id| !self.running.iter().any(|(r, _)| r == id));
            let Some(old) = finished.and_then(|at| self.known.remove(at)) else {
                break;
            };
            self.cell_of.remove(&old);
        }
        self.running.push((
            msg_id.to_owned(),
            Run {
                cell: cell.to_owned(),
                lang: lang.map(str::to_owned),
                began: Instant::now(),
                reply: None,
                stage: Stage::Queued,
                interrupt_when_started: false,
                timed_out: false,
                timer,
            },
        ));
    }

    /// A silent setup run was sent as `msg_id`: its reply matters only when it failed.
    pub fn add_setup(&mut self, msg_id: &str) {
        self.setups.insert(msg_id.to_owned());
    }

    /// A silent inspection was sent as `msg_id`: its reply becomes a `kernel_inspect` event.
    pub fn add_inspect(&mut self, msg_id: &str) {
        self.inspects.insert(msg_id.to_owned());
    }

    /// The cell of request `msg_id` ran out of time: remember why, then interrupt it.
    pub fn timed_out(&mut self, msg_id: &str) -> Vec<Effect> {
        let lang = self.run_mut(msg_id).map(|run| {
            run.timed_out = true;
            run.lang.clone()
        });
        lang.map_or_else(Vec::new, |lang| self.interrupt(lang.as_deref()))
    }

    /// Interrupt the kernel of `lang`. The kernel runs its requests in order, and the host's
    /// silent setup may still be ahead of the cell: an interrupt sent then would stop the setup
    /// and leave the cell to run. So when no run of that kernel has begun, the interrupt waits
    /// for the first run that does.
    pub fn interrupt(&mut self, lang: Option<&str>) -> Vec<Effect> {
        let in_kernel = |run: &Run| run.lang.as_deref() == lang;
        let queued = self.running.iter().any(|(_, run)| in_kernel(run));
        let begun = self
            .running
            .iter()
            .any(|(_, run)| in_kernel(run) && run.stage >= Stage::Begun);
        if begun || !queued {
            return vec![Effect::Interrupt(lang.map(str::to_owned))];
        }
        for (_, run) in &mut self.running {
            if in_kernel(run) {
                run.interrupt_when_started = true;
            }
        }
        Vec::new()
    }

    /// A message of the kernel's iopub channel with its `parent` request and `content`.
    pub fn on_iopub(
        &mut self,
        msg_type: &str,
        parent: Option<&str>,
        content: &Value,
    ) -> Vec<Effect> {
        let (Some(msg_id), cell) = (parent, parent.and_then(|id| self.cell_of(id))) else {
            return Vec::new();
        };
        let Some(cell) = cell.map(str::to_owned) else {
            return Vec::new();
        };
        if OUTPUTS.contains(&msg_type) {
            return vec![Effect::Event(
                json!({"ev": "output", "cell": cell, "type": msg_type, "content": content}),
            )];
        }
        let state = content["execution_state"].as_str();
        let Some(run) = self.run_mut(msg_id) else {
            return Vec::new();
        };
        match (msg_type, state) {
            ("status", Some("busy")) => {
                run.stage = run.stage.max(Stage::Begun);
                if std::mem::take(&mut run.interrupt_when_started) {
                    return vec![Effect::Interrupt(run.lang.clone())];
                }
                Vec::new()
            }
            ("status", Some("idle")) => {
                run.stage = Stage::Idle;
                self.maybe_done(msg_id)
            }
            _ => Vec::new(),
        }
    }

    /// A reply of the kernel's shell channel: a silent request's, or a cell's.
    pub fn on_shell(
        &mut self,
        msg_type: &str,
        parent: Option<&str>,
        content: &Value,
    ) -> Vec<Effect> {
        let Some(msg_id) = parent.filter(|_| msg_type == "execute_reply") else {
            return Vec::new();
        };
        if self.setups.remove(msg_id) {
            if content["status"] == "ok" {
                return Vec::new();
            }
            let name = content["ename"].as_str().unwrap_or("None");
            let value = content["evalue"].as_str().unwrap_or("None");
            return vec![Effect::Event(
                json!({"ev": "error", "op": "setup", "msg": format!("{name}: {value}")}),
            )];
        }
        if self.inspects.remove(msg_id) {
            return vec![Effect::Event(crate::inspect::inspect_event(content))];
        }
        if let Some(run) = self.run_mut(msg_id) {
            run.reply = Some(content.clone());
            return self.maybe_done(msg_id);
        }
        Vec::new()
    }

    /// Finish every running cell with `status` (`aborted` or `lost`).
    pub fn end_all(&mut self, status: &str) -> Vec<Effect> {
        let ids: Vec<String> = self.running.iter().map(|(id, _)| id.clone()).collect();
        ids.iter()
            .map(|id| Effect::Event(self.finish(id, status, None)))
            .collect()
    }

    /// Emit `done` once the reply and the iopub `idle` have both arrived: the reply and the
    /// outputs travel on separate sockets, and `idle` follows the last output, so waiting for it
    /// puts every `output` before `done`. An aborted run never gets an `idle`.
    fn maybe_done(&mut self, msg_id: &str) -> Vec<Effect> {
        let Some(run) = self.run_mut(msg_id) else {
            return Vec::new();
        };
        let Some(reply) = run.reply.clone() else {
            return Vec::new();
        };
        let status = reply["status"].as_str().unwrap_or("error").to_owned();
        if run.stage < Stage::Idle && status != "aborted" {
            return Vec::new();
        }
        let done = self.finish(msg_id, &status, reply["execution_count"].as_u64());
        let mut effects = vec![Effect::Event(done)];
        if self.running.is_empty() {
            effects.push(Effect::Idle);
        }
        effects
    }

    /// Remove run `msg_id` and build its `done`; a run cut by its timeout ends as `timeout`.
    fn finish(&mut self, msg_id: &str, status: &str, count: Option<u64>) -> Value {
        let position = self.running.iter().position(|(id, _)| id == msg_id);
        let Some((_, run)) = position.map(|at| self.running.remove(at)) else {
            return Value::Null;
        };
        if let Some(timer) = run.timer {
            timer.abort();
        }
        let status = if run.timed_out && status == "error" {
            "timeout"
        } else {
            status
        };
        json!({"ev": "done", "cell": run.cell, "status": status, "count": count,
               "ms": run.began.elapsed().as_secs_f64() * 1e3})
    }

    fn run_mut(&mut self, msg_id: &str) -> Option<&mut Run> {
        self.running
            .iter_mut()
            .find(|(id, _)| id == msg_id)
            .map(|(_, run)| run)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn events(effects: Vec<Effect>) -> Vec<Value> {
        effects
            .into_iter()
            .filter_map(|e| {
                if let Effect::Event(v) = e {
                    Some(v)
                } else {
                    None
                }
            })
            .collect()
    }

    fn status(state: &str) -> Value {
        json!({"execution_state": state})
    }

    #[test]
    fn a_run_is_done_only_after_its_reply_and_its_idle_and_outputs_come_first() {
        let mut runs = Runs::default();
        runs.start_cell("m1", "c1", None, None);
        let out = runs.on_iopub("stream", Some("m1"), &json!({"text": "hi"}));
        assert_eq!(events(out)[0]["cell"], "c1");
        assert_eq!(
            runs.on_shell("execute_reply", Some("m1"), &json!({"status": "ok"})),
            vec![]
        );
        let end = runs.on_iopub("status", Some("m1"), &status("idle"));
        assert_eq!(end.len(), 2);
        assert_eq!(end[1], Effect::Idle);
        let done = &events(end)[0];
        assert_eq!(
            (done["ev"].as_str(), done["status"].as_str()),
            (Some("done"), Some("ok"))
        );
        assert_eq!(runs.pending(), Vec::<&str>::new());
    }

    #[test]
    fn an_aborted_run_ends_on_its_reply_alone() {
        let mut runs = Runs::default();
        runs.start_cell("m1", "c1", None, None);
        let end = runs.on_shell("execute_reply", Some("m1"), &json!({"status": "aborted"}));
        assert_eq!(events(end)[0]["status"], "aborted");
    }

    #[test]
    fn a_run_cut_by_its_timeout_ends_as_timeout_not_as_an_error() {
        let mut runs = Runs::default();
        runs.start_cell("m1", "c1", None, None);
        assert_eq!(runs.timed_out("m1"), vec![]);
        runs.on_iopub("status", Some("m1"), &status("busy"));
        assert_eq!(runs.interrupt(None), vec![Effect::Interrupt(None)]);
        runs.on_shell("execute_reply", Some("m1"), &json!({"status": "error"}));
        let end = runs.on_iopub("status", Some("m1"), &status("idle"));
        assert_eq!(events(end)[0]["status"], "timeout");
    }

    /// F6: an interrupt while the cell waits behind the silent setup reaches the cell.
    #[test]
    fn an_interrupt_before_the_cell_began_waits_for_it_instead_of_stopping_the_setup() {
        let mut runs = Runs::default();
        runs.add_setup("s1");
        runs.start_cell("m1", "c1", None, None);
        assert_eq!(runs.interrupt(None), vec![]);
        // the setup's own busy and idle do not release it: they belong to no cell
        assert_eq!(runs.on_iopub("status", Some("s1"), &status("busy")), vec![]);
        assert_eq!(
            runs.on_iopub("status", Some("m1"), &status("busy")),
            vec![Effect::Interrupt(None)]
        );
        assert_eq!(runs.on_iopub("status", Some("m1"), &status("busy")), vec![]);
    }

    #[test]
    fn an_interrupt_goes_out_at_once_when_a_cell_runs_or_none_is_queued() {
        let mut runs = Runs::default();
        assert_eq!(runs.interrupt(None), vec![Effect::Interrupt(None)]);
        runs.start_cell("m1", "c1", None, None);
        runs.on_iopub("status", Some("m1"), &status("busy"));
        assert_eq!(runs.interrupt(None), vec![Effect::Interrupt(None)]);
        runs.start_cell("m2", "c2", Some("r"), None);
        assert_eq!(runs.interrupt(Some("r")), vec![]);
    }

    #[test]
    fn a_failed_setup_is_an_error_event_and_a_good_one_is_silent() {
        let mut runs = Runs::default();
        runs.add_setup("s1");
        runs.add_setup("s2");
        assert_eq!(
            runs.on_shell("execute_reply", Some("s1"), &json!({"status": "ok"})),
            vec![]
        );
        let bad = json!({"status": "error", "ename": "NameError", "evalue": "x"});
        let event = &events(runs.on_shell("execute_reply", Some("s2"), &bad))[0];
        assert_eq!(event["msg"], "NameError: x");
        assert_eq!(event["op"], "setup");
    }

    #[test]
    fn ending_all_cells_finishes_each_with_the_status() {
        let mut runs = Runs::default();
        runs.start_cell("m1", "c1", None, None);
        runs.start_cell("m2", "c2", None, None);
        let ends = events(runs.end_all("lost"));
        assert_eq!(
            ends.iter()
                .map(|e| e["cell"].as_str().unwrap())
                .collect::<Vec<_>>(),
            ["c1", "c2"]
        );
        assert!(ends.iter().all(|e| e["status"] == "lost"));
    }

    #[test]
    fn finished_entries_are_trimmed_but_a_running_cell_is_never_forgotten() {
        let mut runs = Runs::default();
        runs.start_cell("first", "c0", None, None);
        for n in 0..KNOWN_CELLS + 10 {
            let id = format!("m{n}");
            runs.start_cell(&id, "c", None, None);
            runs.on_shell("execute_reply", Some(&id), &json!({"status": "aborted"}));
        }
        assert_eq!(runs.cell_of("first"), Some("c0"));
        assert_eq!(runs.cell_of("m0"), None);
        assert_eq!(runs.cell_of("m265"), Some("c"));
    }
}
