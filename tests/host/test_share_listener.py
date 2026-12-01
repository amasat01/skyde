"""Tests of the share listener, driven through the slides service's share calls.

They cover TLS and fingerprint, role tokens, connection and rate caps, view-only audience and the
routes the listener serves. The host runs as a process and binds the listener to 127.0.0.1.
"""

import asyncio
import hashlib
import json
import os

import aiohttp
import pytest
import pytest_asyncio
from deckapi import call

CLOSE_TOO_BIG = 1009  # a message over 1 KB on an open socket
CLOSE_REFUSED = 4403  # a token the listener does not know (or one too long to be one)
CLOSE_FULL = 4429  # too many sockets of a role
HTML = (  # a slide the service keeps as it is
    '<div class="slide" data-layout="default"><h1 class="t">Title</h1><p>ok <b>bold</b></p>'
    '<pre class="static">print(1)</pre></div>'
)


def parts(url):
    """Split a share URL into (host, path, fragment)."""
    host, rest = url[len("https://") :].split("/", 1)
    return host, rest.split("#")[0], rest.split("#")[1]


class Client:
    """A client session plus the websockets opened through it; closing it closes both."""

    def __init__(self):
        """Open a client session that remembers the sockets made through it."""
        self.session, self.sockets = aiohttp.ClientSession(), []

    def __getattr__(self, name):
        """Forward everything else to the wrapped aiohttp session."""
        return getattr(self.session, name)

    async def close(self):
        """Close the remembered sockets, then the session."""
        for w in self.sockets:
            await w.close()
        await self.session.close()


class Share:
    """A host on a plain deck, its page, and the share the slides service starts on it."""

    def __init__(self, host, world, page):
        """Keep the host, the world and the page; `info` is the current `share` event."""
        self.host, self.world, self.page = host, world, page
        self.info, self.clients = None, []

    def url(self):
        """The host's deck route with its token, as `deckapi.call` wants it."""
        return f"http://127.0.0.1:{self.host.port}/api/open?token={self.host.token}"

    async def api(self, method, **params):
        """A slides service call; the response."""
        async with aiohttp.ClientSession() as http:
            reply = await call(http, self.url(), method, params)
            assert reply.status == 200, await reply.text()
            return await reply.json()

    async def start(self, mode):
        """Start sharing in `mode`; the `share` event that announces it."""
        mark = len(self.page.events)
        await self.api("share_start", mode=mode)
        deadline = asyncio.get_running_loop().time() + 20
        while asyncio.get_running_loop().time() < deadline:
            for e in self.page.events[mark:]:
                if e["ev"] == "share" and e.get("on"):
                    self.info = e
                    return e
            try:
                await self.page.wait("nothing-ever", timeout=0.1)
            except AssertionError:
                pass
        raise AssertionError("no share event")

    def tls(self):
        """The SSL setting that pins the listener's self-signed certificate by its fingerprint."""
        return aiohttp.Fingerprint(bytes.fromhex(self.info["fp"].replace(":", "")))

    async def open(self, role, token=None):
        """Open a `(client, websocket)` pair on the listener for `role`, the token already sent."""
        host, _, tok = parts(self.info[role])
        client = Client()
        self.clients.append(client)
        w = await client.ws_connect(f"wss://{host}/ws", ssl=self.tls())
        client.sockets.append(w)
        await w.send_json({"token": token or tok})
        return client, w

    async def push(self, **slide):
        """Feed the visible slide through the service."""
        await self.api("share_state", **{"i": 0, "n": 1, "html": HTML, **slide})

    async def nav(self, count, timeout=10):
        """The commands of the next `count` `remote_nav` events."""
        return [(await self.page.wait("remote_nav", timeout=timeout))["cmd"] for _ in range(count)]


async def recv(w, t=5):
    """The next JSON message of websocket `w`, waiting at most `t` seconds."""
    return json.loads((await asyncio.wait_for(w.receive(), t)).data)


@pytest_asyncio.fixture
async def share(hosting):
    """A `Share` on a host with a plain deck; the share and its sockets end with the test."""
    world, page, _, _ = await hosting.start("local")
    shared = Share(hosting.last_host, world, page)
    yield shared
    for client in shared.clients:
        await client.close()


async def test_start_stop_links_and_scoped_tokens(share):
    info = await share.start("both")
    assert info["on"] and info["fp"] and info["to"]
    assert info["remote"].startswith("https://127.0.0.1:") and "/r#" in info["remote"]
    assert "/v#" in info["audience"]
    assert parts(info["remote"])[2] != parts(info["audience"])[2] and "tok" not in info["remote"]
    keys = [
        os.path.join(d, "share.key")
        for d, _, names in os.walk(share.world.home)
        if "share.key" in names
    ]
    assert keys and all(os.stat(k).st_mode & 0o777 == 0o600 for k in keys)
    await share.api("share_stop")
    assert (await share.page.wait("share", on=False))["to"] == info["to"]


async def test_one_link_per_show_roles_follow_the_mode(share):
    remote = await share.start("remote")
    assert remote["remote"] and remote["audience"] is None
    audience = await share.start("audience")
    assert audience["audience"] and audience["remote"] is None


async def test_payload_roles_notes_only_to_remote(share):
    await share.start("both")
    await share.push(i=1, n=3, notes="private notes", title="T", vars="")
    _, remote = await share.open("remote")
    _, aud = await share.open("audience")
    r, a = await recv(remote), await recv(aud)
    assert r["notes"] == "private notes" and "notes" not in a
    assert r["html"] == a["html"] and "bold" in r["html"] and r["i"] == 1 and r["n"] == 3


async def test_wrong_scope_and_bad_tokens_are_refused_and_audience_cannot_navigate(share):
    await share.start("both")
    for token in ("nope", "x" * 3000):
        _, w = await share.open("remote", token=token)
        await w.receive()
        assert w.close_code == CLOSE_REFUSED
    _, aud = await share.open("audience")
    await aud.send_json({"cmd": "next"})
    _, rem = await share.open("remote")  # sentinel: its command comes after the audience's
    await rem.send_json({"cmd": "goto", "n": 2})
    assert await share.nav(1) == ["goto 2"]  # the audience's `next` never arrived


async def test_revoke_closes_that_role_and_blocks_new_pairings(share):
    await share.start("both")
    _, w = await share.open("remote")
    await share.api("share_revoke", role="remote")
    await w.receive()
    assert w.close_code == CLOSE_REFUSED
    assert (await share.page.wait("share"))["remote"] is None
    _, w2 = await share.open("audience")
    await share.push()
    assert (await recv(w2))["i"] == 0  # the audience link lives on


async def test_inbound_commands_are_limited_to_next_prev_goto(share):
    await share.start("remote")
    _, w = await share.open("remote")
    for m in (
        {"cmd": "rm -rf"},
        {"cmd": "goto", "n": -1},
        {"cmd": "goto", "n": 99999},
        {"cmd": "goto", "n": True},
        {"cmd": "goto", "n": "3"},
        {"op": "execute", "code": "1"},
        ["next"],
        {"cmd": "next\ngoto 1"},
    ):
        await w.send_json(m)
    await w.send_json({"cmd": "goto", "n": 3})  # the valid commands are the ordering sentinel
    await w.send_json({"cmd": "prev"})
    assert await share.nav(2) == ["goto 3", "prev"]
    for _ in range(30):
        await w.send_json({"cmd": "next"})
    await w.send_str("x" * 2000)  # processed after the flood: the close ends this socket
    while (await w.receive()).type == aiohttp.WSMsgType.TEXT:  # the flood's refusals come first
        pass
    assert w.close_code == CLOSE_TOO_BIG  # message size cap
    _, w2 = await share.open("remote")  # reaches the host after everything the first one wrote
    await w2.send_json({"cmd": "goto", "n": 9})
    await share.page.wait("remote_nav", cmd="goto 9", timeout=10)
    nexts = [e for e in share.page.events if e["ev"] == "remote_nav" and e["cmd"] == "next"]
    assert len(nexts) <= 8  # a flood is cut


async def test_connection_cap_per_role(share):
    await share.start("remote")
    await share.push()
    for _ in range(3):
        _, w = await share.open("remote")
        await recv(w)  # a socket is sent the latest slide once the listener has registered it
    _, w = await share.open("remote")
    await w.receive()
    assert w.close_code == CLOSE_FULL


async def test_https_handshake_fingerprint_and_only_the_listed_routes(share):
    info = await share.start("both")
    host, _, _ = parts(info["remote"])
    ctx = share.tls()
    async with aiohttp.ClientSession() as http:
        # the pages, their script and style, and the colour code they share with the editor
        for path in (
            "/r",
            "/v",
            "/share.js",
            "/share.css",
            "/look.js",
            "/colour.js",
            "/vendor/material-colors.js",
        ):
            async with http.get(f"https://{host}{path}", ssl=ctx) as r:
                assert r.status == 200, path
                assert "script-src 'self'" in r.headers["Content-Security-Policy"], path
                assert r.headers["Cache-Control"] == "no-store", path
        for path in (
            "/",
            "/api/deck",
            "/ws/x",
            "/files/a.png",
            "/theme/x",
            "/static/",
            "/share.py",
            "/../native/Cargo.toml",
            "/main.js",  # other files of the editor are not served
            "/theme.js",
            "/chrome.css",
            "/vendor/xterm.js",
        ):
            async with http.get(f"https://{host}{path}", ssl=ctx) as r:
                assert r.status == 404, path
        async with http.get(f"https://{host}/ws", ssl=ctx) as r:
            assert r.status in (400, 426)  # not a websocket upgrade
        with pytest.raises(aiohttp.ClientError):
            async with http.get(f"http://{host}/r") as r:
                await r.read()  # plain http is not served
    h, p = host.split(":")
    import ssl as ssl_module

    context = ssl_module.create_default_context()
    context.check_hostname, context.verify_mode = False, ssl_module.CERT_NONE
    _, wr = await asyncio.open_connection(h, int(p), ssl=context, server_hostname=h)
    der = wr.get_extra_info("ssl_object").getpeercert(binary_form=True)
    wr.close()
    assert hashlib.sha256(der).hexdigest().upper() == info["fp"].replace(":", "")


async def test_per_ip_rate_limit(share):
    info = await share.start("remote")
    host, _, _ = parts(info["remote"])
    codes = []
    async with aiohttp.ClientSession() as http:
        for _ in range(120):
            async with http.get(f"https://{host}/share.css", ssl=share.tls()) as r:
                codes.append(r.status)
    assert 429 in codes and codes[0] == 200


async def test_cert_is_kept_and_reused_for_the_same_address(share):
    fp = (await share.start("remote"))["fp"]
    assert (await share.start("remote"))["fp"] == fp


async def test_host_header_must_be_the_listener_address(share):
    info = await share.start("both")
    host, path, _ = parts(info["audience"])
    async with aiohttp.ClientSession() as http:
        assert (await http.get(f"https://{host}/{path}", ssl=share.tls())).status == 200
        evil = await http.get(
            f"https://{host}/{path}", ssl=share.tls(), headers={"Host": "evil.example"}
        )
        assert evil.status == 421  # misdirected request


async def silent_sockets(share, count, kept):
    """Open `count` sockets that send no token; how many past the first `kept` got closed."""
    host, _, _ = parts(share.info["audience"])
    http = aiohttp.ClientSession()
    socks = []
    try:
        for _ in range(count):
            socks.append(await http.ws_connect(f"wss://{host}/ws", ssl=share.tls()))
        closed = 0
        for w in socks[kept:]:
            m = await asyncio.wait_for(w.receive(), 2)  # over the cap: closed at once
            closed += m.type in (
                aiohttp.WSMsgType.CLOSE,
                aiohttp.WSMsgType.CLOSED,
                aiohttp.WSMsgType.CLOSING,
            )
        return closed
    finally:
        for w in socks:  # a websocket is not closed by closing its session
            await w.close()
        await http.close()


async def test_unauthenticated_sockets_are_capped_not_held(share):
    await share.start("both")
    assert await silent_sockets(share, 48, 8) == 40  # one address: 8 slots


async def test_one_address_cannot_use_up_all_pre_auth_slots(share):
    await share.start("both")
    assert await silent_sockets(share, 10, 8) == 2  # the per-address cap, not the global one


@pytest.mark.parametrize("delay", [0, 0, 0, 0.001, 0.001, 0.01, 0.01, 0.05])
async def test_a_revoked_socket_always_gets_4403(share, delay):
    # the close frame is written by the socket's own task before it returns
    await share.start("remote")
    _, w = await share.open("remote")
    if delay:
        await asyncio.sleep(delay)
    await share.api("share_revoke", role="remote")
    await asyncio.wait_for(w.receive(), 10)
    assert w.close_code == CLOSE_REFUSED


async def test_refused_commands_are_answered_by_name(share):
    await share.start("both")

    async def refusals(w, n):
        out = []
        while len(out) < n:
            m = json.loads((await asyncio.wait_for(w.receive(), 5)).data)
            if "refused" in m:
                out.append(m["refused"])
        return out

    _, aud = await share.open("audience")
    _, rem = await share.open("remote")
    await aud.send_json({"cmd": "next"})
    assert await refusals(aud, 1) == ["view-only"]
    for _ in range(12):  # over the 8-per-2-s burst
        await rem.send_json({"cmd": "next"})
    assert await refusals(rem, 1) == ["rate limit"]
