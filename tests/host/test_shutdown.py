"""Stopping the host never waits on clients that stay connected.

The host closes open pages and proxied {web} requests. A graceful stop that waited for every
request still in progress would take 60 s: a page's WebSocket, a proxied app's WebSocket and a
proxied stream (SSE) are requests that only end when someone closes them.
"""

import asyncio
import os
import signal
import time

import aiohttp
import pytest
from aiohttp import web
from aiohttp.test_utils import TestServer
from hosthelp import connect
from webhelp import web_host

# The harness kills a host that has not stopped after this many seconds, so a slower stop would
# hide itself behind the kill: the tests below require much less.
STOP_BUDGET = 4.0


async def endless_app():
    """A host app with a WebSocket echo and a stream that sends one chunk and then stays silent.

    The stream never ends.
    """

    async def echo(request):
        ws = web.WebSocketResponse()
        await ws.prepare(request)
        async for m in ws:
            await ws.send_str("echo:" + m.data)
        return ws

    async def stream(request):
        r = web.StreamResponse(headers={"Content-Type": "text/event-stream"})
        await r.prepare(request)
        await r.write(b"data: first\n\n")
        await asyncio.Event().wait()

    app = web.Application()
    app.add_routes([web.get("/ws", echo), web.get("/events", stream)])
    srv = TestServer(app)
    await srv.start_server()
    return srv


async def test_stop_closes_open_pages_and_proxied_requests(hosting):
    up = await endless_app()
    http = aiohttp.ClientSession()
    try:
        box = await web_host(hosting, "local", (up.port, "w1", False))
        ev = await box.open_item("w1", up.port)
        item = f"{ev['origin']}/web/{ev['token']}/w1"
        app_ws = await http.ws_connect(f"{item}/ws")
        await app_ws.send_str("hi")
        assert (await app_ws.receive(timeout=10)).data == "echo:hi"
        events = await http.get(f"{item}/events")
        assert await events.content.readuntil(b"\n\n") == b"data: first\n\n"
        # the signal itself: `HostProcess.stop` would close the page sockets first
        started = time.monotonic()
        os.kill(box.host.pid, signal.SIGINT)
        await asyncio.wait_for(box.host.proc.wait(), 20)
        took = time.monotonic() - started
        assert took < STOP_BUDGET, f"the stop waited {took:.1f} s on connected clients"
        # the guard ends with the host's status: 0 or 130 when the signal stopped it, 137 if killed
        assert box.host.proc.returncode in (0, 130)
        page_end = await box.page.ws.receive(timeout=5)
        assert page_end.type == aiohttp.WSMsgType.CLOSE
        assert page_end.data == aiohttp.WSCloseCode.GOING_AWAY
        closed = (aiohttp.WSMsgType.CLOSE, aiohttp.WSMsgType.CLOSED)
        assert (await app_ws.receive(timeout=5)).type in closed
        with pytest.raises(aiohttp.ClientPayloadError):  # the stream is cut, not finished
            await asyncio.wait_for(events.content.read(), 5)
        events.close()
    finally:
        await http.close()
        await up.close()


async def test_the_stop_with_an_op_in_flight_ends_cleanly(hosting):
    """A stop while ops run and a kernel is connected ends in time and leaves no error in its log.

    An op cancelled by the stop must finish its cleanup first; a loop closed under it would leave
    its command's pipes open and print a traceback or an unretrieved-task warning.
    """
    _, page, target, _ = await hosting.start("local")
    await connect(page, target)
    code = "import time\nprint('up', flush=True)\ntime.sleep(60)"
    await page.op(op="execute", cell="slow", code=code)
    await page.wait("output", cell="slow")
    await page.op(op="list_dir", root="target", target={**target, "cwd": "/"}, path="/")
    started = time.monotonic()
    await hosting.last_host.stop()
    assert time.monotonic() - started < STOP_BUDGET
    log = "".join(hosting.last_host.log)
    for symptom in ("Traceback", "never retrieved", "Task was destroyed", "ResourceWarning"):
        assert symptom not in log, log
