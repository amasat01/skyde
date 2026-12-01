"""The browser tests' view of a host process: a deck on disk, the recording proxy, the hooks.

A `Rig` is a `World` with a host process on a deck, a `Proxy` in front of it, and the knobs the
browser tests turn: the deck file, the answers of the slides plugin's theme and trust calls, a
failing deck load, a dropped socket. The host starts on first use, so a test can set the deck
before it.
"""

import asyncio
import hashlib
import json
import os
import re
import types

import aiohttp

from .hostproc import HostProcess
from .proxy import Proxy
from .socket import PageSocket

SLIDES_API = "/plugins/slides/api"  # where the page reaches the slides plugin's service


def name_a_template(text):
    """`text` with a `template:` key, which is what makes the page ask for a theme."""
    if not text.startswith("---\n"):
        return "---\ntemplate: fixture\n---\n" + text
    frontmatter = text.partition("\n---\n")[0]
    if re.search(r"^template:", frontmatter, re.M):
        return text
    return "---\ntemplate: fixture\n" + text[len("---\n") :]


class Rig:
    """A host process on a deck in `world`, behind a recording proxy."""

    def __init__(self, world, plugins=None):
        """Plan a rig on `world`; `plugins` is the folder the host discovers plugins in."""
        self.world, self.plugins = world, plugins
        self.path = str(world.path("talk.md"))
        self.dir = types.SimpleNamespace(name=str(world.home))  # where the deck's files live
        self.host = self.proxy = None
        # template name -> theme JSON served by the plugin's `theme` call (the real loader is
        # tested in tests/host)
        self.themes, self.extra = {}, {}
        self.theme_calls = []  # the parameters of every `theme` call, in order
        self.checks = []  # the parameters of every `theme_check` call, in order
        self.cached = False  # whether a set-up theme is said to come from the service's cache
        self.check_reply = {"changed": False}  # what a `theme_check` answers (never the network)
        self.theme_seconds = 0  # how long a set-up theme takes to answer (a slow import)
        self.untrusted, self.trusted, self.declined = None, [], []
        self.deck_fail = False

    def start(self, deck):
        """Start the host on `deck` (a path, or None for no deck) and the proxy in front of it."""
        self.host = HostProcess(self.world, deck, self.plugins)
        self.world.run(self.host.start(), 60)
        self.proxy = Proxy(f"http://127.0.0.1:{self.host.port}")
        self.world.run(self.proxy.start())
        self.proxy.hook(f"{SLIDES_API}/theme", "POST", self.answer_theme)
        self.proxy.hook(f"{SLIDES_API}/theme_check", "POST", self.answer_check)
        self.proxy.hook(f"{SLIDES_API}/trust", "POST", self.answer_trust)
        self.proxy.hook(f"{SLIDES_API}/deck", "POST", lambda call: 500 if self.deck_fail else None)

    def ensure(self):
        """Start the host if it is not running: on the deck when there is one, else on none."""
        if self.host is None:
            self.start(self.path if os.path.exists(self.path) else None)
        return self

    def close(self):
        """Stop the proxy and the host."""
        if self.host is not None:
            self.world.run(self.proxy.stop())
            self.world.run(self.host.stop(), 30)

    def answer_theme(self, call):
        """The plugin's `theme` answer the test set up; None lets the host answer."""
        self.theme_calls.append(call.json or {})
        if self.untrusted and not self.trusted:
            return {"theme": None, "theme_untrusted": self.untrusted}
        template = (call.json or {}).get("template")
        if template in self.themes:
            reply = {"theme": self.themes[template], "cached": self.cached}
            return self.later(reply) if self.theme_seconds else reply
        return self.extra or None

    def answer_check(self, call):
        """The site check's answer the test set up: a test never reaches a real site."""
        self.checks.append(call.json or {})
        return self.check_reply

    async def later(self, reply):
        """`reply` after `theme_seconds`."""
        await asyncio.sleep(self.theme_seconds)
        return reply

    def answer_trust(self, call):
        """Record a trust grant or a decline; nothing is stored by the host."""
        if call.json.get("decline"):
            self.untrusted = {**self.untrusted, "declined": True}
            self.declined.append(call.json)
        else:
            self.trusted.append(call.json)
        return {"ok": True}

    @property
    def port(self):
        """The proxy's port: what a page connects to."""
        return self.ensure().proxy.port

    @property
    def token(self):
        """The host's token."""
        return self.ensure().host.token

    @property
    def ops(self):
        """The op frames the pages sent."""
        return self.ensure().proxy.ops

    @property
    def events(self):
        """The events the host sent the pages."""
        return self.ensure().proxy.events

    @property
    def saved(self):
        """The bodies of the slides `save` calls the host accepted."""
        return self.ensure().proxy.saved

    @property
    def running(self):
        """The ids of the cells sent to run and not yet reported done."""
        finished = {e["cell"] for e in self.events if e["ev"] == "done"}
        return {o["cell"] for o in self.ops if o["op"] == "execute"} - finished

    @property
    def deck(self):
        """The deck file's current text."""
        with open(self.path, encoding="utf-8", newline="") as f:
            return {"text": f.read()}

    @property
    def version(self):
        """The deck file's current version (the SHA-256 of its bytes)."""
        with open(self.path, "rb") as f:
            return hashlib.sha256(f.read()).hexdigest()

    def set_deck(self, text, outputs=None, theme=None, theme_error=None, untrusted=None):
        """Write the deck, its outputs sidecar and the theme the next `theme` call answers.

        A host that started without a deck is restarted on it.
        """
        if theme or theme_error or untrusted:
            text = name_a_template(text)
        os.makedirs(self.dir.name, exist_ok=True)
        with open(self.path, "w", encoding="utf-8", newline="") as f:
            f.write(text)
        with open(self.path + ".outputs.json", "w") as f:
            json.dump(outputs or {}, f)
        self.untrusted, self.trusted, self.declined = untrusted, [], []
        self.extra = {k: v for k, v in (("theme", theme), ("theme_error", theme_error)) if v}
        if self.host is not None and self.host.deck is None:
            self.close()
            self.host = None

    def touch(self):
        """Change the file under the page's feet (another editor saved it)."""
        with open(self.path, "a", encoding="utf-8", newline="") as f:
            f.write("\n")

    def drop(self):
        """Close the pages' sockets from the host side."""
        self.world.run(self.ensure().proxy.drop())

    def broadcast(self, event):
        """Send `event` to the connected pages, as if the host had emitted it."""
        self.world.run(self.ensure().proxy.inject(event))

    def workspace(self, rel="talk"):
        """Create a workspace at `rel` of the home through the host, which opens it; its folder."""
        folder = str(self.world.path(rel))
        self.post("/api/workspace", {"path": folder})
        return folder

    def op(self, **message):
        """Send one op as a page of its own; the host's connection and kernel are shared."""

        async def send():
            page = await PageSocket.connect(self.host.port, self.host.token)
            await page.op(**message)
            await page.close()

        self.world.run(send())

    def connect(self, target):
        """Connect the host to `target` as a page would and wait for an idle kernel."""

        async def go():
            page = await PageSocket.connect(self.host.port, self.host.token)
            await page.op(op="connect", target=target)
            await page.wait("state", conn="connected", kernel="idle", timeout=60)
            await page.close()

        self.ensure()
        self.world.run(go(), 90)

    def post(self, path, body):
        """POST `body` as JSON to the host's `path` with its token and Origin; the answer's JSON."""
        host = self.ensure().host

        async def call():
            async with aiohttp.ClientSession() as http:
                async with http.post(
                    f"http://127.0.0.1:{host.port}{path}?token={host.token}",
                    json=body,
                    headers={"Origin": f"http://127.0.0.1:{host.port}"},
                ) as response:
                    assert response.status == 200, await response.text()
                    return await response.json()

        return self.world.run(call())
