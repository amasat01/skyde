"""The Rust slides half run alone as a process, its `host/...` requests answered by a StubHost.

The half's tests speak to it as the host does: JSON-RPC lines on its stdin and stdout. A request the
half makes of the host is answered on the reader thread by `stub.request`, so a test drives the half
exactly as the app would, with the host's answers under the test's control.
"""

import json
import os
import pathlib
import queue
import subprocess
import sys
import threading

ROOT = pathlib.Path(__file__).resolve().parents[3]
BINARY = ROOT / "native" / "target" / "release" / "slides-service"  # built by `make host`


class HostRefusedError(Exception):
    """A refusal a StubHost gives: the host's message and the HTTP status it asked for."""

    def __init__(self, message, status=None):
        """Keep the message and the status."""
        super().__init__(message)
        self.status = status


HOST_SKIP = (".git", "node_modules", "__pycache__")  # folders the host's tree walk never enters


def tree_files(root, skip):
    """The relative paths of the files under `root`, as the host lists them (docs/PLUGINS.md).

    Folders come in sorted order and files sorted within each; a `skip` folder is not entered.
    """
    walked = []
    for folder, dirs, files in os.walk(root):
        dirs[:] = [d for d in dirs if d not in skip]
        walked.append((folder, files))
    return [
        os.path.relpath(os.path.join(folder, name), root)
        for folder, files in sorted(walked)
        for name in sorted(files)
    ]


def no_page(params):
    """The default page of a StubHost: a test that expects no page request fails when one comes."""
    raise AssertionError(f"unexpected page request {params}")


class StubHost:
    """The host as a service sees it, in process: answers the `host/...` requests of a theme build.

    `page` answers a page request; the share requests are only recorded. `trusted` holds the
    (deck, template, python, root) combinations the user confirmed, `pythons` the interpreters the
    app allows, `requests` every request made. A tree is listed as the host lists it.
    """

    def __init__(self):
        """Nothing is trusted yet; the app's own python is allowed."""
        self.trusted, self.pythons, self.requests = set(), [sys.executable], []
        self.page = no_page  # answers a `host/page_request`: page(params) -> result, or raises

    @staticmethod
    def key(params):
        """The combination a trust request names."""
        return tuple(params[k] for k in ("deck", "template", "python", "root"))

    def run_local(self, params):
        """Run an interpreter as the host does: a listed `python` (or this one) with `args`.

        Answers {code, stdout, stderr}; running out of `timeout` seconds is a refusal.
        """
        python = params["python"] or sys.executable
        if python not in self.pythons:
            raise HostRefusedError(f"{python} is not an interpreter the app lists", 400)
        try:
            done = subprocess.run(
                [python, *params["args"]],
                cwd=params["cwd"],
                env={**os.environ, **params.get("env", {})},
                capture_output=True,
                text=True,
                timeout=params["timeout"],
            )
        except subprocess.TimeoutExpired:
            raise HostRefusedError(f"{python} ran out of {params['timeout']} s", 504) from None
        return {"code": done.returncode, "stdout": done.stdout, "stderr": done.stderr}

    def request(self, method, params):
        """Answer one `host/...` request of the half."""
        self.requests.append((method, params))
        if method == "host/trust_check":
            return {"trusted": self.key(params) in self.trusted}
        if method == "host/trust_grant":
            self.trusted.add(self.key(params))
            return {}
        if method == "host/pythons":
            return {"pythons": self.pythons}
        if method == "host/private_sites":
            return {"hosts": []}
        if method == "host/tree_files":
            skip = HOST_SKIP + tuple(params.get("skip") or ())
            return {"files": tree_files(params["root"], skip)}
        if method == "host/run_local":
            return self.run_local(params)
        if method == "host/page_request":
            return self.page(params)
        if method.startswith("host/share_"):  # the host's share channel: recorded in `requests`
            return {}
        raise AssertionError(f"unexpected host request {method}")


class HalfError(Exception):
    """An error answer of the half: `code` as JSON-RPC gives it, `status` the HTTP status asked."""

    def __init__(self, error):
        """Keep the error's message, code and status."""
        super().__init__(error["message"])
        self.code = error["code"]
        self.status = (error.get("data") or {}).get("status")


class Half:
    """The slides half as a process; `call` sends one request and returns its result."""

    def __init__(self, stub, workspace="", state=""):
        """Start the half and complete `initialize` with `workspace` and `state`."""
        if not BINARY.is_file():
            raise RuntimeError(f"no slides half at {BINARY}: build it with `make host`")
        self.stub, self.state, self.next_id, self.answers = stub, str(state), 0, {}
        self.lock = threading.Lock()
        self.proc = subprocess.Popen(
            [str(BINARY)], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True
        )
        assert self.proc.stdin and self.proc.stdout  # both are pipes
        self.stdin, self.stdout = self.proc.stdin, self.proc.stdout
        threading.Thread(target=self._read, daemon=True).start()
        self.use_workspace(workspace)

    def use_workspace(self, workspace):
        """Point the half at the folder `workspace` (the handshake again, the same state folder)."""
        self.call("initialize", {"workspace": str(workspace), "state": self.state})

    def _send(self, message):
        with self.lock:
            self.stdin.write(json.dumps(message) + "\n")
            self.stdin.flush()

    def _read(self):
        """Hand answers to the waiting caller; answer the half's own requests with the stub."""
        for line in self.stdout:
            message = json.loads(line)
            if "method" not in message:
                self.answers.setdefault(message["id"], queue.Queue()).put(message)
                continue
            if "id" not in message:
                continue  # a notification: the slides half sends none the tests read
            reply = {"jsonrpc": "2.0", "id": message["id"]}
            try:
                reply["result"] = self.stub.request(message["method"], message.get("params") or {})
            except Exception as e:  # the host's refusal, as the host words it
                status = getattr(e, "status", None)
                reply["error"] = {"code": -32000, "message": str(e), "data": {"status": status}}
            self._send(reply)

    def call(self, method, params=None, timeout=60):
        """The result of `method`; HalfError when the half answers with an error."""
        with self.lock:
            self.next_id += 1
            number = self.next_id
        waiting = self.answers.setdefault(number, queue.Queue())
        self._send({"jsonrpc": "2.0", "id": number, "method": method, "params": params or {}})
        answer = waiting.get(timeout=timeout)
        del self.answers[number]
        if "error" in answer:
            raise HalfError(answer["error"])
        return answer["result"]

    def close(self):
        """Ask the half to shut down and wait for it to end."""
        self.call("shutdown")
        self.stdin.close()
        self.proc.wait(timeout=10)
        self.stdout.close()
