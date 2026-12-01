//! The local transport: every method of `Transport` on a planted home folder.
#![allow(clippy::unwrap_used, reason = "a broken fixture fails the test loudly")]

use std::panic::AssertUnwindSafe;
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use futures::{FutureExt, StreamExt};
use skyde_core::transport::{RUN_TIMEOUT, Transport};
use skyde_ssh::local::Local;
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

fn world() -> (TempDir, Local) {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().canonicalize().unwrap();
    (dir, Local::new(home))
}

#[tokio::test]
async fn run_answers_status_output_and_errors_in_the_home_folder() {
    let (_dir, local) = world();
    let out = local
        .run("pwd; echo $HOME; echo oops >&2; exit 3", None, RUN_TIMEOUT)
        .await
        .unwrap();
    let home = local.home().to_str().unwrap();
    assert_eq!(out.status, 3);
    assert_eq!(out.stdout, format!("{home}\n{home}\n"));
    assert_eq!(out.stderr, "oops\n");
}

#[tokio::test]
async fn run_gives_stdin_and_a_command_that_ignores_it_is_not_an_error() {
    let (_dir, local) = world();
    let out = local.run("cat", Some("typed"), RUN_TIMEOUT).await.unwrap();
    assert_eq!(out.stdout, "typed");
    let big = "x".repeat(1 << 20);
    let out = local.run("true", Some(&big), RUN_TIMEOUT).await.unwrap();
    assert_eq!(out.status, 0);
}

#[tokio::test]
async fn run_past_its_timeout_fails_and_ends_the_whole_command() {
    let (_dir, local) = world();
    // the grandchild keeps the pipes open: only ending the process group frees them
    let started = std::time::Instant::now();
    let error = local
        .run(
            "sleep 30 & sleep 30; echo late > late.txt",
            None,
            Duration::from_millis(300),
        )
        .await
        .err()
        .unwrap();
    assert!(
        error
            .to_string()
            .starts_with("command timed out after 0 s: sleep 30"),
        "{error}"
    );
    assert!(started.elapsed() < Duration::from_secs(5));
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!local.home().join("late.txt").exists());
}

#[tokio::test]
async fn spawn_has_three_pipes_a_pid_and_an_exit_status() {
    let (_dir, local) = world();
    let mut child = local.spawn("cat; echo bad >&2; exit 5").await.unwrap();
    assert!(child.control.pid().is_some());
    child.stdin.write_all(b"hello").await.unwrap();
    child.stdin.shutdown().await.unwrap();
    drop(child.stdin);
    let (mut out, mut err) = (String::new(), String::new());
    child.stdout.read_to_string(&mut out).await.unwrap();
    child.stderr.read_to_string(&mut err).await.unwrap();
    assert_eq!((out.as_str(), err.as_str()), ("hello", "bad\n"));
    assert_eq!(child.control.wait().await.unwrap(), 5);
}

#[tokio::test]
async fn a_spawned_command_can_be_killed() {
    let (_dir, local) = world();
    let mut child = local.spawn("sleep 30").await.unwrap();
    child.control.kill().await.unwrap();
    assert_eq!(child.control.wait().await.unwrap(), -1);
}

#[tokio::test]
async fn stream_lines_gives_each_line_and_ends_with_the_command() {
    let (_dir, local) = world();
    let lines: Vec<String> = local
        .stream_lines("printf 'a\\nb\\n\\nlast'")
        .await
        .unwrap()
        .collect()
        .await;
    assert_eq!(lines, ["a", "b", "", "last"]);
}

#[tokio::test]
async fn dropping_the_line_stream_ends_the_command() {
    let (_dir, local) = world();
    let mut lines = local
        .stream_lines("sh -c 'echo $$ > pid.txt; echo up; sleep 30'")
        .await
        .unwrap();
    assert_eq!(lines.next().await.as_deref(), Some("up"));
    let pid = std::fs::read_to_string(local.home().join("pid.txt")).unwrap();
    drop(lines);
    let alive = || {
        std::process::Command::new("kill")
            .args(["-0", pid.trim()])
            .output()
            .unwrap()
            .status
            .success()
    };
    for _ in 0..50 {
        if !alive() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the command is still running");
}

#[tokio::test]
async fn forward_is_the_same_port_and_tunnel_reaches_loopback() {
    let (_dir, local) = world();
    assert_eq!(local.forward(4242).await.unwrap(), 4242);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut buffer = [0u8; 4];
        socket.read_exact(&mut buffer).await.unwrap();
        socket.write_all(&buffer).await.unwrap();
    });
    let (mut read, mut write) = local.tunnel(port).await.unwrap();
    write.write_all(b"ping").await.unwrap();
    let mut echoed = [0u8; 4];
    read.read_exact(&mut echoed).await.unwrap();
    assert_eq!(&echoed, b"ping");
}

#[tokio::test]
async fn tunnel_to_a_closed_port_fails() {
    let (_dir, local) = world();
    // a bound socket that never listens: the port stays reserved (no parallel test can take it)
    // and every connection to it is refused
    let closed = tokio::net::TcpSocket::new_v4().unwrap();
    closed.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let port = closed.local_addr().unwrap().port();
    assert!(local.tunnel(port).await.is_err());
}

#[tokio::test]
async fn get_copies_atomically_and_stamps_the_time() {
    let (dir, local) = world();
    std::fs::write(local.home().join("data.bin"), b"payload").unwrap();
    let target = dir.path().join("out/copy.bin");
    std::fs::create_dir_all(target.parent().unwrap()).unwrap();
    local
        .get("data.bin", &target, 1_000_000_000.0)
        .await
        .unwrap();
    assert_eq!(std::fs::read(&target).unwrap(), b"payload");
    let stamped = std::fs::metadata(&target).unwrap().modified().unwrap();
    assert_eq!(
        stamped,
        SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000)
    );
    assert!(!dir.path().join("out/copy.bin.part").exists());
    let missing = local
        .get("absent.bin", &dir.path().join("out/absent.bin"), 1.0)
        .await;
    assert!(missing.is_err());
    assert!(!dir.path().join("out/absent.bin.part").exists());
}

#[tokio::test]
async fn send_installs_byte_for_byte_creates_folders_and_reports_progress() {
    let (dir, local) = world();
    let source = dir.path().join("src.bin");
    let bytes: Vec<u8> = (0..(2 << 20) + 5)
        .map(|n| u8::try_from(n % 251).unwrap())
        .collect();
    std::fs::write(&source, &bytes).unwrap();
    let seen = Mutex::new(Vec::new());
    let report = |sent: u64, total: u64| seen.lock().unwrap().push((sent, total));
    local
        .send(&source, "deep/er/dest.bin", Some(&report))
        .await
        .unwrap();
    assert_eq!(
        std::fs::read(local.home().join("deep/er/dest.bin")).unwrap(),
        bytes
    );
    let total = bytes.len() as u64;
    let seen = seen.into_inner().unwrap();
    assert!(seen.len() >= 3 && seen.iter().all(|&(_, t)| t == total));
    assert_eq!(seen.last(), Some(&(total, total)));
    assert!(!local.home().join("deep/er/.dest.bin.skydepart").exists());
}

#[tokio::test]
async fn a_failed_send_leaves_the_previous_file() {
    let (dir, local) = world();
    std::fs::write(local.home().join("keep.txt"), b"old").unwrap();
    let error = local
        .send(&dir.path().join("nothing"), "keep.txt", None)
        .await;
    assert!(error.is_err());
    assert_eq!(
        std::fs::read(local.home().join("keep.txt")).unwrap(),
        b"old"
    );
    assert!(!local.home().join(".keep.txt.skydepart").exists());
}

#[tokio::test]
async fn a_send_cut_after_its_first_chunk_leaves_the_previous_file() {
    let (dir, local) = world();
    std::fs::write(local.home().join("keep.txt"), b"old").unwrap();
    // two chunks long, so a cut after the first one is mid-way
    let source = dir.path().join("new.bin");
    std::fs::write(&source, vec![7u8; (1 << 20) + 1]).unwrap();
    let cut = |_sent: u64, _total: u64| panic!("the connection was cut");
    let outcome = AssertUnwindSafe(local.send(&source, "keep.txt", Some(&cut)))
        .catch_unwind()
        .await;
    assert!(outcome.is_err(), "the send was cut");
    let kept = std::fs::read(local.home().join("keep.txt")).unwrap();
    // not assert_eq: a broken file would print a megabyte
    assert!(kept == b"old", "the destination holds {} bytes", kept.len());
}

#[tokio::test]
async fn pty_runs_on_a_terminal_with_the_size_term_and_input() {
    let (_dir, local) = world();
    let mut pty = local
        .pty(
            "sh -c 'stty size; echo $TERM; read line; echo got:$line'",
            100,
            30,
        )
        .await
        .unwrap();
    pty.write(b"typed\n").await.unwrap();
    let mut seen = String::new();
    while !seen.contains("got:typed") {
        let chunk = pty.read().await.unwrap();
        assert!(!chunk.is_empty(), "the terminal ended early: {seen:?}");
        seen.push_str(&String::from_utf8_lossy(&chunk));
    }
    assert!(
        seen.contains("30 100") && seen.contains("xterm-256color"),
        "{seen:?}"
    );
    pty.resize(90, 20).await.unwrap();
    pty.close().await.unwrap();
    assert_eq!(pty.read().await.unwrap(), Vec::<u8>::new());
}

#[tokio::test]
async fn closing_a_terminal_hangs_up_its_program() {
    let (_dir, local) = world();
    let mut pty = local.pty("sleep 30", 80, 24).await.unwrap();
    let started = std::time::Instant::now();
    pty.close().await.unwrap();
    assert!(started.elapsed() < Duration::from_secs(2));
}

#[tokio::test]
async fn a_closed_transport_refuses_every_call() {
    let (_dir, local) = world();
    local.close().await.unwrap();
    assert!(local.run("true", None, RUN_TIMEOUT).await.is_err());
    assert!(local.spawn("true").await.is_err());
    assert!(local.stream_lines("true").await.is_err());
    assert!(local.forward(1).await.is_err());
    assert!(local.tunnel(1).await.is_err());
    assert!(local.pty("true", 80, 24).await.is_err());
}
