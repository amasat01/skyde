"""POST /api/open: the page opens another document from the host's file root."""

import json

import aiohttp
import pytest_asyncio
from hosthelp import read


class Opening:
    """A host on a deck or workspace and the client that asks it to open documents."""

    def __init__(self, http, host, world):
        """Keep the client, the host and the world."""
        self.http, self.host, self.world = http, host, world
        self.base = f"http://127.0.0.1:{host.port}"

    def url(self, path, token=True):
        """`path` of the host with its token (or a bad one when `token` is false)."""
        return f"{self.base}{path}?token={self.host.token if token else 'bad'}"

    def post(self, path, origin=True, kind="slides.deck", token=True, text=None):
        """POST /api/open {path, as: kind, text} the way the page does.

        An Origin header is sent unless `origin` is false; `kind` None sends no `as`, `text` None
        no `text`.
        """
        headers = {"Origin": self.base} if origin else {}
        body = {"path": path} if kind is None else {"path": path, "as": kind}
        if text is not None:
            body["text"] = text
        return self.http.post(self.url("/api/open", token), json=body, headers=headers)

    async def documents(self):
        """The `open` list GET /api/open reports."""
        return (await (await self.http.get(self.url("/api/open"))).json())["open"]


def lay_out(world):
    """A deck, a second deck, one below it, a text file and a deck outside the folder."""
    world.plant("talk.md", "# One\n")
    world.plant("other.md", "# Other\n")
    world.plant("sub/deeper.md", "# Deeper\n")
    world.plant("notes.txt", "plain\n")
    away = world.home.parent / "elsewhere" / "away.md"
    away.parent.mkdir()
    away.write_text("# Away\n")
    return away


@pytest_asyncio.fixture
async def opening(hosting):
    """An `Opening` over a host started on `talk.md` among other files."""
    world, _, _, _ = await hosting.start("local", deck="talk.md")
    lay_out(world)
    async with aiohttp.ClientSession() as http:
        yield Opening(http, hosting.last_host, world)


async def test_a_document_inside_the_root_becomes_the_open_one_and_the_root_stays(opening):
    assert (await opening.post("sub/deeper.md")).status == 200
    assert await opening.documents() == ["sub/deeper.md"]
    assert (await opening.post("other.md")).status == 200
    assert await opening.documents() == ["other.md"]


async def test_a_document_outside_a_plain_start_is_a_plain_start_in_its_folder(opening):
    away = opening.world.home.parent / "elsewhere" / "away.md"
    assert (await opening.post(str(away))).status == 200
    assert await opening.documents() == ["away.md"]
    assert (await opening.post("away.md")).status == 200  # its folder is now the root


async def test_a_first_save_writes_the_file_where_the_user_chose_and_opens_it_there(hosting):
    world, _, _, _ = await hosting.start("local", deck=False)
    chosen = world.home.parent / "chosen" / "untitled.md"
    chosen.parent.mkdir()
    async with aiohttp.ClientSession() as http:
        opening = Opening(http, hosting.last_host, world)
        assert (await opening.post(str(chosen), text="# Fresh\n")).status == 200
        assert await opening.documents() == ["untitled.md"]  # its folder is the root now
    assert chosen.read_text() == "# Fresh\n"


async def test_a_first_save_is_refused_before_writing_outside_a_workspace_or_a_folder(
    workspace_hosted, hosting
):
    world, _, _, _ = await workspace_hosted()
    outside, nowhere = world.path("untitled.md"), world.path("no/such/folder/untitled.md")
    async with aiohttp.ClientSession() as http:
        opening = Opening(http, hosting.last_host, world)
        reply = await opening.post(str(outside), text="# Fresh\n")
        assert reply.status == 409 and "outside the workspace folder" in await reply.text()
        reply = await opening.post(str(nowhere), text="# Fresh\n")
        assert reply.status in (404, 409)
        reply = await opening.post("notes.txt", text="plain")
        assert reply.status == 409  # no plugin reads it: nothing is written
    assert not outside.exists() and not world.path("talk/notes.txt").exists()


async def test_a_document_inside_a_workspace_joins_open_first_and_is_kept(
    workspace_hosted, hosting
):
    world, _, _, folder = await workspace_hosted()
    world.plant("talk/extra.md", "# Extra\n")
    async with aiohttp.ClientSession() as http:
        workspace = Opening(http, hosting.last_host, world)
        first = (await workspace.documents())[0]
        assert (await workspace.post("extra.md")).status == 200
        assert await workspace.documents() == ["extra.md", first]
    assert json.loads(read(f"{folder}/.skyde/workspace.json"))["open"] == ["extra.md", first]


async def test_a_workspace_refuses_a_document_outside_its_folder_by_name(workspace_hosted, hosting):
    world, _, _, _ = await workspace_hosted()
    world.plant("talk.md", "# One\n")
    async with aiohttp.ClientSession() as http:
        reply = await Opening(http, hosting.last_host, world).post(str(world.path("talk.md")))
        assert reply.status == 409 and "outside the workspace folder" in await reply.text()


async def test_opening_refuses_what_is_missing_unreadable_or_not_asked_for_properly(opening):
    reply = await opening.post("missing.md")
    assert reply.status == 404 and "missing.md" in await reply.text()
    reply = await opening.post("notes.txt")
    assert reply.status == 409 and "notes.txt" in await reply.text()
    assert (await opening.post("")).status == 400
    empty = await opening.http.post(
        opening.url("/api/open"), json={}, headers={"Origin": opening.base}
    )
    assert empty.status == 400
    assert (await opening.post("other.md", origin=False)).status == 403
    bad = await opening.http.post(opening.url("/api/open", token=False), json={"path": "other.md"})
    assert bad.status == 403
    assert await opening.documents() == ["talk.md"]


async def test_a_deck_opens_only_when_it_is_asked_for_as_a_slides_deck(opening):
    reply = await opening.post("other.md", kind=None)
    assert reply.status == 409
    assert "other.md: a Slides deck opens only as slides.deck" in await reply.text()
    for kind in ("slides.memo", "nobody.deck", "slides"):
        reply = await opening.post("other.md", kind=kind)
        assert reply.status == 409 and f"{kind}: no plugin has this file kind" in await reply.text()
    reply = await opening.post("notes.txt")
    assert reply.status == 409
    assert "notes.txt: not a slides.deck file (*.md)" in await reply.text()
    assert await opening.documents() == ["talk.md"]
