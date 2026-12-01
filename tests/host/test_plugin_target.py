"""Placement `target`: a service half runs on the connected host once the user trusts it."""

import os
import struct

import pytest_asyncio
from hosthelp import connect, post
from pluginhelp import plugins_folder

from tests.harness.hostproc import HostProcess


def target(manifest):
    """Edit for `plugins_folder`: the echo service runs on the target."""
    manifest["service"]["placement"] = "target"


class Remote:
    """A host on a workspace with the echo plugin as a target service, connected over ssh."""

    def __init__(self, hosting, world, page, target, folder, plugins):
        """Keep the host, the world, the page, the ssh target, the workspace and plugins folders."""
        self.host, self.world, self.page = hosting.last_host, world, page
        self.target, self.folder, self.plugins = target, folder, plugins

    async def call(self, method="echo/ping", params=None):
        """A `service_call` and its `service_result` event."""
        await self.page.op(op="service_call", id=method, method=method, params=params or {})
        event = await self.page.wait("service_result", id=method, timeout=30)
        self.page.events.remove(event)
        return event

    async def trust(self):
        """The user's answer to the trust prompt for the echo plugin."""
        status, reply = await post(self.host, "/api/plugins/trust", plugin="echo")
        assert status == 200, reply

    def copies(self):
        """The folders the host holds copies of the service in."""
        copies = self.world.path(".skyde/plugins/echo")
        return sorted(os.listdir(copies)) if copies.is_dir() else []


@pytest_asyncio.fixture
async def remote(hosting, tmp_path):
    """A `Remote`: the ssh host is a fake server whose home is the world's home."""
    plugins = plugins_folder(tmp_path, target)
    world, page, tg, folder = await hosting.start("ssh", workspace=True, plugins=plugins)
    await connect(page, tg)
    return Remote(hosting, world, page, tg, folder, plugins)


async def test_an_untrusted_target_service_is_not_copied_or_started(remote):
    asked = await remote.call()
    assert "plugin echo: its service would run code" in asked["error"]
    assert asked["untrusted"] == {
        "plugin": "echo",
        "name": "Echo",
        "version": "1",
        "command": "python service.py",
    }
    assert remote.copies() == []  # nothing was sent to the host


async def test_a_trusted_target_service_runs_from_a_copy_in_the_hosts_home(remote):
    await remote.trust()
    assert (await remote.call("echo/ping", {"a": 1}))["result"] == {"pong": {"a": 1}}
    (copy,) = remote.copies()
    folder = remote.world.path(f".skyde/plugins/echo/{copy}")
    assert (folder / "service.py").is_file() and (folder / ".complete").is_file()
    await remote.host.stop()
    # a new host starts the service again from the same copy
    async with HostProcess(remote.world, remote.folder, remote.plugins) as again:
        page = await again.socket(role="editor")
        await connect(page, remote.target)
        await page.op(op="service_call", id="again", method="echo/ping", params={})
        assert (await page.wait("service_result", id="again", timeout=30))["result"] == {"pong": {}}
    assert remote.copies() == [copy]


async def test_a_target_service_publishes_on_the_bus_and_the_page_receives_it(remote):
    """What a half on the SSH host publishes (a scope's samples, say) reaches the page."""
    await remote.trust()
    await remote.page.op(op="bus_subscribe", topic="echo/wave", mode="latest")
    assert (await remote.call("echo/wave"))["result"] == {}
    while not remote.page.frames:
        try:
            await remote.page.wait("nothing-ever", timeout=0.2)
        except AssertionError:
            pass
    assert remote.page.frames[0].endswith(struct.pack("<4f", 0, 1, 2, 3))


async def test_a_changed_service_folder_asks_for_trust_again(remote):
    await remote.trust()
    service = os.path.join(remote.plugins, "echo", "service", "service.py")
    with open(service, "a", encoding="utf-8") as f:
        f.write("\n# edited after the grant\n")
    assert "untrusted" in await remote.call()


async def test_the_trust_belongs_to_the_workspace(remote):
    await remote.trust()
    status, _ = await post(remote.host, "/api/workspace", path=str(remote.world.path("other")))
    assert status == 200  # another workspace is open now
    assert "untrusted" in await remote.call()


async def test_a_call_to_a_target_service_that_crashes_is_answered_with_the_crash(remote):
    await remote.trust()
    for ident, method in (("crash", "echo/crash"), ("after", "echo/ping")):
        await remote.page.op(op="service_call", id=ident, method=method, params={"a": 2})
    # both calls are answered, in either order: by the crash or, for the second, by the service
    answers = {}
    while len(answers) < 2:
        event = await remote.page.wait("service_result", timeout=30)
        answers[event["id"]] = event
    assert "exited with code 3; stderr:\nboom" in answers["crash"]["error"]
    # a later call starts the service again
    await remote.page.op(op="service_call", id="later", method="echo/ping", params={"a": 3})
    later = await remote.page.wait("service_result", id="later", timeout=30)
    assert later["result"] == {"pong": {"a": 3}}
