"""Making a workspace from a plain deck: what is copied, the first versions, trust, the registry."""

import json
import os
import subprocess

import aiohttp
import pytest_asyncio
from deckapi import call, get_deck
from hosthelp import post, read

from tests.harness.hostproc import HostProcess

DECK = """---
template: tpl
---
# One

![a picture](assets/pic.png)
![remote](https://example.org/remote.png)
![missing](assets/missing.png)
![outside](../outside.png)

```{include} part.md
```

---
background: bg/back.jpg

# Two
"""

# What every new workspace holds besides the copied files.
LAYOUT = {".gitignore", "README.md", "assets/.gitkeep", "scripts/.gitkeep"}


def git(folder, *args):
    """Run git in `folder` as an independent oracle of what the host committed."""
    return subprocess.run(
        ["git", "-C", str(folder), *args], capture_output=True, text=True, check=True
    ).stdout


def files_of(folder):
    """The relative paths of the files of a workspace except git's, `.skyde` and its layout."""
    found = []
    for here, dirs, names in os.walk(folder):
        dirs[:] = [d for d in dirs if d not in (".git", ".skyde")]
        found += [os.path.relpath(os.path.join(here, n), folder) for n in names]
    return sorted(set(found) - LAYOUT)


class Plain:
    """A host on the plain deck `deck/talk.md` of a world, and the routes that make a workspace."""

    def __init__(self, http, host, world):
        """Keep the client, the host and the world."""
        self.http, self.host, self.world = http, host, world
        self.base = f"http://127.0.0.1:{host.port}"
        self.deck = world.path("deck/talk.md")

    def url(self, path):
        """`path` of the host with its token."""
        return f"{self.base}{path}?token={self.host.token}"

    def make(self, folder):
        """Ask for a workspace from the open deck in `folder`; the response."""
        return self.http.post(
            self.url("/api/workspace/from-deck"),
            json={"path": str(folder)},
            headers={"Origin": self.base},
        )

    async def made(self, folder):
        """Make the workspace and require success; the reply."""
        reply = await self.make(folder)
        assert reply.status == 200, await reply.text()
        return await reply.json()

    async def deck_reply(self):
        """The open deck as the page assembles it."""
        return await get_deck(self.http, self.url("/api/deck"))

    def moved_registry(self):
        """The registry of moved decks the host keeps."""
        return self.world.path(".cache/skyde/moved.json")


@pytest_asyncio.fixture
async def plain(hosting):
    """A host on a plain deck with an image, an included deck and a Sphinx template folder."""
    world, _, _, _ = await hosting.start("local", deck="deck/talk.md")
    folder = world.path("deck")
    world.plant("deck/talk.md", DECK)
    world.plant("deck/part.md", "# Part\n\n![inc](assets/inc.png)\n")
    for rel in ("assets/pic.png", "assets/inc.png", "bg/back.jpg", "assets/unused.png"):
        world.plant(f"deck/{rel}", rel)
    world.plant("outside.png", "outside")
    world.plant("deck/tpl/conf.py", "project = 'x'\n")
    world.plant("deck/tpl/_build/html/index.html", "<p>built</p>")
    world.plant("deck/tpl/node_modules/dep.js", "skipped")
    world.plant("deck/talk.md.outputs.json", '{"a": []}')
    world.plant("deck/talk.md.comments.json", '{"s1": []}')
    for name, text, when in (("late", "# Late\n", 200), ("early", "# Early\n", 100)):
        snap = world.plant(f"deck/talk.md.snapshots/{name}.md", text)
        os.utime(snap, (when, when))
    assert folder.is_dir()
    async with aiohttp.ClientSession() as http:
        yield Plain(http, hosting.last_host, world)


async def serve_deck(hosting, rel, text):
    """A `Plain` over a new world whose deck `rel` holds `text`; the caller plants the rest."""
    world, _, _, _ = await hosting.start("local", deck=rel)
    world.plant(rel, text)
    return world, hosting.last_host


async def test_the_copy_set_is_what_the_deck_and_its_include_name_inside_its_folder(plain):
    await plain.made(plain.world.path("ws"))
    assert read(plain.world.path("ws/ws.md")).decode() == DECK  # the template is inside the folder
    assert files_of(plain.world.path("ws")) == [
        "assets/inc.png",
        "assets/pic.png",
        "bg/back.jpg",
        "part.md",
        "tpl/_build/html/index.html",
        "tpl/conf.py",
        "ws.md",
    ]  # no unused file, no URL, no missing file, nothing outside the folder, no node_modules


async def test_percent_encoded_names_and_what_a_copied_style_sheet_loads_are_followed(hosting):
    world, host = await serve_deck(hosting, "deck/talk.md", "")
    world.plant("deck/talk.md", '![x](my%20image.png)\n<link href="style.css">\n![e](extra.css)\n')
    world.plant("deck/my image.png", "x")
    style = "@import url(more.css);\n@font-face{src:url(a%20b.woff2)}\n"
    world.plant("deck/style.css", style)
    world.plant("deck/more.css", "p{background:url('img/bg.png?v=1#x')}")
    for rel in ("a b.woff2", "img/bg.png"):
        world.plant(f"deck/{rel}", "x")
    world.plant("secret.png", "outside")
    extra = (
        "a{background:url(data:image/png;base64,AAAA)}b{background:url(https://x.org/y.png)}"
        "c{background:url(../secret.png)}d{background:url(/abs.png)}"
    )
    world.plant("deck/extra.css", extra)
    world.plant("deck/other.md", "# unused\n")
    status, reply = await post(host, "/api/workspace/from-deck", path=str(world.path("ws")))
    assert status == 200, reply
    assert files_of(world.path("ws")) == [
        "a b.woff2",
        "extra.css",
        "img/bg.png",
        "more.css",
        "my image.png",
        "style.css",
        "ws.md",
    ]


async def test_a_template_outside_the_deck_folder_is_copied_into_assets_and_the_copy_pointed_at_it(
    hosting,
):
    original = "---\ntemplate: ../shared/tpl\ntemplate_mode: dark\n---\n# One\n"
    world, host = await serve_deck(hosting, "deck/talk.md", original)
    world.plant("shared/tpl/conf.py", "project = 'x'\n")
    world.plant("shared/tpl/node_modules/dep.js", "")
    base = f"http://127.0.0.1:{host.port}"
    async with aiohttp.ClientSession() as http:
        url = f"{base}/api/deck?token={host.token}"
        trusted = await call(http, url, "trust", {"template": "../shared/tpl"})
        assert trusted.status == 200, await trusted.text()
        status, reply = await post(host, "/api/workspace/from-deck", path=str(world.path("ws")))
        assert status == 200, reply
        reply = await (await call(http, url, "deck")).json()
        assert reply["text"] == original.replace("../shared/tpl", "assets/tpl")
        # the trust moved to the copy's own template folder: the page is not asked again
        assert "theme_untrusted" not in await get_deck(http, url)
    assert world.path("ws/assets/tpl/conf.py").is_file()
    assert not world.path("ws/assets/tpl/node_modules").exists()
    assert read(world.path("deck/talk.md")).decode() == original  # the original is never touched


async def test_an_outside_template_that_collides_with_a_referenced_asset_is_refused_by_name(
    hosting,
):
    text = "---\ntemplate: ../shared/tpl\n---\n![a](assets/tpl/pic.png)\n"
    world, host = await serve_deck(hosting, "deck/talk.md", text)
    world.plant("deck/assets/tpl/pic.png", "inside")
    world.plant("shared/tpl/conf.py", "outside")
    status, reply = await post(host, "/api/workspace/from-deck", path=str(world.path("ws")))
    assert status == 409 and "assets/tpl is taken by another file" in str(reply)
    assert not world.path("ws").exists()


async def test_making_a_workspace_copies_the_files_and_turns_snapshots_into_versions(plain):
    world, folder = plain.world, plain.world.path("made/my talk")
    assert (await plain.http.post(plain.url("/api/workspace/from-deck"), json={})).status == 403
    assert await plain.made(folder) == {"ok": True, "open": ["my talk.md"]}
    assert (await plain.deck_reply())["path"] == "my talk.md"
    again = await plain.make(world.path("b"))
    assert again.status == 409 and "already in a workspace" in await again.text()
    assert git(folder, "log", "--topo-order", "--format=%s").splitlines() == [
        "Create the workspace from talk.md",
        "late",
        "early",
    ]
    assert git(folder, "show", "HEAD~2:my talk.md") == "# Early\n"
    assert git(folder, "show", "HEAD~1:my talk.md") == "# Late\n"
    assert read(folder / "my talk.md").decode() == DECK
    for rel in ("assets/pic.png", "assets/inc.png", "bg/back.jpg", "part.md", "tpl/conf.py"):
        assert read(folder / rel) == read(world.path(f"deck/{rel}"))
    assert not (folder / "assets/unused.png").exists()
    assert not (folder / "tpl/node_modules").exists()
    assert json.loads(read(folder / ".skyde/outputs.json")) == {"a": []}
    assert json.loads(read(folder / ".skyde/comments.json")) == {"s1": []}
    assert git(folder, "status", "--porcelain") == ""
    assert world.path("deck/assets/pic.png").exists()  # the original stays
    assert read(plain.deck).decode() == DECK


async def test_the_template_trust_carries_to_the_workspace_deck_only_when_the_original_had_it(
    plain, hosting
):
    trusted = await call(plain.http, plain.url("/api/deck"), "trust", {"template": "tpl"})
    assert trusted.status == 200, await trusted.text()
    await plain.made(plain.world.path("trusted"))
    assert "theme_untrusted" not in await plain.deck_reply()  # same bytes, same hash
    # an original nobody trusted: the copy is not trusted either
    world, host = await serve_deck(hosting, "other/talk.md", DECK)
    world.plant("other/tpl/conf.py", "project = 'y'\n")
    status, reply = await post(host, "/api/workspace/from-deck", path=str(world.path("untrusted")))
    assert status == 200, reply
    async with aiohttp.ClientSession() as http:
        url = f"http://127.0.0.1:{host.port}/api/deck?token={host.token}"
        assert (await get_deck(http, url))["theme_untrusted"]["template"] == "tpl"


async def test_the_original_opened_again_says_where_its_workspace_is(plain):
    world, folder = plain.world, plain.world.path("talk-ws")
    await plain.made(folder)
    deck, registry = os.path.realpath(plain.deck), plain.moved_registry()
    assert json.loads(read(registry)) == {deck: os.path.realpath(folder)}
    assert not world.path("deck/moved.json").exists()  # never a file next to the deck
    async with HostProcess(world, plain.deck) as again:  # the CLI again, same state
        async with aiohttp.ClientSession() as http:
            reply = await get_deck(
                http, f"http://127.0.0.1:{again.port}/api/deck?token={again.token}"
            )
    assert reply["moved"] == os.path.realpath(folder) and reply["path"] == "talk.md"
    assert "workspace" not in reply  # still the plain deck, editable
    os.rename(folder, world.path("renamed"))  # a workspace that is gone is no notice
    async with HostProcess(world, plain.deck) as gone:
        async with aiohttp.ClientSession() as http:
            reply = await get_deck(
                http, f"http://127.0.0.1:{gone.port}/api/deck?token={gone.token}"
            )
    assert "moved" not in reply


async def test_a_file_the_workspace_keeps_for_itself_is_refused_before_anything_is_made(hosting):
    world, host = await serve_deck(hosting, "deck/talk.md", "```{include} README.md\n```\n")
    world.plant("deck/README.md", "# mine\n")
    status, reply = await post(host, "/api/workspace/from-deck", path=str(world.path("ws")))
    assert status == 409 and "README.md" in str(reply)
    assert not world.path("ws").exists()


async def test_a_snapshot_folder_that_links_out_of_the_deck_folder_adds_no_version(hosting):
    world, host = await serve_deck(hosting, "deck/talk.md", "# One\n")
    world.plant("outside/secret.md", "# secret\n")
    os.symlink(world.path("outside"), str(world.path("deck/talk.md")) + ".snapshots")
    status, reply = await post(host, "/api/workspace/from-deck", path=str(world.path("ws")))
    assert status == 200, reply
    assert git(world.path("ws"), "log", "--format=%s").splitlines() == [
        "Create the workspace from talk.md"
    ]
