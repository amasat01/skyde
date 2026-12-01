"""A page's WebSocket as a test client, for tests of the wire itself."""

import asyncio
import json
import time

import aiohttp


class PageSocket:
    """A connection to a host's `/ws`: send ops, wait for events.

    `events` holds every JSON event received so far, `frames` every binary frame. `wait` reads the
    events in order: those before a match stay in `events` but are skipped by later waits.
    """

    def __init__(self, http, ws):
        """Wrap the open `ws` of the client session `http`."""
        self.http, self.ws = http, ws
        self.events, self.frames = [], []
        self._read = 0

    @classmethod
    async def connect(cls, port, token, role="editor"):
        """Open the socket of the host on `port` and wait for its `hello`."""
        http = aiohttp.ClientSession()
        ws = await http.ws_connect(f"http://127.0.0.1:{port}/ws?token={token}&role={role}")
        page = cls(http, ws)
        await page.wait("hello")
        return page

    async def op(self, **message):
        """Send one op."""
        await self.ws.send_json(message)

    async def wait(self, ev, *, timeout=10, **match):
        """The next event `ev` whose fields include `match`.

        An `error` event that was not asked for fails the wait at once, so a refusal is not a
        timeout.
        """
        deadline = time.monotonic() + timeout
        while True:
            while self._read < len(self.events):
                event = self.events[self._read]
                self._read += 1
                if event["ev"] == ev and all(event.get(k) == v for k, v in match.items()):
                    return event
                assert event["ev"] != "error", f"the host refused: {event}"
            left = deadline - time.monotonic()
            if left <= 0:
                raise AssertionError(f"no {ev} {match} in {timeout} s; events: {self.events[-5:]}")
            try:
                message = await self.ws.receive(timeout=left)
            except asyncio.TimeoutError:
                continue
            if message.type == aiohttp.WSMsgType.TEXT:
                self.events.append(json.loads(message.data))
            elif message.type == aiohttp.WSMsgType.BINARY:
                self.frames.append(message.data)
            else:
                raise AssertionError(f"the socket closed while waiting for {ev}: {message.type}")

    async def close(self):
        """Close the socket and its client session."""
        await self.ws.close()
        await self.http.close()
