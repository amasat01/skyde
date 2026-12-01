"""Assets and the open-folder route refuse symlinks that leave the deck folder."""

import os

import aiohttp
import pytest_asyncio
from deckapi import get_deck, list_decks, open_deck, post_asset


class Linked:
    """A host on `root/talk.md`, where `root/sub` and `root/assets` link to a folder outside."""

    def __init__(self, http, host, world):
        """Keep the client, the host and the world."""
        self.http, self.host, self.world = http, host, world
        self.base = f"http://127.0.0.1:{host.port}"
        self.outside = world.path("outside")

    def url(self, path, **query):
        """`path` of the host with its token and `query`."""
        extra = "".join(f"&{k}={v}" for k, v in query.items())
        return f"{self.base}{path}?token={self.host.token}{extra}"


@pytest_asyncio.fixture
async def linked(hosting):
    """A `Linked` over a new world."""
    world, _, _, _ = await hosting.start("local", deck="root/talk.md")
    world.plant("root/talk.md", "# talk\n")
    world.plant("outside/s.md", "# secret\n")
    for name in ("sub", "assets"):
        os.symlink(world.path("outside"), world.path(f"root/{name}"))
    async with aiohttp.ClientSession() as http:
        yield Linked(http, hosting.last_host, world)


async def test_open_refuses_a_symlinked_folder_out_of_the_deck_folder(linked):
    reply = await open_deck(linked.http, linked.url("/api/open"), body={"path": "sub/s.md"})
    assert reply.status == 409 and "a link leads out of the folder" in await reply.text()
    # still the original deck
    assert (await get_deck(linked.http, linked.url("/api/deck")))["text"] == "# talk\n"
    decks = (await (await list_decks(linked.http, linked.url("/api/decks"))).json())["decks"]
    assert "sub/s.md" not in decks


async def test_assets_refuse_symlinked_folders(linked):
    reply = await post_asset(linked.http, linked.url("/api/asset", name="x.png"), data=b"png")
    assert reply.status >= 400
    assert sorted(os.listdir(linked.outside)) == ["s.md"]  # nothing written through the links
