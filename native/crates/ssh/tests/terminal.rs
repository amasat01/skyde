//! The page's terminal over a scripted machine: opening, typing, resizing, ending.
#![allow(clippy::unwrap_used, reason = "a broken fixture fails the test loudly")]

mod support;

use std::sync::atomic::Ordering;
use std::time::Duration;

use serde_json::json;
use support::{BREAK, Fixture};

#[tokio::test]
async fn a_terminal_cannot_open_without_a_connection() {
    let mut page = Fixture::start(false).await;
    page.op(json!({"op": "term_open", "cols": 80, "rows": 24}))
        .await;
    let error = page.next("error").await;
    assert_eq!(error["op"], "term_open");
    assert!(error["msg"].as_str().unwrap().contains("not connected"));
}

#[tokio::test]
async fn opening_attaches_the_shell_window_of_the_sessions_tmux() {
    let mut page = Fixture::start(true).await;
    page.op(json!({"op": "term_open", "cols": 80, "rows": 24}))
        .await;
    page.see("screen").await;
    let commands = page.machine.commands.lock().unwrap().clone();
    assert!(
        commands[0].contains("tmux has-session -t =skyde-s1"),
        "{commands:?}"
    );
    assert!(commands[0].contains("-n shell -c /w"), "{commands:?}");
    assert_eq!(commands[1], "tmux attach -t =skyde-s1:shell");
}

/// F1: input typed before the terminal's first output reaches the shell.
#[tokio::test]
async fn input_typed_before_the_first_output_reaches_the_shell() {
    let mut page = Fixture::start(true).await;
    page.op(json!({"op": "term_open", "cols": 80, "rows": 24}))
        .await;
    page.op(json!({"op": "term_input", "data": "early\n"}))
        .await;
    page.see("got:early").await;
    page.op(json!({"op": "term_input", "data": "late\n"})).await;
    page.see("got:late").await;
}

/// F2: a disconnect gives the open terminal its `term_exit`.
#[tokio::test]
async fn a_disconnect_ends_the_open_terminal_with_term_exit() {
    let mut page = Fixture::start(true).await;
    page.op(json!({"op": "term_open", "cols": 80, "rows": 24}))
        .await;
    page.see("screen").await;
    page.host.disconnected(&page.connection).await;
    let exit = page.next("term_exit").await;
    assert!(exit.get("reason").is_none());
    assert_eq!(page.machine.log.lock().unwrap().as_slice(), ["close"]);
    // no terminal is left: a second disconnect says nothing more
    page.host.disconnected(&page.connection).await;
    page.op(json!({"op": "term_open", "cols": 80, "rows": 24}))
        .await;
    assert_eq!(page.next("term_output").await["data"], "screen");
}

#[tokio::test]
async fn a_terminal_whose_read_fails_ends_with_term_exit_saying_why() {
    let mut page = Fixture::start(true).await;
    page.op(json!({"op": "term_open", "cols": 80, "rows": 24}))
        .await;
    page.see("screen").await;
    page.machine.broken.store(true, Ordering::Release);
    let wake = page.machine.newest.lock().unwrap().clone().unwrap();
    wake.send(Some(b"x".to_vec())).unwrap();
    let exit = page.next("term_exit").await;
    assert!(exit["reason"].as_str().unwrap().contains(BREAK), "{exit}");
}

#[tokio::test]
async fn reopening_replaces_the_terminal_and_tells_the_old_one_ended() {
    let mut page = Fixture::start(true).await;
    page.op(json!({"op": "term_open", "cols": 80, "rows": 24}))
        .await;
    page.see("screen").await;
    page.op(json!({"op": "term_open", "cols": 80, "rows": 24}))
        .await;
    page.next("term_exit").await;
    page.see("screen").await;
    assert_eq!(page.machine.log.lock().unwrap().as_slice(), ["close"]);
}

#[tokio::test]
async fn a_program_that_ends_by_itself_gives_one_term_exit() {
    let mut page = Fixture::start(true).await;
    page.op(json!({"op": "term_open", "cols": 80, "rows": 24}))
        .await;
    page.see("screen").await;
    let end = page.machine.newest.lock().unwrap().clone().unwrap();
    end.send(None).unwrap();
    page.next("term_exit").await;
    // closing afterwards finds nothing open: no second term_exit
    page.host.disconnected(&page.connection).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    page.op(json!({"op": "term_open", "cols": 80, "rows": 24}))
        .await;
    assert_eq!(page.next("term_output").await["data"], "screen");
}

#[tokio::test]
async fn a_resize_is_clamped_to_one_to_a_thousand() {
    let mut page = Fixture::start(true).await;
    page.op(json!({"op": "term_open", "cols": 80, "rows": 24}))
        .await;
    page.see("screen").await;
    page.op(json!({"op": "term_resize", "cols": 5000, "rows": 0}))
        .await;
    page.op(json!({"op": "term_input", "data": "x"})).await;
    page.see("got:x").await;
    assert_eq!(
        page.machine.log.lock().unwrap().as_slice(),
        ["resize 1000x1"]
    );
}

#[tokio::test]
async fn input_with_no_terminal_open_is_ignored() {
    let mut page = Fixture::start(true).await;
    page.op(json!({"op": "term_input", "data": "x"})).await;
    page.op(json!({"op": "term_resize", "cols": 10, "rows": 10}))
        .await;
    page.op(json!({"op": "bogus"})).await;
    assert_eq!(page.next("error").await["op"], "bogus");
}
