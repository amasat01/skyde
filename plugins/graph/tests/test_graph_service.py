"""The graph plugin's service half: its JSON-RPC surface, and the plugin under the host.

The half is Rust (plugins/graph/service; its evaluation is tested there). Here it is spoken to as
the process its binary runs alone, then linked into a host process, whose socket carries its scope.
"""

import base64
import json
import pathlib
import queue
import shutil
import struct
import subprocess
import threading

import aiohttp
import pytest

from tests.harness.hostproc import HostProcess
from tests.harness.world import World

PLUGINS = pathlib.Path(__file__).resolve().parents[2]
SERVICE = PLUGINS.parent / "native" / "target" / "release" / "graph-service"  # built by `make host`

GRAPH = {
    "nodes": [
        {"id": "n1", "kind": "sine", "x": 0, "y": 0, "params": {"freq": 2}},
        {"id": "n2", "kind": "gain", "x": 0, "y": 0, "params": {"factor": 0.5}},
        {"id": "n3", "kind": "scope", "x": 0, "y": 0, "params": {}},
    ],
    "edges": [{"from": "n1.out", "to": "n2.in"}, {"from": "n2.out", "to": "n3.in"}],
}


class Child:
    """The service as a subprocess that a test writes requests to; a thread queues its lines."""

    def __init__(self):
        self.proc = subprocess.Popen(
            [str(SERVICE)],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            text=True,
        )
        assert self.proc.stdin and self.proc.stdout  # both are pipes
        self.stdin, self.stdout = self.proc.stdin, self.proc.stdout
        self.lines = queue.Queue()
        threading.Thread(target=self._read, daemon=True).start()

    def _read(self):
        for line in self.stdout:
            self.lines.put(json.loads(line))

    def next(self, timeout=5):
        """The next line the service wrote; None when it wrote nothing for `timeout` seconds."""
        try:
            return self.lines.get(timeout=timeout)
        except queue.Empty:
            return None

    def ask(self, number, method, params=None):
        """Send one request; every line read up to its answer, the answer last."""
        line = {"jsonrpc": "2.0", "id": number, "method": method, "params": params or {}}
        self.stdin.write(json.dumps(line) + "\n")
        self.stdin.flush()
        seen = []
        while not seen or seen[-1].get("id") != number:
            seen.append(self.next())
        return seen


@pytest.fixture
def child():
    service = Child()
    yield service
    service.stdin.close()
    service.proc.wait(timeout=5)
    service.stdout.close()


def test_the_service_answers_the_handshake_and_a_run_with_its_scope_topics(child):
    (answer,) = child.ask(1, "initialize", {"contract": 1, "capabilities": []})
    assert answer["result"] == {"contract": 1, "capabilities": ["tools", "bus"]}
    *_, run = child.ask(2, "graph/run", {"doc": "a.graph.json", "view": "v1", "graph": GRAPH})
    assert run["result"] == {"topics": {"n3": "graph/a.graph.json/n3"}}


def test_a_leased_graph_publishes_f32_windows_until_the_last_lease_is_given_back(child):
    child.ask(1, "initialize", {"contract": 1, "capabilities": []})
    child.ask(2, "graph/run", {"doc": "d", "view": "v1", "graph": GRAPH})
    child.ask(3, "graph/run", {"doc": "d", "view": "v2", "graph": GRAPH})
    first = child.next()
    assert first["method"] == "bus/declare"
    assert first["params"] == {"topic": "graph/d/n3", "type": "array"}
    for _ in range(6):  # six windows: the rate is high enough to see several in a second
        line = child.next()
        assert line["method"] == "bus/publish"
        value = line["params"]["value"]
        assert value["dtype"] == "f32" and value["shape"] == [256]
        assert len(base64.b64decode(value["data"])) == 4 * 256
    child.ask(4, "graph/stop", {"doc": "d", "view": "v1"})
    assert child.next(1)["method"] == "bus/publish"  # one lease is left
    child.ask(5, "graph/stop", {"doc": "d", "view": "v2"})
    while child.next(0.3):  # drain what was in flight; then it must fall quiet
        pass
    assert child.next(0.5) is None


def test_an_unknown_method_is_an_error_answer_that_names_it(child):
    (answer,) = child.ask(1, "graph/nope")
    assert "unknown method graph/nope" in answer["error"]["message"]


@pytest.fixture
async def world(tmp_path):
    """A planted world; the host's plugin folder is a copy of the graph plugin alone."""
    with World(tmp_path) as planted:
        shutil.copytree(
            PLUGINS / "graph",
            planted.root / "plugins" / "graph",
            ignore=shutil.ignore_patterns("tests"),
        )
        (planted.home / "talk.md").write_text("# One\n")
        yield planted


def scope_samples(frame):
    """The 256 samples of a bus frame (docs/PROTOCOL.md: u32 header length, JSON header, bytes)."""
    (length,) = struct.unpack_from("<I", frame)
    header = json.loads(frame[4 : 4 + length])
    assert header["topic"] == "graph/d/n3" and header["dtype"] == "f32"
    assert header["shape"] == [256]
    return struct.unpack("<256f", frame[4 + length :])


async def run_and_read(page):
    """Lease GRAPH, follow its topic on `page`'s socket and return the first window it carries."""
    await page.op(
        op="service_call",
        id="run",
        method="graph/run",
        params={"doc": "d", "view": "v1", "graph": GRAPH},
    )
    result = await page.wait("service_result", id="run", timeout=30)
    assert result["result"] == {"topics": {"n3": "graph/d/n3"}}
    await page.op(op="bus_subscribe", topic="graph/d/n3", mode="latest")
    while True:  # the window is a binary frame; the text events around it are skipped
        message = await page.ws.receive(timeout=15)
        assert message.type != aiohttp.WSMsgType.CLOSED, "the socket closed before a window came"
        if message.type == aiohttp.WSMsgType.BINARY:
            return scope_samples(message.data)


async def test_the_plugin_publishes_its_scope_on_the_hosts_bus_when_run_locally(world):
    async with HostProcess(
        world, str(world.home / "talk.md"), plugins=world.root / "plugins"
    ) as host:
        page = await host.socket()
        samples = await run_and_read(page)
    assert len(samples) == 256 and max(samples) <= 0.5 + 1e-6 and max(samples) > 0.1
