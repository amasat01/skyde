"""A recording reverse proxy between a browser and a host process.

It forwards HTTP and the page socket unchanged, with Host and Origin rewritten to the host's
address so the host's own checks apply. It records what the pages send and what the host answers,
and it can inject events, drop the sockets and answer a request itself.
"""

import asyncio
import json
from dataclasses import dataclass

import aiohttp
from aiohttp import web

SAVE = (
    "/plugins/slides/api/save"  # a deck save of the slides plugin: its successful bodies are kept
)
SKIPPED = ("content-length", "transfer-encoding", "connection")


@dataclass
class Call:
    """A request as a hook sees it: its method, path and query string, and the JSON body or None."""

    method: str
    path: str
    query: str
    json: object


class Proxy:
    """Serve on a free loopback port in front of the host at `upstream` (http://127.0.0.1:<port>).

    `ops` are the op frames the pages sent, `events` the events the host sent them, `saved` the
    bodies of the slides `save` calls the host accepted. Pages that connect are listed in `pages`.
    """

    def __init__(self, upstream):
        """Prepare a proxy for `upstream`; `start` opens it."""
        self.upstream = upstream
        self.ops, self.events, self.saved, self.pages, self.hooks = [], [], [], [], {}
        self.port = self.client = self.runner = None

    async def start(self):
        """Listen on a free loopback port; `port` is it."""
        self.client = aiohttp.ClientSession(auto_decompress=False)
        app = web.Application(client_max_size=1 << 30)
        app.router.add_route("*", "/{tail:.*}", self.forward)
        self.runner = web.AppRunner(app)
        await self.runner.setup()
        site = web.TCPSite(self.runner, "127.0.0.1", 0)
        await site.start()
        self.port = site._server.sockets[0].getsockname()[1]
        return self

    def hook(self, path, method, answer):
        """Answer the `method` requests to `path` here instead of forwarding them.

        `answer` is a JSON body, a status code, or a function of the `Call` returning either (or a
        coroutine that does, or None to forward this request). `answer` None removes the hook.
        """
        if answer is None:
            self.hooks.pop((path, method), None)
        else:
            self.hooks[(path, method)] = answer

    def headers(self, request):
        """The request's headers with Host and Origin pointing at the host."""
        host = self.upstream.split("//")[1]
        skip = ("host", "content-length")
        headers = {k: v for k, v in request.headers.items() if k.lower() not in skip}
        headers["Host"] = host
        if "Origin" in request.headers:
            headers["Origin"] = f"http://{host}"
        return headers

    async def hooked(self, request, body):
        """The response of the hook for this request, or None when it is forwarded."""
        answer = self.hooks.get((request.path, request.method))
        if answer is None:
            return None
        if callable(answer):
            try:
                sent = json.loads(body)
            except ValueError:
                sent = None
            answer = answer(Call(request.method, request.path, request.query_string, sent))
            if asyncio.iscoroutine(answer):  # an answer that takes its time (a slow build)
                answer = await answer
        if isinstance(answer, int):
            return web.Response(status=answer)
        return None if answer is None else web.json_response(answer)

    async def forward(self, request):
        """Relay one request to the host, or its socket upgrade."""
        if request.headers.get("Upgrade", "").lower() == "websocket":
            return await self.relay_socket(request)
        body = await request.read()
        if (answered := await self.hooked(request, body)) is not None:
            return answered
        async with self.client.request(
            request.method,
            self.upstream + request.path_qs,
            headers=self.headers(request),
            data=body,
            allow_redirects=False,
        ) as upstream:
            payload = await upstream.read()
            if (
                request.path == SAVE
                and request.method in ("PUT", "POST")
                and upstream.status == 200
            ):
                self.saved.append(json.loads(body))
            headers = {k: v for k, v in upstream.headers.items() if k.lower() not in SKIPPED}
            return web.Response(status=upstream.status, body=payload, headers=headers)

    async def relay_socket(self, request):
        """Relay a page socket both ways, recording the ops and the events."""
        page = web.WebSocketResponse(max_msg_size=0)
        await page.prepare(request)
        skip = ("upgrade", "connection")
        headers = {
            k: v
            for k, v in self.headers(request).items()
            if not k.lower().startswith("sec-websocket") and k.lower() not in skip
        }
        url = self.upstream.replace("http", "ws") + request.path_qs
        host = await self.client.ws_connect(url, headers=headers, max_msg_size=0)
        self.pages.append(page)

        async def down():
            async for message in host:
                if message.type == aiohttp.WSMsgType.TEXT:
                    self.events.append(json.loads(message.data))
                    await page.send_str(message.data)
                elif message.type == aiohttp.WSMsgType.BINARY:
                    await page.send_bytes(message.data)
            await page.close()

        relay = asyncio.ensure_future(down())
        try:
            async for message in page:
                if message.type == aiohttp.WSMsgType.TEXT:
                    try:
                        self.ops.append(json.loads(message.data))
                    except ValueError:
                        pass
                    await host.send_str(message.data)
        finally:
            relay.cancel()
            await host.close()
            self.pages.remove(page)
        return page

    async def inject(self, event):
        """Send `event` to every open page, as if the host had emitted it."""
        for page in list(self.pages):
            await page.send_str(json.dumps(event))

    async def drop(self):
        """Close the pages' sockets from the host side; the pages reconnect on their own."""
        for page in list(self.pages):
            await page.close()

    async def stop(self):
        """Close the pages' sockets and stop listening."""
        await self.drop()
        await self.runner.cleanup()
        await self.client.close()
