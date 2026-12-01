"""Helpers for the {web} proxy tests: a host on a deck with web items, and web_open on its page."""

import asyncio

from hosthelp import connect


def deck_text(*items):
    """A deck with `{web}` items: (port, id or None, base)."""
    out = "# One\n"
    for port, id, base in items:
        out += (
            f"```{{web}} /\n:port: {port}\n"
            + (":base: true\n" if base else "")
            + (f":id: {id}\n" if id else "")
            + "```\n"
        )
    return out


class WebHost:
    """A host, its page and target, on a deck that declares web items."""

    def __init__(self, world, page, host, target):
        """Keep the world, the page socket, the host process and the target."""
        self.world, self.page, self.host, self.target = world, page, host, target

    @property
    def port(self):
        """The port of the host's main listener."""
        return self.host.port

    @property
    def main(self):
        """The main token."""
        return self.host.token

    def declare(self, *items):
        """Rewrite the deck so that it declares the web `items` (port, id or None, base)."""
        self.world.plant("talk.md", deck_text(*items))

    async def open_item(self, id, port, base=False):
        """Send the web_open op; the `web` event (`origin`, `token`) or the `error` event."""
        return await self.web_open(id=id, port=port, **({"base": True} if base else {}))

    async def web_open(self, **fields):
        """Send a web_open op with `fields`; the `web` or `error` event that answers it."""
        mark = len(self.page.events)
        await self.page.op(op="web_open", **fields)
        loop = asyncio.get_running_loop()
        end = loop.time() + 15
        while loop.time() < end:
            for event in self.page.events[mark:]:
                if event["ev"] in ("web", "error"):
                    return event
            try:
                await self.page.wait("nothing-ever", timeout=0.1)
            except AssertionError:
                pass
        raise AssertionError("web_open was not answered")

    def proxy_url(self, ev, id, path="/", base=False):
        """Where the item is served: the item's own origin, token in the path (or the query)."""
        origin, tok = ev.get("origin") or f"http://127.0.0.1:{self.port}", ev.get("token")
        return f"{origin}/web/{id}{path}?token={tok}" if base else f"{origin}/web/{tok}/{id}{path}"


async def web_host(hosting, kind, *items, connected=True):
    """A `WebHost` on a deck declaring `items`; connected to its target unless told not to."""
    world, page, target, _ = await hosting.start(kind, deck="talk.md")
    world.plant("talk.md", deck_text(*items))
    if connected:
        await connect(page, target)
    return WebHost(world, page, hosting.last_host, target)
