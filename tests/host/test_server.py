"""Tests of the host's HTTP and websocket routes.

They cover token and Origin checks, deck get/put, assets, headers, hello and the outbox.
"""

import os
import stat

import aiohttp
import pytest
import pytest_asyncio
from deckapi import get_deck, post_asset, save_deck
from hosthelp import connect

from tests.harness.hostproc import HostProcess


class Routes:
    """A host and a client for its routes; `u(path)` is a URL with the token."""

    def __init__(self, http, host, world):
        """Keep the client, the host and the world."""
        self.http, self.host, self.world = http, host, world
        self.base = f"http://127.0.0.1:{host.port}"

    def u(self, path, **query):
        """`path` of the host with its token and `query`."""
        extra = "".join(f"&{k}={v}" for k, v in query.items())
        return f"{self.base}{path}?token={self.host.token}{extra}"


async def routes_for(hosting, deck="talk.md", text=None, env=None):
    """A `Routes` over a new world whose deck holds `text` (the default deck text if None)."""
    world, _, _, _ = await hosting.start("local", deck=deck, env=env)
    if deck and text is not None:
        world.path(deck).write_bytes(text.encode())
    return Routes(aiohttp.ClientSession(), hosting.last_host, world)


@pytest_asyncio.fixture
async def routes(hosting):
    """A `Routes` on `talk.md`, closed with the test."""
    served = await routes_for(hosting, text="# Hi\n")
    yield served
    await served.http.close()


async def test_token_and_origin_rejected(routes):
    sess, base = routes.http, routes.base
    assert (await sess.get(f"{base}/api/hosts")).status == 403
    assert (await sess.get(f"{base}/api/hosts?token=wrong")).status == 403
    evil = await sess.get(routes.u("/api/hosts"), headers={"Origin": "http://evil.example"})
    assert evil.status == 403
    for url, hdr in (
        (f"{base}/ws", {}),
        (routes.u("/ws"), {"Origin": "http://evil.example"}),
    ):
        with pytest.raises(aiohttp.WSServerHandshakeError) as e:
            await sess.ws_connect(url, headers=hdr)
        assert e.value.status == 403


async def test_hosts_from_the_ssh_config_with_include_and_patterns(routes):
    extra = routes.world.plant(
        "extra.conf", "Host gpu-box # comment\n  HostName 1.2.3.4\nHost *.internal\n"
    )
    config = f"Host alpha beta\nHost *\nInclude {extra}\nHost !skip real\n"
    routes.world.plant(".ssh/config", config)
    r = await routes.http.get(routes.u("/api/hosts"), headers={"Origin": routes.base})
    assert (await r.json()) == {"hosts": ["alpha", "beta", "gpu-box", "real"]}


async def test_an_empty_ssh_config_lists_no_host(routes):
    r = await routes.http.get(routes.u("/api/hosts"))
    assert (await r.json()) == {"hosts": []}


async def test_password_prompt_round_trip_over_websocket(hosting):
    world, page, target, _ = await hosting.start("local")
    alias = world.ssh_alias("x", password="s3cret")
    assert page.events[0]["state"]["conn"] == "disconnected"
    await page.op(op="connect", target={**target, "kind": "ssh", "host": alias})
    prompt = await page.wait("auth_prompt", timeout=30)
    assert prompt["prompts"] == [{"text": "Password:", "echo": False}]
    await page.op(op="auth_reply", id=prompt["id"], answers=["s3cret"])
    await page.wait("state", conn="connected", timeout=40)
    await page.op(op="execute", cell="a", code="6*7")
    out = await page.wait("output", cell="a", type="execute_result", timeout=40)
    assert out["content"]["data"]["text/plain"] == "42"
    await page.op(op="execute", cell="b", code="1")
    await page.op(op="bogus")
    assert (await page.wait("error", op="bogus"))["op"] == "bogus"


async def test_a_disconnect_ends_a_connect_that_waits_for_the_password(hosting):
    world, page, target, _ = await hosting.start("local")
    alias = world.ssh_alias("x", password="s3cret")
    await page.op(op="connect", target={**target, "kind": "ssh", "host": alias})
    first = await page.wait("auth_prompt", timeout=30)
    await page.op(op="disconnect")
    assert (await page.wait("auth_cancel", timeout=10))["id"] == first["id"]
    await page.wait("state", conn="disconnected", timeout=10)
    # the lock is free and the first attempt is over: a new connect asks again, under a new id,
    # and the first prompt's answer reaches nobody
    await page.op(op="connect", target={**target, "kind": "ssh", "host": alias})
    second = await page.wait("auth_prompt", timeout=30)
    assert second["id"] != first["id"]
    await page.op(op="auth_reply", id=first["id"], answers=["s3cret"])
    await page.op(op="auth_reply", id=second["id"], answers=["s3cret"])
    await page.wait("state", conn="connected", timeout=40)


async def test_a_new_connect_replaces_one_that_waits_for_the_password(hosting):
    world, page, target, _ = await hosting.start("local")
    alias = world.ssh_alias("x", password="s3cret")
    ssh = {**target, "kind": "ssh", "host": alias}
    await page.op(op="connect", target=ssh)
    first = await page.wait("auth_prompt", timeout=30)
    # the replaced attempt reports no error (`wait` fails on one): the new connect owns the state
    await page.op(op="connect", target=ssh)
    assert (await page.wait("auth_cancel", timeout=10))["id"] == first["id"]
    second = await page.wait("auth_prompt", timeout=30)
    assert second["id"] != first["id"]
    await page.op(op="auth_reply", id=second["id"], answers=["s3cret"])
    await page.wait("state", conn="connected", timeout=40)


async def test_deck_get_put_and_assets(routes):
    routes.world.plant("pic.png", "").write_bytes(b"\x89PNG")
    s = routes.http
    r = await get_deck(s, routes.u("/api/deck"))
    v = r.pop("version")
    assert isinstance(v, str) and len(v) == 64  # the SHA-256 of the file's bytes
    assert r == {"path": "talk.md", "dir": ".", "text": "# Hi\n", "outputs": {}, "frontmatter": {}}
    body = {"text": "# Bye\n", "outputs": {"c1": [1]}, "version": v}
    assert (await save_deck(s, routes.u("/api/deck"), body=body)).status == 200
    assert routes.world.read("talk.md") == "# Bye\n"
    assert (await get_deck(s, routes.u("/api/deck")))["outputs"] == {"c1": [1]}
    assert (await save_deck(s, routes.u("/api/deck"), body={"text": 3})).status == 400
    assert await (await s.get(routes.u("/files/pic.png"))).read() == b"\x89PNG"
    assert (await s.get(f"{routes.base}/files/pic.png")).status == 403
    assert (await s.get(routes.u("/files/../talk.md.outputs.json"))).status in (403, 404)


async def test_a_host_without_a_deck_has_no_open_document(hosting):
    await hosting.start("local", deck=False)
    host = hosting.last_host
    async with aiohttp.ClientSession() as s:
        reply = await s.get(f"http://127.0.0.1:{host.port}/api/open?token={host.token}")
        assert await reply.json() == {"open": [], "workspace": None, "moved": None}


async def test_deck_version_conflict_crlf_mode_and_symlink(hosting):
    world, _, _, _ = await hosting.start("local", deck=False)
    real = world.path("real")
    real.mkdir()
    (real / "talk.md").write_bytes(b"# A\r\ntext\r\n")
    os.chmod(real / "talk.md", 0o640)
    link = world.path("link.md")
    link.symlink_to(real / "talk.md")
    async with HostProcess(world, link) as host, aiohttp.ClientSession() as s:
        served = Routes(s, host, world)
        r = await get_deck(s, served.u("/api/deck"))
        assert r["text"] == "# A\r\ntext\r\n"  # CRLF is not converted
        body = {"text": "# B\r\n", "outputs": {}, "version": r["version"]}
        ok = await save_deck(s, served.u("/api/deck"), body=body)
        assert ok.status == 200 and (await ok.json())["version"] != r["version"]
        stale = {"text": "# C\n", "outputs": {}, "version": r["version"]}
        reply = await save_deck(s, served.u("/api/deck"), body=stale)
        assert reply.status == 409
        assert await reply.json() == {"error": "plugin slides: changed on disk"}
    assert (real / "talk.md").read_bytes() == b"# B\r\n"  # written through the symlink's target
    assert link.is_symlink()
    assert stat.S_IMODE(os.stat(real / "talk.md").st_mode) == 0o640  # original mode kept
    assert not [f for f in os.listdir(real) if f.endswith(".tmp")]


async def test_deck_corrupt_sidecar_and_large_put(routes):
    routes.world.plant("talk.md.outputs.json", "{broken")
    s = routes.http
    body = await get_deck(s, routes.u("/api/deck"))
    assert body["outputs"] == {} and "warning" in body and body["text"] == "# Hi\n"
    big = {"c": ["x" * (3 * 1024 * 1024)]}  # > the 1 MiB aiohttp default
    put = await save_deck(
        s,
        routes.u("/api/deck"),
        body={"text": "# Big\n", "outputs": big, "version": body["version"]},
    )
    assert put.status == 200
    assert (await get_deck(s, routes.u("/api/deck")))["outputs"] == big


async def test_headers_media_allowlist_and_nonascii_token(routes):
    routes.world.plant("pic.png", "").write_bytes(b"\x89PNG")
    routes.world.plant("secret.env", "x")
    s = routes.http
    r = await s.get(routes.u("/files/pic.png"))
    assert r.status == 200
    assert "frame-ancestors 'none'" in r.headers["Content-Security-Policy"]
    assert r.headers["Referrer-Policy"] == "no-referrer"
    assert (await s.get(routes.u("/files/secret.env"))).status == 404
    assert (await s.get(routes.u("/files/talk.md"))).status == 404
    assert (await s.get(f"{routes.base}/api/open?token=tök")).status == 403
    nothing = await s.get(f"{routes.base}/nothing-here")
    assert "Content-Security-Policy" in nothing.headers  # also on errors


async def test_a_page_that_falls_behind_a_flood_of_events_is_cut_off(hosting):
    """A client whose queue passes 1000 events is closed (and reconnects); the host stays up."""
    _, page, target, _ = await hosting.start("local")
    await connect(page, target)
    code = "for i in range(40000):\n    print('x' * 200)"
    await page.op(op="execute", cell="flood", code=code)
    end = None
    for _ in range(100000):
        message = await page.ws.receive(timeout=60)
        if message.type in (aiohttp.WSMsgType.CLOSE, aiohttp.WSMsgType.CLOSED):
            end = message
            break
    assert end is not None, "the page was never cut off"
    fresh = await hosting.last_host.socket(role="editor")  # the host is still serving pages
    assert fresh.events[0]["ev"] == "hello"


async def test_an_uploaded_asset_is_stored_beside_the_deck(routes):
    s, world = routes.http, routes.world
    r = await post_asset(s, routes.u("/api/asset", name="My%20Chart%20(1).PNG"), data=b"\x89PNG")
    assert r.status == 200 and (await r.json())["path"] == "assets/My-Chart-1.png"
    again = await post_asset(s, routes.u("/api/asset", name="My%20Chart%20(1).PNG"), data=b"x")
    assert (await again.json())["path"] == "assets/My-Chart-1-1.png"  # never overwrites
    assert world.path("assets/My-Chart-1.png").read_bytes() == b"\x89PNG"
    assert await (await s.get(routes.u("/files/assets/My-Chart-1.png"))).read() == b"\x89PNG"
    assert (await post_asset(s, routes.u("/api/asset", name="evil.py"), data=b"x")).status == 400
    escape = await post_asset(s, routes.u("/api/asset", name="../../escape.png"), data=b"x")
    assert (await escape.json())["path"] == "assets/escape.png"
    assert not (world.home.parent / "escape.png").exists()
    no_token = await post_asset(s, f"{routes.base}/api/asset?name=a.png", data=b"x")
    assert no_token.status == 403


async def test_execute_without_kernel_ends_the_cell(hosted):
    _, page, _ = await hosted("local")
    await page.op(op="execute", cell="c1", code="1+1")
    assert (await page.wait("error", op="execute"))["op"] == "execute"
    done = await page.wait("done", cell="c1")
    assert done == {"ev": "done", "cell": "c1", "status": "error", "count": None, "ms": 0}


async def test_media_route_guard_and_hello_media(routes):
    media = routes.world.path(".cache/skyde/media/demo")
    media.mkdir(parents=True)
    (media / "fig.png").write_bytes(b"png!")
    (media / "notes.txt").write_text("secret")
    routes.world.plant(".cache/skyde/outside.png", "no")
    s, base = routes.http, routes.base
    r = await s.get(routes.u("/media/demo/fig.png", v=1))
    assert r.status == 200 and await r.read() == b"png!"
    assert "Content-Security-Policy" in r.headers
    assert (await s.get(f"{base}/media/demo/fig.png")).status == 403
    assert (await s.get(f"{base}/media/demo/fig.png?token=bad")).status == 403
    foreign = await s.get(
        routes.u("/media/demo/fig.png"), headers={"Origin": "http://evil.example"}
    )
    assert foreign.status == 403
    for path in (
        "demo/notes.txt",
        "demo/missing.png",
        "demo/..%2F..%2Foutside.png",
        "../outside.png",
        "demo/%2e%2e%2foutside.png",
        "a%20b/fig.png",
    ):
        assert (await s.get(routes.u(f"/media/{path}"))).status == 404, path
    page = await routes.host.socket(role="editor")
    assert page.events[0]["media"] == []  # nothing pulled yet in this host
