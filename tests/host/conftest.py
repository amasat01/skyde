"""Fixtures of the host tests.

They start host processes in planted worlds (`hosting`, `hosted`, `workspace_hosted`) and check
that no test leaks a client connection.
"""

import gc
import os
import sys
from contextlib import AsyncExitStack

import aiohttp
import pytest
import pytest_asyncio
from aiohttp import client_ws
from hosthelp import post


class Hosting:
    """Starts hosts over planted worlds and stops everything it started at the end of a test."""

    def __init__(self, tmp_path):
        """Keep the worlds under `tmp_path`."""
        self.tmp_path, self.stack, self.count = tmp_path, AsyncExitStack(), 0
        self.last_host = None

    async def start(self, kind, workspace=False, plugins=None, deck=True, env=None):
        """A host on a new world; returns `(world, page socket, target, workspace folder)`.

        `kind` is the target kind the page will use. With `workspace`, the host opens a new
        workspace in the world's `talk` folder (the folder is None otherwise). The deck of a host
        without a workspace is `deck.md` in the world's home, or none with `deck=False`;
        a string `deck` is the deck's path in the home. `env`
        replaces variables of the environment the host (and its ssh server) runs in; the last
        host started is kept in `last_host`.
        """
        from tests.harness.hostproc import HostProcess
        from tests.harness.world import World

        world = World(self.tmp_path / f"world-{self.count}")
        self.count += 1
        self.stack.callback(world.close)
        # the world's own cleanup needs the PATH it was planted with
        self.stack.callback(world.env.update, dict(world.env))
        world.env.update(env or {})
        folder = None
        if workspace or not deck:
            host = await self.stack.enter_async_context(HostProcess(world, None, plugins))
        if workspace:
            folder = os.path.realpath(world.path("talk"))
            status, reply = await post(host, "/api/workspace", path=folder)
            assert status == 200, reply
        elif deck:
            deck_path = world.plant("deck.md" if deck is True else deck, "---\n---\n")
            host = await self.stack.enter_async_context(HostProcess(world, deck_path, plugins))
        self.last_host = host
        page = await host.socket(role="editor")
        name = world.ssh_alias("target") if kind == "ssh" else "local"
        target = {"kind": kind, "host": name, "python": sys.executable, "session": "s1"}
        return world, page, target, folder


@pytest_asyncio.fixture
async def hosting(tmp_path):
    """The `Hosting` of this test."""
    hosting = Hosting(tmp_path)
    yield hosting
    await hosting.stack.aclose()


@pytest_asyncio.fixture
async def hosted(hosting):
    """Factory `(kind) -> (world, page socket, target)` of a host on a plain deck."""

    async def build(kind):
        return (await hosting.start(kind))[:3]

    return build


@pytest_asyncio.fixture
async def workspace_hosted(hosting):
    """Factory `(kind, env)` of a host on a new workspace: (world, page, target, folder)."""

    async def build(kind="local", env=None):
        return await hosting.start(kind, workspace=True, env=env)

    return build


@pytest.hookimpl(wrapper=True)
def pytest_runtest_makereport(item, call):
    """Keep each phase's report on the item so a fixture can tell whether the test body passed."""
    report = yield
    setattr(item, f"rep_{call.when}", report)
    return report


@pytest_asyncio.fixture(autouse=True)
async def no_leaked_client_connections(request, monkeypatch):
    """A test closes every aiohttp ClientSession and client WebSocket it opens.

    It uses a `with`/`finally`, or the `client_session` helper. A leak FAILS the leaking test, by
    name; closing it here only keeps the leak from also failing some later test through the GC.
    """
    sessions, sockets = [], []
    session_init, ws_init = (
        aiohttp.ClientSession.__init__,
        client_ws.ClientWebSocketResponse.__init__,
    )

    def track_session(self, *a, **kw):
        session_init(self, *a, **kw)
        sessions.append(self)

    def track_socket(self, *a, **kw):
        ws_init(self, *a, **kw)
        sockets.append(self)

    monkeypatch.setattr(aiohttp.ClientSession, "__init__", track_session)
    monkeypatch.setattr(client_ws.ClientWebSocketResponse, "__init__", track_socket)
    yield
    leaked = [
        f"ClientSession at {s._source_traceback or 'unknown'}" for s in sessions if not s.closed
    ]
    leaked += [f"client WebSocket {w!r}" for w in sockets if not w.closed]
    for w in sockets:
        if not w.closed:
            await w.close()
    for s in sessions:
        if not s.closed:
            await s.close()
    passed = getattr(request.node, "rep_call", None) is not None and request.node.rep_call.passed
    assert not (leaked and passed), (
        f"the test left {len(leaked)} client connection(s) open: {leaked[:3]}"
    )


@pytest.fixture(autouse=True)
def collect_garbage_after_each_test():
    """Collect garbage as each test ends, so a resource it leaked warns in that test.

    Warnings are errors here; without this, a transport a test drops is finalised whenever the
    collector next runs and fails whichever later test happens to be running.
    """
    yield
    gc.collect()
