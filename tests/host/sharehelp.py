"""Helpers of the share listener tests.

They are URL parts, the pinned certificate and a websocket client that closes with its session.
"""

import asyncio
import json
import os
import ssl

import aiohttp


def parts(url):
    """Split a share URL into (host, path, fragment)."""
    host, rest = url[len("https://") :].split("/", 1)
    return host, rest.split("#")[0], rest.split("#")[1]


def trust(s):
    """An SSL context that trusts the share listener's self-signed certificate."""
    return ssl.create_default_context(cafile=os.path.join(s.cert_dir, "share.crt"))


class Client:
    """A client session plus the websocket opened through `ws_open`.

    Closing it closes both (closing a session does not close its websockets).
    """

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


async def ws_open(s, role, token=None):
    """Open a (client, websocket) pair on the share listener for `role`, the token already sent.

    Closing the client closes the socket.
    """
    host, _, tok = parts(s.info[role])
    http = Client()
    w = await http.ws_connect(f"wss://{host}/ws", ssl=trust(s))
    http.sockets.append(w)
    await w.send_json({"token": token or tok})
    return http, w


async def recv(w, t=5):
    """The next JSON message of websocket `w`, waiting at most `t` seconds."""
    return json.loads((await asyncio.wait_for(w.receive(), t)).data)
