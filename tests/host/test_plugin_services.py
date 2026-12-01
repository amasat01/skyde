"""Service halves: handshake, refused contract, crash and restart, shutdown, bus traffic."""

import itertools
import struct
import subprocess

import aiohttp
import pytest_asyncio
from pluginhelp import plugins_folder

_ids = itertools.count(1)


class Echo:
    """A host with the echo plugin and a page socket; calls its service half over the wire."""

    def __init__(self, hosting, page):
        """Keep the host and the page."""
        self.host, self.page = hosting.last_host, page

    async def call(self, method, params=None):
        """A `service_call` and its `service_result` event."""
        ident = f"r{next(_ids)}"
        await self.page.op(op="service_call", id=ident, method=method, params=params or {})
        return await self.page.wait("service_result", id=ident, timeout=20)

    async def mcp(self, tool, arguments):
        """A `tools/call` of the plugin's tool over the host's agent endpoint."""
        body = {
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": {"name": tool, "arguments": arguments},
        }
        route = f"http://127.0.0.1:{self.host.port}/mcp?token={self.host.token}"
        async with aiohttp.ClientSession() as http:
            reply = await http.post(route, json=body)
            return await reply.json()

    def children(self):
        """The pids of the processes the host started (its service halves)."""
        done = subprocess.run(["pgrep", "-P", str(self.host.pid)], capture_output=True, text=True)
        return set(done.stdout.split())


@pytest_asyncio.fixture
async def start(hosting, tmp_path):
    """Factory `(edit)` of an `Echo` over a copy of the echo plugin; `edit` changes its manifest."""

    async def build(edit=None):
        folder = plugins_folder(tmp_path / f"p{next(_ids)}", edit)
        _, page, _, _ = await hosting.start("local", plugins=folder)
        return Echo(hosting, page)

    return build


async def test_the_handshake_starts_the_service_on_first_need_and_answers_calls(start):
    echo = await start()
    assert echo.children() == set()  # nothing runs until a call needs it
    assert (await echo.call("echo/ping", {"a": 1}))["result"] == {"pong": {"a": 1}}
    assert len(echo.children()) == 1


async def test_a_call_id_is_answered_as_the_page_gave_it(start):
    echo = await start()
    # the page numbers its calls (frontend/plugins.js), so a number must come back as that number
    await echo.page.op(op="service_call", id=7, method="echo/ping", params={})
    answer = await echo.page.wait("service_result", id=7, timeout=20)
    assert answer["id"] == 7 and answer["result"] == {"pong": {}}


async def test_a_service_of_another_contract_major_is_refused_by_name(start):
    def other(manifest):
        manifest["service"]["command"] += ["--contract", "2"]

    echo = await start(other)
    refusal = await echo.call("echo/ping")
    assert "plugin echo: its service speaks contract 2" in refusal["error"]
    assert echo.children() == set()


async def test_a_crash_marks_failed_with_exit_code_and_stderr_and_the_next_call_restarts(start):
    echo = await start()
    await echo.call("echo/ping")
    (first,) = echo.children()
    crashed = await echo.call("echo/crash")
    assert "exited with code 3; stderr:\nboom" in crashed["error"]
    assert (await echo.call("echo/ping", {"again": True}))["result"] == {"pong": {"again": True}}
    assert echo.children() and first not in echo.children()


async def test_the_share_ends_when_the_service_that_started_it_ends(start):
    """A share is owned by the service half that started it: the half's crash ends the share."""
    echo = await start()
    share = {"method": "host/share_start", "params": {"mode": "remote"}}
    assert (await echo.call("echo/host", share)).get("result") == {}
    # the host announces the share before it answers the request
    (started,) = [e for e in echo.page.events if e["ev"] == "share" and e.get("on")]
    crashed = await echo.call("echo/crash")
    assert "exited with code 3" in crashed["error"]
    # the end may reach the page before or after the crash's answer
    seen = [e for e in echo.page.events if e["ev"] == "share" and e.get("on") is False]
    ended = seen[0] if seen else await echo.page.wait("share", on=False, timeout=10)
    assert ended["to"] == started["to"] == "echo"


async def test_a_call_made_while_the_service_crashes_is_always_answered(start):
    echo = await start()
    await echo.call("echo/ping")
    for ident, method in (("crash", "echo/crash"), ("other", "echo/ping")):
        await echo.page.op(op="service_call", id=ident, method=method, params={})
    # USER 2026-11-24: all findings fixed: a call is never left waiting, whichever of the two
    # reaches the service first (the ping is answered by it, or by the crash's error)
    crashed = await echo.page.wait("service_result", id="crash", timeout=20)
    assert "exited with code 3; stderr:\nboom" in crashed["error"]
    seen = [e for e in echo.page.events if e["ev"] == "service_result" and e["id"] == "other"]
    other = seen[0] if seen else await echo.page.wait("service_result", id="other", timeout=20)
    assert other.get("result") == {"pong": {}} or "exited with code 3" in other["error"]


async def test_stopping_the_host_ends_the_service_process(start):
    echo = await start()
    await echo.call("echo/ping")
    (pid,) = echo.children()
    await echo.host.stop()
    gone = subprocess.run(["ps", "-p", pid], capture_output=True)
    assert gone.returncode != 0


async def test_a_service_that_ignores_shutdown_is_terminated_before_it_is_killed(start, tmp_path):
    echo = await start()
    marker = tmp_path / "cleaned-up"
    await echo.call("echo/stubborn", {"marker": str(marker)})
    await echo.host.stop()
    # the plugin contract: terminate 2 s after `shutdown`, kill 2 s later; SIGTERM lets it clean up
    assert marker.read_text() == "terminated"


async def test_an_error_answer_names_the_plugin(start):
    echo = await start()
    assert "plugin echo: unknown method echo/nope" in (await echo.call("echo/nope"))["error"]


async def test_a_plugin_without_a_service_half_has_no_service(start):
    echo = await start(lambda m: m.update(tools=[]) or m.pop("service"))
    assert "plugin 'echo' has no service half" in (await echo.call("echo/ping"))["error"]
    assert "plugin 'nope' has no service half" in (await echo.call("nope/ping"))["error"]


async def test_target_placement_without_a_connected_host_is_refused_by_name(start):
    def target(manifest):
        manifest["service"]["placement"] = "target"

    echo = await start(target)
    refusal = await echo.call("echo/ping")
    assert "plugin echo: placement target needs a connected host" in refusal["error"]


async def test_service_notifications_declare_and_publish_on_the_bus_as_that_plugin(start):
    echo = await start()
    await echo.call("echo/ping")
    await echo.mcp("echo_say", {"text": "hi"})
    await echo.page.op(op="bus_subscribe", topic="echo/count", mode="latest")
    count = await echo.page.wait("bus", topic="echo/count")
    assert count["value"] == 1
    await echo.page.op(op="bus_overview")
    topics = {t["topic"]: t for t in (await echo.page.wait("bus_overview"))["topics"]}
    assert (topics["echo/count"]["type"], topics["echo/count"]["writer"]) == ("scalar", "echo")
    await echo.page.op(op="bus_subscribe", topic="echo/wave", mode="latest")
    await echo.call("echo/wave")
    while not echo.page.frames:
        try:
            await echo.page.wait("nothing-ever", timeout=0.2)
        except AssertionError:
            pass
    assert echo.page.frames[0].endswith(struct.pack("<4f", 0, 1, 2, 3))


async def test_a_service_subscription_is_answered_with_bus_message_notifications(start):
    echo = await start()
    await echo.call("echo/follow", {"topic": "echo/count", "mode": "latest"})
    await echo.mcp("echo_say", {"text": "hi"})
    for _ in range(100):
        got = (await echo.call("echo/seen"))["result"]
        if got:
            break
    assert got[0]["topic"] == "echo/count" and got[0]["value"] == 1 and got[0]["seq"] == 1


async def test_a_call_is_given_the_timeout_the_manifest_declares_for_its_method(start):
    echo = await start(lambda m: m["service"].update(timeouts={"echo/sleep": 0.3}))
    assert (await echo.call("echo/sleep", {"seconds": 0}))["result"] == {}
    slow = await echo.call("echo/sleep", {"seconds": 5})
    assert "echo/sleep was not answered within 0.3 s" in slow["error"]
