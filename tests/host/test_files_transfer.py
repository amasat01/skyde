"""Tests of moving files through the host.

They cover uploads (with relative folders), empty-folder creation and one-time downloads.
"""

import io
import os
from pathlib import Path

import aiohttp
import pytest_asyncio

KINDS = ["local", "ssh"]


class Transfer:
    """A host and a client for its transfer routes, on a target `kind`."""

    def __init__(self, http, host, world, target, kind):
        """Keep the client session, the host, the world and the target of the test."""
        self.http, self.host, self.world, self.target = http, host, world, target
        self.base = f"http://127.0.0.1:{host.port}"
        self.home = os.path.realpath(world.home)
        self.who = target["host"] if kind == "ssh" else ""

    def url(self, route, token=True, **query):
        """The URL of `route` with `query`, carrying the host's token unless `token` is false."""
        query = {**({"token": self.host.token} if token else {}), **query}
        return f"{self.base}{route}?" + "&".join(f"{k}={v}" for k, v in query.items())

    def upload(self, folder, name, data, **query):
        """POST an upload of `data` as `name` into `folder` of the target."""
        url = self.url("/api/upload", host=self.who, dir=folder, name=name, **query)
        return self.http.post(url, data=data)

    def download_link(self, path, **query):
        """POST for a one-time download link of `path`, as the page does (with its Origin)."""
        url = self.url("/api/download", host=self.who, path=path, **query)
        return self.http.post(url, headers={"Origin": self.base})

    def leftovers(self):
        """The temporary transfer files the host has not removed."""
        folder = Path(self.world.home, ".cache/skyde/transfer")
        return os.listdir(folder) if folder.is_dir() else []


@pytest_asyncio.fixture(params=KINDS)
async def transfer(request, hosting):
    """A host on a plain deck and a `Transfer` over its `dest` folder."""
    world, _, target, _ = await hosting.start(request.param)
    os.makedirs(f"{world.home}/dest")
    async with aiohttp.ClientSession() as http:
        yield Transfer(http, hosting.last_host, world, target, request.param)


def rd(path):
    """The bytes of `path`."""
    return Path(path).read_bytes()


async def test_upload_new_conflict_overwrite_and_odd_names(transfer):
    d = f"{transfer.home}/dest"
    r = await transfer.upload(d, "a%20b.txt", b"hello")
    assert r.status == 200, await r.text()
    assert rd(f"{d}/a b.txt") == b"hello"
    assert (await transfer.upload(d, "a%20b.txt", b"new")).status == 409
    assert rd(f"{d}/a b.txt") == b"hello"
    assert (await transfer.upload(d, "a%20b.txt", b"new", overwrite=1)).status == 200
    assert rd(f"{d}/a b.txt") == b"new"
    assert (await transfer.upload(d, "e.bin", b"")).status == 200
    assert os.path.getsize(f"{d}/e.bin") == 0
    assert not transfer.leftovers()  # temp files are removed


async def test_uploads_with_unsafe_file_names_are_refused(transfer):
    d = f"{transfer.home}/dest"
    for name in ("../x", "a/b", "..", ".", "", "a%00b", "x" * 256):
        assert (await transfer.upload(d, name, b"x")).status == 400, name
    assert (await transfer.upload("dest", "x", b"x")).status == 400  # not absolute
    assert (await transfer.upload(f"{transfer.home}/nope", "x", b"x")).status == 404
    no_token = transfer.url("/api/upload", token=False, dir=d, name="x")
    assert (await transfer.http.post(no_token, data=b"x")).status == 403
    assert os.listdir(d) == []


async def test_big_upload_is_streamed_with_progress_and_download_round_trips(transfer):
    d = f"{transfer.home}/dest"
    blob = os.urandom(1024) * 4096 * 3  # 12 MB
    page = await transfer.host.socket(role="editor")
    assert (await transfer.upload(d, "big.bin", io.BytesIO(blob))).status == 200
    progress = await page.wait("upload", sent=len(blob), timeout=30)
    assert progress == {"ev": "upload", "name": "big.bin", "sent": len(blob), "total": len(blob)}
    assert rd(f"{d}/big.bin") == blob

    # a one-time link, then GET /dl/<nonce>
    link = (await (await transfer.download_link(f"{d}/big.bin")).json())["url"]
    r = await transfer.http.get(transfer.base + link)
    assert r.status == 200 and await r.read() == blob
    assert "big.bin" in r.headers["Content-Disposition"]
    missing = (await (await transfer.download_link(f"{d}/missing")).json())["url"]
    assert (await transfer.http.get(transfer.base + missing)).status == 404
    assert (await transfer.download_link("rel")).status == 400
    no_token = transfer.url("/api/download", token=False, host=transfer.who, path=f"{d}/big.bin")
    assert (await transfer.http.post(no_token, headers={"Origin": transfer.base})).status == 403
    assert not transfer.leftovers()


async def test_link_is_one_time_has_no_main_token_and_needs_the_host_header(transfer):
    path = str(transfer.world.plant("a/b.txt", "file-bytes"))
    no_origin = transfer.url("/api/download", path=path)
    assert (await transfer.http.post(no_origin)).status == 403  # no Origin: not the page
    link = (await (await transfer.download_link(path)).json())["url"]
    assert transfer.host.token not in link and "token" not in link
    r = await transfer.http.get(transfer.base + link)  # the browser's download manager
    assert r.status == 200 and await r.read() == b"file-bytes"
    assert "b.txt" in r.headers["Content-Disposition"]
    assert (await transfer.http.get(transfer.base + link)).status == 404  # one use only
    assert (await transfer.download_link("rel")).status == 400
    link = (await (await transfer.download_link(path)).json())["url"]
    evil = await transfer.http.get(transfer.base + link, headers={"Host": "evil.example"})
    assert evil.status == 403


async def test_main_token_download_url_is_gone(transfer):
    path = str(transfer.world.plant("a/b.txt", "x"))
    # The wire contract is "not served by GET": the route takes POST only, so a GET is answered
    # 405 with `Allow: POST` (USER 2026-11-24: all findings fixed; F5).
    r = await transfer.http.get(transfer.url("/api/download", path=path))
    assert r.status == 405 and r.headers["Allow"] == "POST" and await r.read() != b"x"


async def test_upload_creates_relative_folders_and_asks_per_file(transfer):
    d = f"{transfer.home}/dest"
    rel = "proj/sub%20dir"
    assert (await transfer.upload(d, "f.txt", b"one", rel=rel)).status == 200
    assert rd(f"{d}/proj/sub dir/f.txt") == b"one"
    assert (await transfer.upload(d, "f.txt", b"two", rel=rel)).status == 409  # asks per file
    assert (await transfer.upload(d, "f.txt", b"two", rel=rel, overwrite=1)).status == 200
    assert rd(f"{d}/proj/sub dir/f.txt") == b"two"


async def test_upload_route_validates_rel(transfer):
    d = f"{transfer.home}/dest"
    for bad in ("..", "a/../b", "a//b", "./a", "a/%00"):
        assert (await transfer.upload(d, "a.txt", b"x", rel=bad)).status == 400, bad
    assert (await transfer.upload(d, "a.txt", b"x", rel="ok/deeper")).status == 200
    assert rd(f"{d}/ok/deeper/a.txt") == b"x"


async def test_mkdir_route_creates_empty_dropped_folders(transfer):
    d = f"{transfer.home}/dest"

    def mkdir(folder, rel):
        url = transfer.url("/api/mkdir", host=transfer.who, dir=folder, rel=rel)
        return transfer.http.post(url)

    assert (await mkdir(d, "proj/empty%20one")).status == 200
    assert os.path.isdir(f"{d}/proj/empty one")
    assert (await mkdir(d, "../x")).status == 400
    assert (await mkdir(f"{transfer.home}/nope", "a")).status == 404
