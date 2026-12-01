//! The protocol types against docs/PROTOCOL.md and against the messages the host-level tests
//! (tests/host) send and read.

use std::collections::BTreeSet;
use std::fmt::Debug;

use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use skyde_core::host::event_value;
use skyde_core::protocol::events::{
    self, Appearance, AuthCancel, AuthPrompt, Bus, BusOverview, BusTopic, Dir, Done, ErrorEvent,
    File, FileChanged, FileSaved, Formatted, GitDiff, GitStatus, Hello, KernelCwd, KernelInspect,
    Lint, Mirror, Output, PageRequest, Pythons, RemoteNav, Search, ServiceResult, Share, State,
    TermExit, TermOutput, Upload, Web,
};
use skyde_core::protocol::ops::{self, BusMode, Scalar};
use skyde_core::protocol::{Event, Op, Root, TargetKind};

/// The names of the listed op types, in the protocol table's words.
macro_rules! names {
    ($trait:ident: $($type:ty),+ $(,)?) => {
        [$(<$type as $trait>::NAME),+]
    };
}

/// The first-column names of the table whose header row starts with `header`.
fn table_names(doc: &str, header: &str) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    let mut inside = false;
    for line in doc.lines() {
        if line.starts_with(header) {
            inside = true;
        } else if inside && !line.starts_with('|') {
            break;
        } else if inside {
            let cell = line
                .trim_start_matches('|')
                .split('|')
                .next()
                .unwrap_or_default();
            if let Some(name) = cell
                .trim()
                .strip_prefix('`')
                .and_then(|c| c.strip_suffix('`'))
            {
                names.insert(name.to_owned());
            }
        }
    }
    names
}

fn assert_same_set(what: &str, documented: &BTreeSet<String>, typed: &[&str]) {
    let typed: BTreeSet<String> = typed.iter().map(|n| (*n).to_owned()).collect();
    let missing: Vec<_> = documented.difference(&typed).collect();
    let extra: Vec<_> = typed.difference(documented).collect();
    assert!(
        missing.is_empty(),
        "{what} in PROTOCOL.md without a type: {missing:?}"
    );
    assert!(
        extra.is_empty(),
        "{what} types not in PROTOCOL.md: {extra:?}"
    );
}

fn protocol_doc() -> String {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../docs/PROTOCOL.md");
    std::fs::read_to_string(path).expect("docs/PROTOCOL.md is readable")
}

#[test]
fn every_op_of_the_protocol_table_has_exactly_one_type() {
    let typed = names!(Op:
        ops::Connect, ops::AuthReply, ops::Execute, ops::Interrupt, ops::Restart,
        ops::KernelInspect, ops::Shutdown, ops::Disconnect, ops::SetKernelCwd, ops::Setup,
        ops::WebOpen, ops::SetVar, ops::ListPythons, ops::ListDir, ops::ReadFile, ops::WriteFile,
        ops::ListVersions, ops::ReadVersion, ops::WatchFiles, ops::SearchFiles, ops::LintFile, ops::FormatFile, ops::GitStatus,
        ops::GitDiff, ops::GitDiscard, ops::GitCommit, ops::ServiceCall, ops::BusDeclare,
        ops::BusPublish, ops::BusSubscribe, ops::BusUnsubscribe, ops::BusOverview,
        ops::TermOpen, ops::TermInput, ops::TermResize,
    );
    assert_same_set("op", &table_names(&protocol_doc(), "| op "), &typed);
}

#[test]
fn every_event_of_the_protocol_table_has_exactly_one_type() {
    let typed = names!(Event:
        events::Hello, events::State, events::AuthPrompt, events::AuthCancel, events::Output,
        events::Done,
        events::Metrics, events::ErrorEvent, events::TermOutput, events::TermExit,
        events::MetricsError, events::Media, events::Pythons, events::Web, events::Mirror,
        events::AgentRequest, events::PageRequest, events::ServiceResult, events::Bus,
        events::KernelCwd, events::KernelInspect, events::BusOverview, events::BusTopic,
        events::Upload, events::Dir, events::File, events::FileSaved, events::FileChanged,
        events::Versions, events::Version,
        events::Lint, events::Formatted, events::GitStatus, events::GitDiff, events::Search,
        events::Share, events::Appearance, events::RemoteNav,
    );
    assert_same_set("event", &table_names(&protocol_doc(), "| ev "), &typed);
}

/// Parses `wire` as the op `T`, after checking that its `op` key is `T`'s name.
fn op<T: Op + Debug>(wire: &Value) -> T {
    assert_eq!(wire["op"], T::NAME);
    serde_json::from_value(wire.clone()).unwrap_or_else(|e| panic!("{}: {e}", T::NAME))
}

/// Parses `wire` as the event `T` and checks that sending it gives `wire` back.
fn round_trip<T: Event + DeserializeOwned + Debug>(wire: &Value) -> T {
    let parsed: T =
        serde_json::from_value(wire.clone()).unwrap_or_else(|e| panic!("{}: {e}", T::NAME));
    assert_eq!(&event_value(&parsed), wire, "{}", T::NAME);
    parsed
}

#[test]
fn connection_ops_parse_as_the_host_tests_send_them() {
    // tests/host/test_server.py
    let connect = op::<ops::Connect>(&json!({
        "op": "connect",
        "target": {"kind": "ssh", "host": "x", "python": "/usr/bin/python3", "session": "s1"},
    }));
    assert_eq!(connect.target.kind, TargetKind::Ssh);
    assert_eq!(connect.target.host.as_deref(), Some("x"));
    let reply = op::<ops::AuthReply>(&json!({"op": "auth_reply", "id": 3, "answers": ["s3cret"]}));
    assert_eq!((reply.id, reply.answers), (3, vec!["s3cret".to_owned()]));
    let run = op::<ops::Execute>(&json!({"op": "execute", "cell": "a", "code": "6*7"}));
    assert_eq!(
        (run.cell.as_str(), run.timeout, run.lang),
        ("a", None, None)
    );
    // tests/host/test_folder.py
    let listing =
        op::<ops::ListDir>(&json!({"op": "list_dir", "target": {"kind": "local", "host": ""}}));
    assert_eq!(listing.root, Root::Target);
    op::<ops::SetKernelCwd>(&json!({"op": "set_kernel_cwd", "cwd": "workspace"}));
    op::<ops::KernelInspect>(&json!({"op": "kernel_inspect"}));
    let var = op::<ops::SetVar>(&json!({"op": "set_var", "name": "n", "value": 2.5}));
    assert_eq!(var.value, Scalar::Float(2.5));
    op::<ops::WebOpen>(&json!({"op": "web_open", "id": "w1", "port": 8000, "base": true}));
}

#[test]
fn file_ops_parse_as_the_host_tests_send_them() {
    // tests/host/test_file_ops.py: write_file on the workspace root, base null
    let write = op::<ops::WriteFile>(&json!(
        {"op": "write_file", "root": "workspace", "path": "n.txt", "text": "x", "base": null}
    ));
    assert_eq!((write.root, write.base), (Root::Workspace, None));
    let search =
        op::<ops::SearchFiles>(&json!({"op": "search_files", "q": "x", "case": true, "tag": "t"}));
    assert_eq!(search.case, Some(true));
    let watch = op::<ops::WatchFiles>(
        &json!({"op": "watch_files", "root": "workspace", "paths": ["a.py"]}),
    );
    assert!(watch.hashes.is_empty());
    let held = op::<ops::WatchFiles>(&json!(
        {"op": "watch_files", "root": "workspace", "paths": ["a.py", "b.py"], "hashes": {"a.py": "h1"}}
    ));
    assert_eq!(held.hashes.get("a.py").map(String::as_str), Some("h1"));
    op::<ops::GitCommit>(&json!({"op": "git_commit", "root": "workspace", "message": "m"}));
}

#[test]
fn plugin_ops_parse_as_the_host_tests_send_them() {
    // tests/host/test_plugin_socket.py
    let declare = op::<ops::BusDeclare>(
        &json!({"op": "bus_declare", "plugin": "echo", "topic": "echo/level", "type": "scalar"}),
    );
    assert_eq!(declare.topic, "echo/level");
    let subscribe = op::<ops::BusSubscribe>(
        &json!({"op": "bus_subscribe", "topic": "echo/wave", "mode": "since_last_render"}),
    );
    assert_eq!(subscribe.mode, BusMode::SinceLastRender);
    op::<ops::BusPublish>(
        &json!({"op": "bus_publish", "plugin": "echo", "topic": "echo/level", "value": 0.5}),
    );
    op::<ops::BusUnsubscribe>(&json!({"op": "bus_unsubscribe", "topic": "echo/level"}));
    let call = op::<ops::ServiceCall>(
        &json!({"op": "service_call", "id": "r1", "method": "echo/ping", "params": {"n": 1}}),
    );
    assert_eq!(call.params, Some(json!({"n": 1})));
    op::<ops::BusOverview>(&json!({"op": "bus_overview", "follow": true}));
}

#[test]
fn a_known_op_with_a_missing_required_field_is_refused_by_name() {
    let err = serde_json::from_value::<ops::Execute>(json!({"op": "execute", "cell": "a"}))
        .expect_err("`code` is required");
    assert!(err.to_string().contains("code"), "{err}");
}

#[test]
fn session_events_serialize_as_the_host_tests_read_them() {
    // tests/host/fakesession.py: the state event and the hello that wraps it
    round_trip::<State>(&json!({
        "ev": "state", "conn": "connected", "kernel": "busy", "target": null, "detail": "", "cwd": null,
    }));
    round_trip::<Hello>(&json!({
        "ev": "hello",
        "state": {"conn": "connected", "kernel": "busy", "target": null, "detail": "", "cwd": null},
        "pending": ["c7"],
        "media": [],
        "plugin_events": [{"to": "slides", "on": false}],
    }));
    // tests/host/test_server.py: the password prompt
    round_trip::<AuthPrompt>(&json!({
        "ev": "auth_prompt", "id": 1, "title": "Authentication",
        "prompts": [{"text": "Password:", "echo": false}],
    }));
    round_trip::<AuthCancel>(&json!({"ev": "auth_cancel", "id": 1}));
    // tests/host/test_server.py: execute refused without a connection
    let refused =
        round_trip::<ErrorEvent>(&json!({"ev": "error", "msg": "not connected", "op": "execute"}));
    assert_eq!(refused.op.as_deref(), Some("execute"));
    round_trip::<ErrorEvent>(&json!({"ev": "error", "msg": "boom", "op": null}));
    round_trip::<Done>(&json!({"ev": "done", "cell": "a", "status": "ok", "count": 1, "ms": 12.5}));
    round_trip::<Output>(&json!({
        "ev": "output", "cell": "a", "type": "stream", "content": {"name": "stdout", "text": "42\n"},
    }));
    round_trip::<KernelCwd>(&json!({"ev": "kernel_cwd", "cwd": "workspace"}));
}

#[test]
fn file_events_serialize_as_the_host_tests_read_them() {
    // tests/host/test_file_ops.py
    round_trip::<FileSaved>(&json!(
        {"ev": "file_saved", "root": "workspace", "path": "a.sh", "hash": "ab12"}
    ));
    // tests/host/test_files_read.py
    round_trip::<File>(&json!({
        "ev": "file", "root": "target", "host": "x", "path": "sub/mod.py",
        "text": "x = 'café'\nprint(x)\n", "size": 21, "hash": "ab12", "truncated": false, "tag": "t1",
    }));
    round_trip::<FileChanged>(
        &json!({"ev": "file_changed", "root": "target", "path": "a", "hash": null}),
    );
    round_trip::<Dir>(&json!({
        "ev": "dir", "root": "workspace", "host": "local", "folder": "/w", "path": "", "parent": "",
        "truncated": false, "entries": [{"name": "src", "dir": true}, {"name": "a.py", "dir": false}],
    }));
    round_trip::<Lint>(&json!({
        "ev": "lint", "root": "target", "path": "a.py", "tool": "ruff", "ruff": true,
        "diagnostics": [{"line": 1, "col": 8, "message": "unused", "code": "F401"}],
    }));
    round_trip::<Formatted>(
        &json!({"ev": "formatted", "root": "target", "path": "a.py", "text": "x = 1\n"}),
    );
    // tests/host/test_source_control.py
    round_trip::<GitStatus>(&json!({
        "ev": "git_status", "root": "target", "branch": "main",
        "files": [{"path": "a.py", "status": "modified"}, {"path": "n.py", "status": "untracked"}],
        "error": null, "same_as": "workspace", "tag": "t1",
    }));
    round_trip::<GitDiff>(&json!(
        {"ev": "git_diff", "root": "workspace", "path": "a.py", "diff": "@@", "truncated": false}
    ));
    round_trip::<Search>(&json!({
        "ev": "search", "root": "workspace", "q": "x", "truncated": false,
        "matches": [{"path": "a.py", "line": 3, "text": "x = 1"}],
    }));
    round_trip::<Upload>(&json!({"ev": "upload", "name": "a.bin", "sent": 10, "total": 20}));
    round_trip::<Mirror>(&json!({"ev": "mirror", "replaced": ["a.py"]}));
}

#[test]
fn kernel_events_serialize_as_the_host_tests_read_them() {
    // tests/host/test_kernel_inspect.py: a kernel that cannot answer sends the error alone
    let refused = round_trip::<KernelInspect>(&json!({"ev": "kernel_inspect", "error": "boom"}));
    assert!(refused.report.is_none());
    let report = round_trip::<KernelInspect>(&json!({
        "ev": "kernel_inspect", "python": "3.12.1", "executable": "/usr/bin/python3", "cwd": "/w",
        "workspace": null, "target": null, "path": ["/w"], "count": 1,
        "variables": [{"name": "result", "type": "int", "repr": "7"}],
    }));
    assert_eq!(report.report.map(|r| r.count), Some(1));
    round_trip::<Pythons>(&json!({
        "ev": "pythons", "host": "x",
        "items": [{"path": "/usr/bin/python3", "label": "PATH", "version": "3.12.1", "ipykernel": true}],
    }));
    round_trip::<events::Metrics>(&json!({
        "ev": "metrics", "t": 1_700_000_000.5, "cpu": {"pct": 12.5, "n": 8},
        "ram": {"used": 1, "total": 2},
        "gpus": [{"i": 0, "name": "P2000", "util": 3.0, "vram_used": 4, "vram_total": 5}],
    }));
    round_trip::<events::MetricsError>(&json!({"ev": "metrics_error", "reason": "OSError: x"}));
    round_trip::<events::Media>(&json!({
        "ev": "media", "name": "a.png", "url": "/media/s/a.png?v=1.5", "kind": "image",
        "size": 3, "mtime": 1.5,
    }));
    round_trip::<TermOutput>(&json!({"ev": "term_output", "data": "ls\r\n"}));
    round_trip::<TermExit>(&json!({"ev": "term_exit"}));
    round_trip::<TermExit>(&json!({"ev": "term_exit", "reason": "closed"}));
}

#[test]
fn platform_events_serialize_as_the_host_tests_read_them() {
    // tests/host/test_mac_appearance.py
    round_trip::<Appearance>(&json!(
        {"ev": "appearance", "glass": "clear", "reduce_transparency": true, "accent": "#953DFF"}
    ));
    // tests/host/test_bus.py: a scalar value as a JSON text frame
    round_trip::<Bus>(&json!({"ev": "bus", "topic": "echo/a", "seq": 1, "t": 5, "value": 2.5}));
    round_trip::<Bus>(
        &json!({"ev": "bus", "topic": "echo/a", "seq": 4, "t": 5, "value": 2.5, "dropped": 3}),
    );
    let topic = json!({
        "topic": "echo/a", "writer": "echo", "type": "scalar", "seq": 1, "t": 5, "preview": "2.5",
    });
    round_trip::<BusTopic>(
        &json!({"ev": "bus_topic", "topic": "echo/a", "writer": "echo",
        "type": "scalar", "seq": 1, "t": 5, "preview": "2.5"}),
    );
    round_trip::<BusOverview>(&json!({"ev": "bus_overview", "now": 9, "topics": [topic]}));
    // tests/host/test_plugin_socket.py: the answers to service_call
    round_trip::<ServiceResult>(
        &json!({"ev": "service_result", "id": "r1", "result": {"pong": 1}}),
    );
    round_trip::<ServiceResult>(&json!({"ev": "service_result", "id": "r1", "result": null}));
    round_trip::<ServiceResult>(
        &json!({"ev": "service_result", "id": "r2", "error": "no such method"}),
    );
    round_trip::<ServiceResult>(&json!({
        "ev": "service_result", "id": "r3", "error": "not trusted",
        "untrusted": {"plugin": "echo", "name": "svc", "version": "1", "command": ["python3", "s.py"]},
    }));
    // a started share and a stopped one, as the share part sends them
    round_trip::<Share>(&json!({
        "ev": "share", "to": "slides", "on": true, "mode": "both", "fp": "AB:CD",
        "remote": "https://10.0.0.2:8443/r#t1", "audience": "https://10.0.0.2:8443/v#t2",
    }));
    round_trip::<Share>(&json!({"ev": "share", "to": "slides", "on": false}));
    round_trip::<RemoteNav>(&json!({"ev": "remote_nav", "to": "slides", "cmd": "goto 3"}));
    // the page request and the agent request, as the platform part sends them
    round_trip::<PageRequest>(&json!({
        "ev": "page_request", "id": "r", "plugin": "slides", "kind": "render", "params": {"n": 1},
    }));
    round_trip::<events::AgentRequest>(&json!({
        "ev": "agent_request", "id": "r", "plugin": "slides", "tool": "slides_list", "args": {},
    }));
    round_trip::<events::AgentRequest>(
        &json!({"ev": "agent_request", "id": "r", "tool": "open_view", "args": {"v": 1}}),
    );
    round_trip::<Web>(
        &json!({"ev": "web", "id": "w1", "origin": "http://127.0.0.1:41234", "token": "t"}),
    );
}
