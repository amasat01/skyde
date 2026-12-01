"""GET /files/<path>: media of the host's file root, under the token and origin guard."""

import os
from dataclasses import dataclass

import aiohttp
import pytest_asyncio
from hosthelp import post

PNG = b"\x89PNG\r\n"


@dataclass
class Served:
    """A host serving `talk.md` in `root`, and the client that asks it."""

    http: aiohttp.ClientSession
    host: object
    root: str
    away: str

    def get(self, path, token=True, **headers):
        """GET `path` of the host, with its token unless `token` is false."""
        url = f"http://127.0.0.1:{self.host.port}{path}"
        if token is True:
            url += f"?token={self.host.token}"
        elif token:
            url += f"?token={token}"
        return self.http.get(url, headers=headers)


@pytest_asyncio.fixture
async def served(hosting):
    """A host on `talk.md` with a picture, a nested video, a secret file and a link out."""
    world, _, _, _ = await hosting.start("local", deck="root/talk.md")
    root = os.path.realpath(world.path("root"))
    away = os.path.realpath(world.path("away"))
    (world.path("root/pic.png")).write_bytes(PNG)
    world.path("root/sub").mkdir()
    (world.path("root/sub/deep.webm")).write_bytes(b"webm")
    world.plant("root/secret.env", "x")
    world.path("away").mkdir()
    (world.path("away/out.png")).write_bytes(PNG)
    os.symlink(away, f"{root}/link")
    async with aiohttp.ClientSession() as http:
        yield Served(http, hosting.last_host, root, away)


async def test_a_media_file_under_the_root_is_served_at_any_depth(served):
    r = await served.get("/files/pic.png")
    assert r.status == 200 and await r.read() == PNG
    assert "no-referrer" == r.headers["Referrer-Policy"]
    assert await (await served.get("/files/sub/deep.webm")).read() == b"webm"


async def test_a_path_that_leaves_the_root_or_is_not_media_is_not_found(served):
    for path in ("../away/out.png", "link/out.png", "secret.env", "talk.md", "missing.png", "sub"):
        assert (await served.get(f"/files/{path}")).status in (403, 404), path


async def test_files_need_the_token_and_this_page_as_origin(served):
    assert (await served.get("/files/pic.png", token=False)).status == 403
    assert (await served.get("/files/pic.png", token="bad")).status == 403
    odd = await served.get("/files/pic.png", Origin="http://evil.example")
    assert odd.status == 403


async def test_files_follow_the_root_when_another_folder_is_opened(served):
    elsewhere = os.path.join(os.path.dirname(served.root), "else")
    os.makedirs(elsewhere)
    with open(f"{elsewhere}/b.md", "w") as f:
        f.write("# B\n")
    with open(f"{elsewhere}/b.png", "wb") as f:
        f.write(b"BBB")
    status, _ = await post(
        served.host, "/api/open", path=f"{elsewhere}/b.md", **{"as": "slides.deck"}
    )
    assert status == 200
    assert await (await served.get("/files/b.png")).read() == b"BBB"
    assert (await served.get("/files/pic.png")).status == 404


async def test_a_media_file_carries_an_etag_and_an_unchanged_one_is_not_sent_again(served):
    first = await served.get("/files/pic.png")
    tag = first.headers["ETag"]
    assert tag.startswith('"') and await first.read() == PNG
    again = await served.get("/files/pic.png", **{"If-None-Match": tag})
    assert again.status == 304
