"""The service half of the echo fixture plugin: stdlib only, JSON-RPC 2.0 on stdin and stdout.

Besides the contract it offers test hooks: `echo/wave` publishes an array, `echo/follow` and
`echo/seen` exercise a bus subscription, `echo/blob` answers `{bytes, type}`, `echo/save`
and `echo/ask` make the host write a file or ask the page
(`host/write_file`, `host/page_request`, and any other through `echo/host`),
`echo/sleep` answers after the given seconds, `echo/refuse` fails with a given message and HTTP
status, `echo/handshake` answers what `initialize` carried, and `echo/crash`
(or the tool `say` with the text `crash`) dies with a message on stderr.
The tool `say` with the text `snap` answers an image.
"""

import base64
import json
import os
import signal
import struct
import sys
import time

CONTRACT = int(sys.argv[sys.argv.index("--contract") + 1]) if "--contract" in sys.argv else 1
PNG = b"\x89PNG\r\n\x1a\nfixture"
calls = 0
seen = []
handshake = {}  # what `initialize` carried


def send(message):
    """Write one JSON line to the host."""
    sys.stdout.write(json.dumps(message) + "\n")
    sys.stdout.flush()


def notify(method, params):
    """Send a notification (no id) to the host."""
    send({"jsonrpc": "2.0", "method": method, "params": params})


def request(method, params):
    """Ask the host a request and wait for its answer; a `bus/message` meanwhile is kept."""
    send({"jsonrpc": "2.0", "id": "from-service", "method": method, "params": params})
    while True:
        message = json.loads(sys.stdin.readline())
        if message.get("id") == "from-service" and "method" not in message:
            if "error" in message:
                raise RuntimeError(message["error"]["message"])
            return message["result"]
        if message.get("method") == "bus/message":
            seen.append(message["params"])


def crash():
    """Die with a message on stderr and exit code 3."""
    sys.stderr.write("boom\n")
    sys.stderr.flush()
    os._exit(3)


class RefusedError(Exception):
    """A request the service refuses; `status` is the HTTP status the page should see."""

    def __init__(self, message, status):
        """Keep the message and the status."""
        super().__init__(message)
        self.status = status


def handle(method, params):
    """The result of one request; `shutdown` and `echo/crash` end the process."""
    global calls
    if method == "initialize":
        handshake.update(params)
        notify("bus/declare", {"topic": "echo/count", "type": "scalar"})
        return {"contract": CONTRACT, "capabilities": ["tools", "bus"]}
    if method == "shutdown":
        return {}
    if method == "tools/call":
        if params["arguments"]["text"] == "crash":
            crash()
        if params["arguments"]["text"] == "snap":
            return {"image": base64.b64encode(PNG).decode()}
        calls += 1
        notify("bus/publish", {"topic": "echo/count", "value": calls})
        text = params["arguments"]["text"] * params["arguments"].get("times", 1)
        return {"content": [{"type": "text", "text": text}]}
    if method == "echo/refuse":
        raise RefusedError(params["message"], params.get("status"))
    if method == "echo/handshake":
        return handshake
    if method == "echo/sleep":
        time.sleep(params["seconds"])
        return {}
    if method == "echo/ping":
        return {"pong": params}
    if method == "echo/blob":
        return {"bytes": base64.b64encode(PNG).decode(), "type": "image/png"}
    if method == "echo/save":
        return request("host/write_file", params)
    if method == "echo/ask":
        return request("host/page_request", params)
    if method == "echo/host":
        return request(params["method"], params["params"])
    if method == "echo/wave":
        notify("bus/declare", {"topic": "echo/wave", "type": "array"})
        data = struct.pack("<4f", 0.0, 1.0, 2.0, 3.0)
        value = {"dtype": "f32", "shape": [4], "data": base64.b64encode(data).decode()}
        notify("bus/publish", {"topic": "echo/wave", "value": value})
        return {}
    if method == "echo/follow":
        notify("bus/subscribe", params)
        return {}
    if method == "echo/seen":
        return seen
    if method == "echo/crash":
        crash()
    if method == "echo/stubborn":
        stubborn.append(params["marker"])
        signal.signal(signal.SIGTERM, cleaned_up)
        return {}
    raise LookupError(f"unknown method {method}")


def cleaned_up(signum, frame):
    """On SIGTERM after `echo/stubborn`: leave the marker file, as a cleanup would, and exit."""
    with open(stubborn[0], "w") as f:
        f.write("terminated")
    sys.exit(0)


stubborn = []  # the marker path once `echo/stubborn` asked to ignore `shutdown` and stdin's end
for line in sys.stdin:
    message = json.loads(line)
    if "id" not in message:
        if message["method"] == "bus/message":
            seen.append(message["params"])
        continue
    try:
        send(
            {
                "jsonrpc": "2.0",
                "id": message["id"],
                "result": handle(message["method"], message["params"]),
            }
        )
    except LookupError as e:
        send({"jsonrpc": "2.0", "id": message["id"], "error": {"code": -32601, "message": str(e)}})
    except RefusedError as e:
        error = {"code": -32000, "message": str(e), "data": {"status": e.status}}
        send({"jsonrpc": "2.0", "id": message["id"], "error": error})
    if message["method"] == "shutdown" and not stubborn:
        break
while stubborn:  # stdin closed too: only a signal ends this service now
    time.sleep(0.1)
