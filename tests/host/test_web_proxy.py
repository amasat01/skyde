"""Tests of the {web} proxy.

They cover declared ports only, own origin per item, token and path handling, streaming and size
caps, websocket pass-through. The host runs as a process; the apps it proxies run in the test.
"""

import asyncio
import io
import json

import aiohttp
import pytest
from aiohttp import web
from aiohttp.test_utils import TestServer
from deckapi import call
from webhelp import web_host

KINDS = ["local", "ssh"]


async def serve_app(handler):
    """A bare TCP app answering with `handler`; `(server, port)`."""
    srv = await asyncio.start_server(handler, "127.0.0.1", 0)
    return srv, srv.sockets[0].getsockname()[1]


async def app_handler(reader, writer):
    """Answer every request with `<request line>|<body>`."""
    head = (await reader.readuntil(b"\r\n\r\n")).decode()
    first = head.split("\r\n")[0]
    lengths = [
        ln.split(":")[1] for ln in head.split("\r\n") if ln.lower().startswith("content-length")
    ]
    n = int(lengths[0]) if lengths else 0
    body = await reader.readexactly(n) if n else b""
    msg = f"{first}|{body.decode()}".encode()
    writer.write(
        b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: %d\r\n" % len(msg)
        + b"Connection: close\r\n\r\n"
        + msg
    )
    await writer.drain()
    writer.close()


@pytest.mark.parametrize("kind", KINDS)
async def test_web_proxy_forwards_with_token_in_path_and_a_sandbox(hosting, kind):
    srv, port = await serve_app(app_handler)
    try:
        box = await web_host(hosting, kind, (port, "w1", False))
        async with aiohttp.ClientSession() as sess:
            ev = await box.open_item("w1", port)  # the proxy has its own origin
            base, tok = ev["origin"], ev["token"]
            r = await sess.get(f"{base}/web/{tok}/w1/dash/x.js?a=1")
            assert r.status == 200 and await r.text() == "GET /dash/x.js?a=1 HTTP/1.1|"
            assert r.headers["Content-Security-Policy"] == (
                "sandbox allow-scripts allow-forms allow-popups"
            )
            post = await sess.post(f"{base}/web/{tok}/w1/api", data=b"payload")
            assert await post.text() == "POST /api HTTP/1.1|payload"
            assert (await sess.get(f"{base}/web/bad/w1/")).status == 403
            evil = await sess.get(f"{base}/web/{tok}/w1/", headers={"Host": "evil.example"})
            assert evil.status == 403
            await box.page.op(op="disconnect")
            await box.page.wait("state", conn="disconnected")
            # closed with the connection
            assert (await sess.get(f"{base}/web/{tok}/w1/")).status == 404
    finally:
        srv.close()
        await srv.wait_closed()


async def test_web_open_needs_a_connection(hosting):
    box = await web_host(hosting, "local", (8000, "w1", False), connected=False)
    ev = await box.open_item("w1", 8000)
    assert ev["ev"] == "error" and "connect first" in ev["msg"]


async def echo_upstream():
    """An app with a websocket echo and a catch-all that names the request."""

    async def echo(request):
        ws = web.WebSocketResponse()
        await ws.prepare(request)
        async for m in ws:
            if m.type == aiohttp.WSMsgType.TEXT:
                await ws.send_str("echo:" + m.data)
            else:
                await ws.send_bytes(m.data[::-1])
        return ws

    async def any_path(request):
        return web.Response(text=f"{request.method} {request.path_qs}", content_type="text/plain")

    app = web.Application()
    app.add_routes(
        [web.get("/ws", echo), web.get("/web/b1/ws", echo), web.route("*", "/{p:.*}", any_path)]
    )
    srv = TestServer(app)
    await srv.start_server()
    return srv


@pytest.mark.parametrize("kind", KINDS)
async def test_websocket_passes_through_and_base_path_apps_use_the_cookie(hosting, kind):
    up = await echo_upstream()
    try:
        box = await web_host(hosting, kind, (up.port, "w1", False), (up.port, "b1", True))
        async with aiohttp.ClientSession(cookie_jar=aiohttp.CookieJar(unsafe=True)) as sess:
            e1 = await box.open_item("w1", up.port)
            eb = await box.open_item("b1", up.port, True)
            base, tok, btok = e1["origin"], e1["token"], eb["token"]
            ws = await sess.ws_connect(f"{base}/web/{tok}/w1/ws?a=1")  # the app sees /ws
            await ws.send_str("hi")
            assert (await ws.receive(timeout=10)).data == "echo:hi"
            await ws.send_bytes(b"abc")
            assert (await ws.receive(timeout=10)).data == b"cba"
            await ws.close()
            assert (await sess.get(f"{base}/web/b1/app.css")).status == 403  # no token, no cookie
            r = await sess.get(
                f"{base}/web/b1/app.css?token={btok}&v=2"
            )  # a base-path item's first
            cookie = r.headers["Set-Cookie"]
            assert r.status == 200 and await r.text() == "GET /web/b1/app.css?v=2"
            assert "skydeweb" in cookie and "HttpOnly" in cookie
            lib = await sess.get(f"{base}/web/b1/lib/x.js")  # asset requests: the cookie alone
            assert await lib.text() == "GET /web/b1/lib/x.js"
            ws = await sess.ws_connect(f"{base}/web/b1/ws")  # base-path websocket, cookie auth
            await ws.send_str("yo")
            assert (await ws.receive(timeout=10)).data == "echo:yo"
            await ws.close()
            assert (await sess.get(f"{base}/web/b2/x?token={btok}")).status == 403  # unknown item
            # a non-base item is only reachable with the token in its path
            assert (await sess.get(f"{base}/web/w1/x?token={tok}")).status == 403
    finally:
        await up.close()


async def recording_upstream(seen, size=200_000):
    """An app that records what reaches it and has a `/big` of `size` bytes and a slow `/sse`."""

    async def any_path(request):
        seen.append(
            {
                "raw": request.raw_path,
                "headers": dict(request.headers),
                "cookies": dict(request.cookies),
            }
        )
        if request.path == "/big":
            resp = web.StreamResponse()
            await resp.prepare(request)
            for _ in range(size // 1000):
                await resp.write(b"x" * 1000)
            return resp
        if request.path == "/sse":
            resp = web.StreamResponse(headers={"Content-Type": "text/event-stream"})
            await resp.prepare(request)
            await resp.write(b"data: one\n\n")
            await asyncio.sleep(3)
            await resp.write(b"data: two\n\n")
            return resp
        r = web.Response(text="ok", content_type="text/plain")
        r.set_cookie("theirs", "1")
        return r

    app = web.Application()
    app.add_routes([web.route("*", "/{p:.*}", any_path)])
    srv = TestServer(app)
    await srv.start_server()
    return srv


@pytest.mark.parametrize("kind", KINDS)
async def test_encoded_question_mark_stays_in_the_path_and_the_main_token_never_reaches_the_app(
    hosting, kind
):
    seen = []
    up = await recording_upstream(seen)
    try:
        box = await web_host(hosting, kind, (up.port, "w1", False), (up.port, "b1", True))
        async with aiohttp.ClientSession(cookie_jar=aiohttp.CookieJar(unsafe=True)) as http:
            ev = await box.open_item("w1", up.port)
            assert ev["ev"] == "web", ev
            await (await http.get(box.proxy_url(ev, "w1", "/a%3Ftoken=x"))).read()
            assert seen[-1]["raw"] == "/a%3Ftoken=x"  # the encoded ? did not become a query string
            evb = await box.open_item("b1", up.port, True)
            assert (await read_reply(http, box.proxy_url(evb, "b1", "/app.css", True))) == 200
            await read_reply(http, box.proxy_url(evb, "b1", "/more.js", True).split("?")[0])
            referer = {"Referer": f"http://127.0.0.1:{box.port}/?token={box.main}"}
            await read_reply(http, box.proxy_url(ev, "w1", "/x"), headers=referer)
            assert box.main not in json.dumps(seen)  # not in a path, query, cookie or header
            jar = list(http.cookie_jar)
            assert all(box.main not in c.value for c in jar)
            assert any(c.key.startswith("skydeweb") for c in jar)
    finally:
        await up.close()


@pytest.mark.parametrize("kind", KINDS)
async def test_proxied_apps_have_their_own_origin_and_item_tokens(hosting, kind):
    up = await recording_upstream([])
    try:
        box = await web_host(hosting, kind, (up.port, "w1", False), (up.port, "w2", False))
        async with aiohttp.ClientSession() as http:
            e1 = await box.open_item("w1", up.port)
            await box.open_item("w2", up.port)
            assert e1.get("origin") and not e1["origin"].endswith(f":{box.port}")  # another port
            assert (await http.get(box.proxy_url(e1, "w1"))).status == 200
            # the main token opens nothing on the proxy origin, and /web/ is gone from the main one
            assert (await http.get(f"{e1['origin']}/web/{box.main}/w1/")).status == 403
            for tok in (box.main, e1["token"]):
                main_route = f"http://127.0.0.1:{box.port}/web/{tok}/w1/"
                assert (await http.get(main_route)).status == 404
            # one item's token opens only that item
            assert (await http.get(f"{e1['origin']}/web/{e1['token']}/w2/")).status == 403
            evil = await http.get(box.proxy_url(e1, "w1"), headers={"Host": "evil.example"})
            assert evil.status == 403
            hosts = await http.get(f"http://127.0.0.1:{box.port}/api/hosts?token={box.main}")
            csp = hosts.headers["Content-Security-Policy"]  # frame-src names the proxy origin only
            assert e1["origin"] in csp and "http://127.0.0.1:*" not in csp
    finally:
        await up.close()


async def test_only_declared_ports_and_never_the_host_port(hosting):
    up = await recording_upstream([])
    try:
        box = await web_host(hosting, "local", (up.port, "w1", False))
        assert (await box.open_item("w1", up.port))["ev"] == "web"
        assert (await box.open_item("w2", up.port + 1))["ev"] == "error"  # not in the open deck
        box.declare((box.port, "w4", False))  # a deck that names the host's own port
        assert (await box.open_item("w4", box.port))["ev"] == "error"
    finally:
        await up.close()


async def test_responses_are_streamed_and_capped(hosting):
    cap = 64 * 1024**2
    up = await recording_upstream([], size=cap + (6 << 20))
    try:
        box = await web_host(hosting, "local", (up.port, "w1", False))
        async with aiohttp.ClientSession(timeout=aiohttp.ClientTimeout(total=120)) as http:
            ev = await box.open_item("w1", up.port)
            try:
                body = await (await http.get(box.proxy_url(ev, "w1", "/big"))).read()
            except aiohttp.ClientError:
                body = b""
            assert len(body) <= cap + 70_000  # cut at the cap, not the full response
            async with http.get(box.proxy_url(ev, "w1", "/sse")) as r:
                first = await asyncio.wait_for(r.content.readline(), 2)  # shows before it ends
            assert first == b"data: one\n"
    finally:
        await up.close()


async def test_an_ssh_web_forward_is_reached_through_the_ssh_connection(hosting):
    seen = []
    up = await recording_upstream(seen)
    try:
        box = await web_host(hosting, "ssh", (up.port, "w1", False))
        async with aiohttp.ClientSession() as http:
            ev = await box.open_item("w1", up.port)
            reply = await http.get(box.proxy_url(ev, "w1"))
            await reply.read()
            assert reply.status == 200 and seen
            # the fake server saw a direct channel to the app
            assert box.world.servers[0].forwards
    finally:
        await up.close()


async def body_size_upstream():
    """An app that answers the size of the body it got."""

    async def any_path(request):
        body = await request.read()
        return web.Response(text=f"{request.method} {len(body)}", content_type="text/plain")

    app = web.Application(client_max_size=64 * 1024**2)
    app.add_routes([web.route("*", "/{p:.*}", any_path)])
    srv = TestServer(app)
    await srv.start_server()
    return srv


async def test_bad_web_paths_are_never_a_500(hosting):
    up = await body_size_upstream()
    try:
        box = await web_host(hosting, "local", (up.port, "w1", False))
        async with aiohttp.ClientSession() as http:
            ev = await box.open_item("w1", up.port)
            # unknown token: 403; no /web/ route at all: 404
            for p, status in (("/web/x", 403), ("/web/", 403), ("/web", 404), ("/web//", 403)):
                assert (await http.get(ev["origin"] + p)).status == status, p
            assert (await http.get(ev["origin"] + "/web/x/y/z")).status == 403
    finally:
        await up.close()


async def read_reply(http, url, **options):
    """GET `url` and read the whole reply, so its connection goes back to the pool; its status.

    A proxied reply is chunked: one left unread may still hold its connection when the session
    closes, which the leak check reports.
    """
    async with http.get(url, **options) as reply:
        await reply.read()
        return reply.status


async def test_a_bad_query_token_never_replaces_the_item_cookie(hosting):
    up = await body_size_upstream()
    try:
        box = await web_host(hosting, "local", (up.port, "b1", True))
        async with aiohttp.ClientSession(cookie_jar=aiohttp.CookieJar(unsafe=True)) as http:
            ev = await box.open_item("b1", up.port, True)
            assert (await read_reply(http, box.proxy_url(ev, "b1", "/a", True))) == 200
            async with http.get(f"{ev['origin']}/web/b1/a?token=bogus") as r:
                await r.read()
            assert "Set-Cookie" not in r.headers  # a wrong token neither opens nor replaces
            assert (await read_reply(http, f"{ev['origin']}/web/b1/b")) == 200  # the cookie works
    finally:
        await up.close()


async def test_own_ports_are_the_listeners_not_what_a_host_header_says(hosting):
    up = await body_size_upstream()
    try:
        box = await web_host(hosting, "local", (up.port, "w1", False))
        async with aiohttp.ClientSession() as http:
            await http.get(
                f"http://127.0.0.1:{box.port}/api/hosts?token={box.main}",
                headers={"Host": f"127.0.0.1:{up.port}"},
            )  # a spoofed Host
            assert (await box.open_item("w1", up.port))["ev"] == "web"  # the app's port is not ours
            ev = await box.open_item("w1", up.port)
            web_port = int(ev["origin"].rsplit(":", 1)[1])
            box.world.plant("talk.md", f"# x\n```{{web}} /\n:port: {web_port}\n```\n")
            assert (await box.open_item("w9", web_port))["ev"] == "error"  # never a target
    finally:
        await up.close()


async def test_large_request_bodies_reach_proxied_apps(hosting):
    up = await body_size_upstream()
    try:
        box = await web_host(hosting, "local", (up.port, "w1", False))
        async with aiohttp.ClientSession() as http:
            ev = await box.open_item("w1", up.port)
            data = io.BytesIO(b"x" * (5 * 1024**2))
            r = await http.post(box.proxy_url(ev, "w1", "/up"), data=data)
            assert r.status == 200 and await r.text() == f"POST {5 * 1024**2}"
    finally:
        await up.close()


async def test_an_undeclared_web_item_says_to_save_the_deck(hosting):
    up = await body_size_upstream()
    try:
        box = await web_host(hosting, "local")  # the saved deck has no {web} item
        ev = await box.open_item("w1", up.port)
        assert ev["ev"] == "error" and "Save the deck to open this web item" in ev["msg"]
        ev = await box.open_item("w2", box.port)  # the host's own port is refused otherwise
        assert ev["ev"] == "error" and "this app's own" in ev["msg"]
    finally:
        await up.close()


async def test_a_web_item_on_the_web_listeners_or_the_share_listeners_port_is_refused(hosting):
    up = await recording_upstream([])
    try:
        box = await web_host(hosting, "local", (up.port, "w1", False))
        web_port = int((await box.open_item("w1", up.port))["origin"].rsplit(":", 1)[1])
        url = f"http://127.0.0.1:{box.port}/api/open?token={box.main}"
        async with aiohttp.ClientSession() as http:
            assert (await call(http, url, "share_start", {"mode": "remote"})).status == 200
        shared = await box.page.wait("share", on=True, timeout=20)
        share_port = int(shared["remote"].split("/")[2].rsplit(":", 1)[1])
        for port in (web_port, share_port):
            box.declare((port, "w5", False))  # a deck that names the listener's port
            answer = await box.open_item("w5", port)
            assert answer["ev"] == "error" and "this app's own" in answer["msg"], port
    finally:
        await up.close()


async def test_a_site_is_shown_with_the_pages_script_on_its_own_item_only(hosting):
    box = await web_host(hosting, "local", (9, "w1", False))  # a site needs no item of the deck
    async with aiohttp.ClientSession() as sess:
        one = await box.web_open(id="s1", site="about:blank", script="first()</script>x")
        two = await box.web_open(id="s2", site="about:blank")
        assert one["ev"] == "web" and two["ev"] == "web"
        got = await sess.get(f"{one['origin']}/web/{one['token']}/s1/")
        assert got.status == 200 and got.headers["Content-Security-Policy"].startswith("sandbox")
        assert "<head><script>first()<\\/script>x</script></head>" in await got.text()
        other = await sess.get(f"{two['origin']}/web/{two['token']}/s2/")
        assert "<script>" not in await other.text()  # the script is that site's, not the origin's
        assert (await sess.get(f"{one['origin']}/web/{one['token']}/s2/")).status == 403


@pytest.mark.parametrize(
    "site", ["ftp://example.org/", "file:///etc/hosts", "file:///no/such/file.html", "nonsense"]
)
async def test_a_site_outside_the_allowed_forms_is_refused(hosting, site):
    box = await web_host(hosting, "local", (9, "w1", False))
    ev = await box.web_open(id="s1", site=site)
    assert ev["ev"] == "error" and "site refused" in ev["msg"]
