"""POST /api/open/folder: the page opens a folder the user picked in Finder."""

import aiohttp
from hosthelp import post


async def opened(host, **body):
    """POST /api/open/folder; `(status, reply, GET /api/open's answer afterwards)`."""
    status, reply = await post(host, "/api/open/folder", **body)
    if status != 200:
        return status, reply, None
    origin = f"http://127.0.0.1:{host.port}"
    async with aiohttp.ClientSession() as http:
        listing = await http.get(f"{origin}/api/open?token={host.token}")
        return status, reply, await listing.json()


async def test_a_workspace_folder_opens_as_a_workspace(hosting):
    world, _, _, _ = await hosting.start("local", deck=False)
    host = hosting.last_host
    assert (await post(host, "/api/workspace", path=str(world.path("made"))))[0] == 200
    world.plant("elsewhere/z.md", "# Z\n")
    assert (await post(host, "/api/open/folder", path=str(world.path("elsewhere"))))[0] == 200
    status, reply, listing = await opened(host, path=str(world.path("made")))
    assert status == 200 and reply["workspace"] is True and reply["open"] == ["made.md"]
    assert listing["workspace"] is not None


async def test_a_plain_folder_opens_its_first_deck_in_name_order(hosting):
    world, _, _, _ = await hosting.start("local", deck=False)
    world.plant("talks/b.md", "# B\n")
    world.plant("talks/a.md", "# A\n")
    world.plant("talks/.hidden.md", "# H\n")
    world.plant("talks/notes.txt", "plain\n")
    status, reply, listing = await opened(hosting.last_host, path=str(world.path("talks")))
    assert status == 200 and reply == {"ok": True, "open": ["a.md"], "workspace": False}
    assert listing["open"] == ["a.md"] and listing["workspace"] is None


async def test_a_folder_without_a_deck_opens_with_none(hosting):
    world, _, _, _ = await hosting.start("local", deck=False)
    world.plant("empty/notes.txt", "plain\n")
    status, reply, listing = await opened(hosting.last_host, path=str(world.path("empty")))
    assert status == 200 and reply["open"] == [] and listing["open"] == []


async def test_a_missing_folder_or_a_file_is_refused_by_name(hosting):
    world, _, _, _ = await hosting.start("local", deck=False)
    world.plant("a.md", "# A\n")
    for name in ("nope", "a.md"):
        status, reply = await post(
            hosting.last_host, "/api/open/folder", path=str(world.path(name))
        )
        assert status == 404 and "no such folder" in reply and name in reply
