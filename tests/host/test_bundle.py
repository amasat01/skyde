"""The workspace bundle: export, open as a NEW workspace, and the refusals."""

import io
import json
import os
import subprocess
import zipfile

import aiohttp
import pytest
import pytest_asyncio
from deckapi import get_deck
from hosthelp import post, put, read

from tests.harness.hostproc import HostProcess


def git(folder, *args):
    """Run git in `folder` as an independent oracle of what the host committed."""
    return subprocess.run(
        ["git", "-C", str(folder), *args], capture_output=True, text=True, check=True
    ).stdout


def files_of(folder):
    """{relative path: bytes} of every file of a workspace except git's own."""
    found = {}
    for here, dirs, names in os.walk(folder):
        dirs[:] = [d for d in dirs if d != ".git"]
        for name in names:
            path = os.path.join(here, name)
            found[os.path.relpath(path, folder)] = read(path)
    return found


def rss_mb(pid):
    """The resident size of process `pid` in MB."""
    out = subprocess.run(["ps", "-o", "rss=", "-p", str(pid)], capture_output=True, text=True)
    return int(out.stdout.strip() or 0) / 1024


class Bundles:
    """A host on a workspace `talk` and the routes that export and open bundles."""

    def __init__(self, http, host, world, folder):
        """Keep the client, the host, the world and the workspace folder."""
        self.http, self.host, self.world, self.folder = http, host, world, folder
        self.base = f"http://127.0.0.1:{host.port}"

    def url(self, path):
        """`path` of the host with its token."""
        return f"{self.base}{path}?token={self.host.token}"

    def export(self):
        """POST for the open workspace's bundle; the response (stream it or read it)."""
        return self.http.post(self.url("/api/workspace/export"), headers={"Origin": self.base})

    async def exported(self):
        """The bytes of the bundle of the open workspace."""
        reply = await self.export()
        assert reply.status == 200
        return await reply.read()

    def open_bundle(self, bundle, into):
        """Ask the host to open `bundle` as a new workspace in `into`; `(status, reply)`."""
        return post(self.host, "/api/workspace/from-bundle", bundle=str(bundle), path=str(into))

    async def versions(self):
        """The `/api/versions` listing."""
        return await (await self.http.get(self.url("/api/versions"))).json()


@pytest_asyncio.fixture
async def bundles(workspace_hosted, hosting):
    """A `Bundles` over a new workspace with no saved version beyond the first."""
    world, _, _, folder = await workspace_hosted()
    async with aiohttp.ClientSession() as http:
        yield Bundles(http, hosting.last_host, world, folder)


async def make_source(bundles):
    """Two saved versions, cell outputs, a recorded target and a dirty tree in the workspace."""
    folder = bundles.folder
    put(f"{folder}/talk.md", "# One\n")
    put(f"{folder}/scripts/helper.py", "X = 1\n")
    reply = await bundles.http.post(bundles.url("/api/versions"), json={"name": "first"})
    assert reply.status == 200
    put(f"{folder}/assets/pic.bin", "\x00bytes")
    put(f"{folder}/.skyde/outputs.json", '{"a": []}')  # git-ignored: only the bundle can carry it
    manifest = json.loads(read(f"{folder}/.skyde/workspace.json"))
    manifest["target"] = {"host": "alpha", "path": "/remote/folder"}
    put(f"{folder}/.skyde/workspace.json", json.dumps(manifest))
    put(f"{folder}/talk.md", "# Two, not yet a version\n")
    return manifest


def zip_with(tmp_path, entries):
    """A zip of `entries` ({name: bytes or str}) at a new path."""
    path = tmp_path / "made.skydebundle"
    with zipfile.ZipFile(path, "w") as z:
        for name, content in entries.items():
            z.writestr(name, content)
    return path


async def test_a_bundle_round_trips_into_a_new_workspace_with_the_same_files_and_history(
    bundles, tmp_path
):
    source = await make_source(bundles)
    data = await bundles.exported()
    with zipfile.ZipFile(io.BytesIO(data)) as z:
        manifest = json.loads(z.read("manifest.json"))
        assert sorted(z.namelist()) == [
            "files/.skyde/outputs.json",
            "history.bundle",
            "manifest.json",
        ]
    assert manifest["format"] == 1 and manifest["id"] == source["id"]
    assert manifest["open"] == ["talk.md"] and manifest["created"].endswith("+00:00")
    assert manifest["contents"] == {"history": "history.bundle", "files": [".skyde/outputs.json"]}
    sent = files_of(bundles.folder)  # after the export: its automatic version is in the tree
    bundle = tmp_path / "talk.skydebundle"
    bundle.write_bytes(data)
    received = tmp_path / "received"
    status, reply = await bundles.open_bundle(bundle, received)
    assert status == 200, reply
    got = files_of(received)
    received_manifest = json.loads(got[".skyde/workspace.json"])
    assert received_manifest["id"] != source["id"]  # never shares a mirror
    assert received_manifest["target"] == {
        "host": "local",
        "path": None,
    }  # the sender's is not ours
    for rel in sent:
        if rel != ".skyde/workspace.json":
            assert got[rel] == sent[rel], rel  # same files, the carried outputs included
    assert git(received, "remote") == "" and git(received, "status", "--porcelain") == ""
    mine = git(bundles.folder, "log", "--topo-order", "--format=%H %s").splitlines()
    theirs = git(received, "log", "--topo-order", "--format=%H %s").splitlines()
    assert theirs[0].endswith("Open the bundle as a new workspace")
    assert theirs[1:] == mine  # the whole history, the export's automatic version included
    assert mine[0].endswith("Automatic version before export")  # the dirty tree is in the bundle
    assert git(received, "show", "HEAD~1:talk.md") == "# Two, not yet a version\n"
    assert received_manifest["kernel"] == source["kernel"]


class StartedOnBundle(HostProcess):
    """A host started as `skyde-host <bundle> --into <folder>`."""

    def __init__(self, world, bundle, into):
        """Prepare a host that opens `bundle` as a new workspace in `into` before it serves."""
        super().__init__(world, bundle)
        self.into = into

    def argv(self):
        """The usual command line with `--into` before the bundle."""
        *options, bundle = super().argv()
        return [*options, "--into", str(self.into), bundle]


async def test_a_host_started_on_a_bundle_with_into_serves_the_new_workspace(bundles, tmp_path):
    await make_source(bundles)
    bundle = tmp_path / "talk.skydebundle"
    bundle.write_bytes(await bundles.exported())
    received = tmp_path / "received"
    async with StartedOnBundle(bundles.world, bundle, received) as host:
        url = f"http://127.0.0.1:{host.port}/api/open?token={host.token}"
        info = await (await bundles.http.get(url)).json()
    manifest = json.loads(read(f"{received}/.skyde/workspace.json"))
    assert info["workspace"]["id"] == manifest["id"]  # the host serves the folder it made
    assert git(received, "log", "-1", "--format=%s").strip() == "Open the bundle as a new workspace"


async def test_a_bundle_without_into_is_refused_by_name_and_no_host_starts(bundles, tmp_path):
    bundle = tmp_path / "talk.skydebundle"
    bundle.write_bytes(await bundles.exported())
    done = subprocess.run(
        [*HostProcess(bundles.world).argv(), str(bundle)],
        capture_output=True,
        text=True,
        timeout=30,
    )
    assert done.returncode == 1
    assert "name its folder with --into" in done.stderr


async def test_a_bundle_of_an_unknown_format_is_refused_by_name(bundles, tmp_path):
    path = zip_with(tmp_path, {"manifest.json": json.dumps({"format": 2})})
    status, reply = await bundles.open_bundle(path, tmp_path / "into")
    assert status == 409 and "unknown bundle format 2" in str(reply)
    assert not (tmp_path / "into").exists()


async def test_a_file_that_is_not_a_bundle_and_a_zip_without_a_manifest_are_refused(
    bundles, tmp_path
):
    (tmp_path / "plain.txt").write_text("hello")
    status, reply = await bundles.open_bundle(tmp_path / "plain.txt", tmp_path / "into")
    assert status == 409 and "is not a workspace bundle" in str(reply)
    path = zip_with(tmp_path, {"history.bundle": "x"})
    status, reply = await bundles.open_bundle(path, tmp_path / "into")
    assert status == 409 and "no readable manifest.json" in str(reply)


@pytest.mark.parametrize("name", ["../escape.txt", "/etc/escape", "files/../../escape"])
async def test_an_entry_that_would_leave_the_target_folder_is_refused_before_anything_is_made(
    bundles, tmp_path, name
):
    path = zip_with(tmp_path, {"manifest.json": "{}", name: "evil"})
    status, reply = await bundles.open_bundle(path, tmp_path / "into")
    assert status == 409 and "entry that leaves its folder" in str(reply)
    assert not (tmp_path / "into").exists() and not (tmp_path / "escape.txt").exists()


async def test_a_manifest_that_lists_a_file_outside_the_folder_is_refused(bundles, tmp_path):
    await make_source(bundles)
    with zipfile.ZipFile(io.BytesIO(await bundles.exported())) as z:
        entries = {name: z.read(name) for name in z.namelist()}
    manifest = json.loads(entries["manifest.json"])
    manifest["contents"]["files"] = ["/tmp/evil"]
    entries["manifest.json"] = json.dumps(manifest)
    status, reply = await bundles.open_bundle(zip_with(tmp_path, entries), tmp_path / "into")
    assert status == 409 and "lists a file it cannot hold" in str(reply)


async def test_a_target_folder_that_is_not_empty_is_refused_and_left_alone(bundles, tmp_path):
    await make_source(bundles)
    bundle = tmp_path / "talk.skydebundle"
    bundle.write_bytes(await bundles.exported())
    put(str(tmp_path / "busy" / "mine.txt"), "keep")
    status, reply = await bundles.open_bundle(bundle, tmp_path / "busy")
    assert status == 409 and "is not an empty folder" in str(reply)
    assert os.listdir(tmp_path / "busy") == ["mine.txt"]
    (tmp_path / "empty-is-fine").mkdir()  # an existing empty folder is fine
    status, _ = await bundles.open_bundle(bundle, tmp_path / "empty-is-fine")
    assert status == 200 and (tmp_path / "empty-is-fine" / "talk.md").is_file()


async def test_the_routes_export_a_workspace_and_open_a_bundle_without_carrying_trust(
    bundles, tmp_path
):
    exported = await bundles.export()
    assert exported.status == 200
    assert 'filename="talk.skydebundle"' in exported.headers["Content-Disposition"]
    bundle = tmp_path / "talk.skydebundle"
    bundle.write_bytes(await exported.read())
    body = {"bundle": str(bundle), "path": str(tmp_path / "opened")}
    route = bundles.url("/api/workspace/from-bundle")
    assert (await bundles.http.post(route, json=body)).status == 403  # Origin required
    opened = await bundles.http.post(route, json=body, headers={"Origin": bundles.base})
    assert opened.status == 200 and await opened.json() == {"ok": True, "open": ["talk.md"]}
    reply = await get_deck(bundles.http, bundles.url("/api/deck"))
    assert "theme_untrusted" not in reply
    source_id = json.loads(read(f"{bundles.folder}/.skyde/workspace.json"))["id"]
    assert reply["workspace"]["id"] != source_id
    status, text = await bundles.open_bundle(bundle, tmp_path / "opened")
    assert status == 409 and "not an empty folder" in str(text)
    assert await (await bundles.export()).read()  # the opened workspace exports too
    trusted = [n for _, _, names in os.walk(bundles.world.path(".cache")) for n in names]
    assert "trust.json" not in trusted  # nothing trusted by opening


async def test_only_a_workspace_exports_a_bundle(hosting):
    await hosting.start("local")
    host = hosting.last_host
    async with aiohttp.ClientSession() as http:
        route = f"http://127.0.0.1:{host.port}/api/workspace/export?token={host.token}"
        reply = await http.post(route, headers={"Origin": f"http://127.0.0.1:{host.port}"})
        assert reply.status == 409 and "only a workspace" in await reply.text()


async def test_exporting_and_opening_a_workspace_with_a_big_file_keeps_memory_flat(
    bundles, tmp_path
):
    big = 64 << 20
    with open(f"{bundles.folder}/assets/big.bin", "wb") as f:
        for _ in range(big >> 20):
            f.write(os.urandom(1 << 20))  # incompressible: the zip and the bundle are as big
    pid, bundle = bundles.host.pid, tmp_path / "big.skydebundle"
    start = rss_mb(pid)
    peak = start
    reply = await bundles.export()
    assert reply.status == 200
    with open(bundle, "wb") as out:
        async for chunk in reply.content.iter_chunked(1 << 20):
            out.write(chunk)
            peak = max(peak, rss_mb(pid))
    exported_growth = peak - start
    assert bundle.stat().st_size > big  # the file really is in the bundle
    status, _ = await bundles.open_bundle(bundle, tmp_path / "received")
    opened_growth = rss_mb(pid) - start
    assert status == 200 and os.path.getsize(f"{tmp_path}/received/assets/big.bin") == big
    # a buffering host grows by the size of the file; a streaming one by a few chunks
    assert exported_growth < 40 and opened_growth < 40, (exported_growth, opened_growth)


async def test_a_deck_name_with_a_quote_cannot_break_the_download_header(bundles):
    folder = bundles.folder
    os.rename(f"{folder}/talk.md", f'{folder}/a"b.md')  # a workspace opened from a foreign folder
    manifest = json.loads(read(f"{folder}/.skyde/workspace.json"))
    manifest["open"] = ['a"b.md']
    put(f"{folder}/.skyde/workspace.json", json.dumps(manifest))
    status, _ = await post(bundles.host, "/api/workspace/open", path=folder)
    assert status == 200
    exported = await bundles.export()
    assert exported.status == 200
    assert exported.headers["Content-Disposition"] == 'attachment; filename="a_b.skydebundle"'
    await exported.read()
