"""The workspace folder: create, open, sidecars in .skyde, versions as git commits."""

import json
import os
import subprocess
import uuid

import aiohttp
import pytest_asyncio
from deckapi import get_deck, put_comments, save_deck
from hosthelp import post, put, read


def git(folder, *args):
    """Run git in `folder` as an independent oracle of what the host committed."""
    return subprocess.run(
        ["git", "-C", str(folder), *args], capture_output=True, text=True, check=True
    ).stdout


class Served:
    """A host opened on a new workspace `talk`, and an HTTP client for it."""

    def __init__(self, http, host, world, folder):
        """Keep the client, the host, the world and the workspace folder."""
        self.http, self.host, self.world, self.folder = http, host, world, folder
        self.base = f"http://127.0.0.1:{host.port}"
        self.deck = os.path.join(folder, "talk.md")

    def url(self, path):
        """`path` of the host with its token."""
        return f"{self.base}{path}?token={self.host.token}"

    async def versions(self):
        """The `/api/versions` listing."""
        return await (await self.http.get(self.url("/api/versions"))).json()

    def save_version(self, **body):
        """POST a version of the working tree."""
        return self.http.post(self.url("/api/versions"), json=body)


@pytest_asyncio.fixture
async def served(workspace_hosted, hosting):
    """A `Served` over a new workspace."""
    world, _, _, folder = await workspace_hosted()
    async with aiohttp.ClientSession() as http:
        yield Served(http, hosting.last_host, world, folder)


@pytest_asyncio.fixture
async def bare(hosting):
    """`(client, host, world)` of a host started with no deck."""
    world, _, _, _ = await hosting.start("local", deck=False)
    async with aiohttp.ClientSession() as http:
        yield http, hosting.last_host, world


async def test_create_writes_the_layout_and_the_first_version(served):
    folder = served.folder
    assert sorted(os.listdir(folder)) == [
        ".git",
        ".gitignore",
        ".skyde",
        "README.md",
        "assets",
        "scripts",
        "talk.md",
    ]
    manifest = json.loads(read(f"{folder}/.skyde/workspace.json"))
    assert manifest == {
        "format": 1,
        "id": manifest["id"],
        "open": ["talk.md"],
        "target": {"host": "local", "path": None},
        "kernel": {"cwd": "target"},
    }
    assert str(uuid.UUID(manifest["id"])) == manifest["id"]
    assert git(folder, "branch", "--show-current").strip() == "main"
    assert git(folder, "remote").strip() == ""
    assert git(folder, "log", "--format=%s").splitlines() == ["Create the workspace"]
    assert git(folder, "status", "--porcelain") == ""
    assert "scripts/" in read(f"{folder}/README.md").decode()
    assert (await served.versions())["versions"][0]["name"] == "Create the workspace"


async def test_create_refuses_a_busy_folder_a_bad_name_and_a_missing_git(bare, hosting, tmp_path):
    _, host, world = bare
    world.plant("full/x", "")
    for path, reason in (
        (world.path("full"), "is not an empty folder"),
        (world.path(".hidden"), "cannot name a workspace"),
    ):
        status, reply = await post(host, "/api/workspace", path=str(path))
        assert status == 409 and reason in str(reply), reply
    # a host that finds no git on its PATH
    no_git = tmp_path / "empty-path"
    no_git.mkdir()
    world, _, _, _ = await hosting.start("local", deck=False, env={"PATH": str(no_git)})
    status, reply = await post(hosting.last_host, "/api/workspace", path=str(world.path("fresh")))
    assert status == 409 and "git is not installed on this Mac" in str(reply)
    assert not world.path("fresh").exists()


async def test_open_refuses_what_is_not_a_complete_workspace(served):
    status, reply = await post(served.host, "/api/workspace/open", path=str(served.world.home))
    assert status == 409 and "is not a workspace" in str(reply)
    os.remove(served.deck)
    status, reply = await post(served.host, "/api/workspace/open", path=served.folder)
    assert status == 409 and "the open document talk.md is missing" in str(reply)


async def test_a_workspace_of_an_earlier_release_is_opened_with_its_sidecars_renamed(served):
    folder = served.folder
    os.rename(f"{folder}/.skyde", f"{folder}/.mv")
    with open(f"{folder}/.gitignore", "w") as f:
        f.write(".mv/outputs.json\n.mv/renders/\n.versions/\n")
    status, reply = await post(served.host, "/api/workspace/open", path=folder)
    assert status == 200 and reply["open"] == ["talk.md"]
    assert os.path.isfile(f"{folder}/.skyde/workspace.json") and not os.path.exists(f"{folder}/.mv")
    assert read(f"{folder}/.gitignore") == b".skyde/outputs.json\n.skyde/renders/\n.versions/\n"
    assert git(folder, "check-ignore", ".skyde/outputs.json").strip() == ".skyde/outputs.json"


async def test_a_workspace_deck_keeps_its_sidecars_in_dot_skyde(served):
    http, folder = served.http, served.folder
    reply = await get_deck(http, served.url("/api/deck"))
    manifest = json.loads(read(f"{folder}/.skyde/workspace.json"))
    assert reply["path"] == "talk.md" and reply["workspace"]["id"] == manifest["id"]
    body = {"text": "# New\n", "outputs": {"a": []}, "version": reply["version"]}
    assert (await save_deck(http, served.url("/api/deck"), body=body)).status == 200
    comments = {"comments": {"s1": [{"id": "k"}]}, "version": "new"}
    assert (await put_comments(http, served.url("/api/comments"), body=comments)).status == 200
    assert json.loads(read(f"{folder}/.skyde/outputs.json")) == {"a": []}
    assert json.loads(read(f"{folder}/.skyde/comments.json")) == {"s1": [{"id": "k"}]}
    assert not os.path.exists(served.deck + ".outputs.json")
    # the outputs cache is git-ignored, the comments are committed
    assert git(folder, "status", "--porcelain").split() == [
        "M",
        "talk.md",
        "??",
        ".skyde/comments.json",
    ]


async def test_a_plain_deck_has_no_workspace_and_no_versions(hosting):
    await hosting.start("local")
    host = hosting.last_host
    base, token = f"http://127.0.0.1:{host.port}", host.token
    async with aiohttp.ClientSession() as http:
        assert "workspace" not in await get_deck(http, f"{base}/api/deck?token={token}")
        for call in (
            http.get(f"{base}/api/versions?token={token}"),
            http.post(f"{base}/api/versions?token={token}", json={}),
        ):
            assert (await call).status == 409


async def test_save_version_lists_in_topo_order_and_reads_read_only(served):
    http, folder = served.http, served.folder
    assert (await (await served.save_version()).json())["id"] is None
    texts = {}
    for n in (1, 2):
        put(served.deck, f"# v{n}\n")
        reply = await (await served.save_version(name=f"  second\n{n} ")).json()
        texts[reply["id"]] = f"# v{n}\n"
    listing = await served.versions()
    assert listing["dirty"] is False
    assert [v["name"] for v in listing["versions"]] == [
        "second 2",
        "second 1",
        "Create the workspace",
    ]
    assert [v["id"] for v in listing["versions"]] == git(
        folder, "log", "--topo-order", "--format=%H"
    ).split()
    for commit, text in texts.items():
        reply = await (await http.get(served.url(f"/api/versions/{commit}"))).json()
        assert reply == {"text": text}
    assert git(folder, "show", "HEAD:talk.md") == "# v2\n"
    put(served.deck, "# unsaved\n")
    assert (await served.versions())["dirty"] is True
    for bad in ("main", "0" * 40, "../x"):
        assert (await http.get(served.url(f"/api/versions/{bad}"))).status in (404, 409)


async def test_the_automatic_version_is_named_and_skipped_when_clean(served):
    assert (await (await served.save_version(auto=True)).json())["id"] is None
    put(served.deck, "# changed\n")
    await served.save_version(auto=True)
    subject = git(served.folder, "log", "-1", "--format=%s").strip()
    assert subject == "Automatic version before presenting"


async def test_restore_saves_a_dirty_tree_first_then_adds_a_version_and_never_rewinds(served):
    http, folder = served.http, served.folder
    put(served.deck, "# one\n")
    put(f"{folder}/scripts/helper.py", "X = 1\n")
    first = (await (await served.save_version(name="one")).json())["id"]
    put(served.deck, "# two\n")
    os.unlink(f"{folder}/scripts/helper.py")
    put(f"{folder}/scripts/later.py", "Y = 2\n")
    await served.save_version(name="two")
    put(served.deck, "# unsaved\n")  # dirty when the restore starts
    reply = await (await http.post(served.url(f"/api/versions/{first}/restore"))).json()
    assert reply["ok"] and reply["id"] == git(folder, "rev-parse", "HEAD").strip()
    assert read(served.deck).decode() == "# one\n"
    assert read(f"{folder}/scripts/helper.py").decode() == "X = 1\n"
    assert not os.path.exists(f"{folder}/scripts/later.py")
    names = git(folder, "log", "--topo-order", "--format=%s").splitlines()
    assert names[:2] == [
        f"Restore {first[:8]}: one",
        f"Automatic version before restoring {first[:8]}",
    ]
    assert names[2:] == ["two", "one", "Create the workspace"]  # nothing was rewound
    assert git(folder, "show", "HEAD~1:talk.md") == "# unsaved\n"
    again = await (await http.post(served.url(f"/api/versions/{first}/restore"))).json()
    assert again["id"] is None  # already equal: no empty version


async def test_create_and_open_from_a_page_that_started_without_a_deck(bare):
    http, host, world = bare
    base = f"http://127.0.0.1:{host.port}"
    body = {"path": str(world.path("made"))}
    route = f"{base}/api/workspace?token={host.token}"
    assert (await http.post(route, json=body)).status == 403  # no Origin
    made = await http.post(route, json=body, headers={"Origin": base})
    assert made.status == 200 and await made.json() == {"ok": True, "open": ["made.md"]}
    assert (await get_deck(http, f"{base}/api/deck?token={host.token}"))["path"] == "made.md"
    status, reply = await post(host, "/api/workspace", **body)
    assert status == 409 and "not an empty folder" in str(reply)
    assert (await post(host, "/api/workspace/open", **body))[0] == 200
    status, reply = await post(host, "/api/workspace/open", path=str(world.path("nope")))
    assert status == 409 and "is not a workspace" in str(reply)


def rewrite_manifest(folder, change):
    """Apply `change(manifest)` to the workspace.json in `folder`."""
    path = os.path.join(folder, ".skyde", "workspace.json")
    manifest = json.loads(read(path))
    change(manifest)
    put(path, json.dumps(manifest))


async def open_documents(served):
    """The `/api/open` answer after opening the workspace folder again."""
    status, _ = await post(served.host, "/api/workspace/open", path=served.folder)
    assert status == 200
    return await (await served.http.get(served.url("/api/open"))).json()


async def test_a_manifest_that_names_a_deck_is_read_as_one_open_document(served):
    rewrite_manifest(served.folder, lambda m: m.update(deck=m.pop("open")[0]))
    assert (await open_documents(served))["open"] == ["talk.md"]


async def test_a_workspace_may_open_no_document_and_the_host_serves_it(served):
    os.remove(served.deck)
    rewrite_manifest(served.folder, lambda m: m.update(open=[]))
    answer = await open_documents(served)
    manifest = json.loads(read(f"{served.folder}/.skyde/workspace.json"))
    assert answer["open"] == [] and answer["workspace"]["id"] == manifest["id"]
