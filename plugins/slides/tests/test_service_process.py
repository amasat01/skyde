"""The slides half run alone as a process (its binary): JSON-RPC lines on stdin and stdout."""

import json
import subprocess
import threading

from halfproc import BINARY


def answers(workspace, *requests):
    """The replies of a fresh service process to `requests` (method, params), then shutdown."""
    lines = [
        {"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {"workspace": workspace}}
    ]
    lines += [
        {"jsonrpc": "2.0", "id": n, "method": method, "params": params}
        for n, (method, params) in enumerate(requests, 1)
    ]
    lines.append({"jsonrpc": "2.0", "id": len(lines), "method": "shutdown", "params": {}})
    done = subprocess.run(
        [str(BINARY)],
        input="".join(json.dumps(line) + "\n" for line in lines),
        capture_output=True,
        text=True,
        timeout=30,
    )
    assert done.returncode == 0, done.stderr
    replies = [json.loads(line) for line in done.stdout.splitlines()]
    return {reply["id"]: reply for reply in replies}


def test_a_deck_call_without_a_path_is_refused_with_400(tmp_path):
    reply = answers(str(tmp_path), ("slides/comments", {"path": None}))[1]
    assert reply["error"]["data"]["status"] == 400


def test_a_defect_in_one_request_is_answered_and_the_service_keeps_serving(tmp_path):
    (tmp_path / "bad.md").write_bytes(b"\xff\xfe not utf-8")  # reading it raises a decode error
    (tmp_path / "talk.md").write_text("# One\n")
    replies = answers(
        str(tmp_path), ("slides/deck", {"path": "bad.md"}), ("slides/deck", {"path": "talk.md"})
    )
    assert "invalid utf-8" in replies[1]["error"]["message"]  # the defect, by name
    assert replies[2]["result"]["text"] == "# One\n"


def test_a_slow_request_does_not_block_the_requests_behind_it(tmp_path):
    """A theme build waits for the host; a deck read sent meanwhile is answered first.

    The test plays the host: it holds back the answer to the theme build's trust question,
    reads the deck's answer, and only then answers the question.
    """
    (tmp_path / "talk.md").write_text("# One\n")
    process = subprocess.Popen(
        [str(BINARY)],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        text=True,
    )
    stdin, stdout = process.stdin, process.stdout
    assert stdin and stdout  # both are pipes

    watchdog = threading.Timer(10, process.kill)  # a blocked service fails the test, not hangs it
    watchdog.start()

    def send(message):
        stdin.write(json.dumps({"jsonrpc": "2.0", **message}) + "\n")
        stdin.flush()

    def read():
        return json.loads(stdout.readline())

    try:
        send({"id": 0, "method": "initialize", "params": {"workspace": str(tmp_path)}})
        assert read()["id"] == 0
        theme = {"path": "talk.md", "template": "https://example.org/theme"}
        send({"id": 1, "method": "slides/theme", "params": theme})
        question = read()
        assert question["method"] == "host/trust_check"
        send({"id": 2, "method": "slides/deck", "params": {"path": "talk.md"}})
        assert read()["id"] == 2  # the deck is answered while the theme still waits
        send({"id": question["id"], "result": {"trusted": False}})
        reply = read()
        assert reply["id"] == 1 and reply["result"]["theme_untrusted"]
        send({"id": 3, "method": "shutdown", "params": {}})
        assert read()["id"] == 3
        assert process.wait(timeout=10) == 0
    finally:
        watchdog.cancel()
        process.kill()
        process.communicate()
