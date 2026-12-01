"""The editor's and the Search view's file operations on both roots, over local and ssh targets."""

import asyncio
import hashlib
import json
import os
import stat

import pytest
from hosthelp import connect, files_under, put, read, silent

KINDS = ["local", "ssh"]
WATCH_WAIT = 12  # seconds: more than the slowest check interval (target roots poll every 2 s)


def sha(data):
    """The SHA-256 of `data`, the oracle for every hash the host reports."""
    return hashlib.sha256(data.encode() if isinstance(data, str) else data).hexdigest()


async def refused(page, op, message, **fields):
    """Send `op`; the host answers an `error` event for `op` whose `msg` contains `message`."""
    await page.op(op=op, **fields)
    event = await page.wait("error", op=op)
    assert message in event["msg"], event
    return event


async def changes(page, count):
    """The next `count` `file_changed` events."""
    return [await page.wait("file_changed", timeout=WATCH_WAIT) for _ in range(count)]


# ---- workspace root: list and read


async def test_the_workspace_root_lists_and_reads_with_a_hash(workspace_hosted):
    _, page, _, folder = await workspace_hosted()
    put(f"{folder}/notes/a.py", "x = 1\n")
    await page.op(op="list_dir", root="workspace", path="", tag="t")
    top = await page.wait("dir", tag="t")
    assert top["root"] == "workspace" and top["path"] == ""
    assert {"name": "notes", "dir": True} in top["entries"]
    await page.op(op="list_dir", root="workspace", path="notes")
    sub = await page.wait("dir", path="notes")
    # the absolute folder rides on every listing, so the page can upload and drag out of it
    assert sub["parent"] == "" and sub["folder"] == top["folder"] == folder
    await page.op(op="read_file", root="workspace", path="notes/a.py")
    ev = await page.wait("file", path="notes/a.py")
    assert (ev["root"], ev["text"], ev["size"], ev["hash"]) == (
        "workspace",
        "x = 1\n",
        6,
        sha("x = 1\n"),
    )


async def test_the_workspace_root_refuses_paths_outside_it_by_name(workspace_hosted):
    world, page, _, folder = await workspace_hosted()
    outside = world.plant("secret.txt", "s")
    os.symlink(world.home, f"{folder}/escape")
    for bad in ("../../secret.txt", str(outside), "escape/secret.txt"):
        await refused(
            page, "read_file", f"{bad}: outside the workspace folder", root="workspace", path=bad
        )
        await refused(
            page,
            "write_file",
            "outside the workspace folder",
            root="workspace",
            path=bad,
            text="x",
            base=None,
        )
    await refused(page, "list_dir", "outside the workspace folder", root="workspace", path="..")
    put(f"{folder}/blob", b"a\0b")
    await refused(page, "read_file", "not a text file: blob", root="workspace", path="blob")


async def test_the_workspace_root_needs_an_open_folder(hosting):
    _, page, _, _ = await hosting.start("local", deck=False)
    await refused(page, "list_dir", "no folder is open", root="workspace", path="")
    await refused(
        page, "write_file", "no folder is open", root="workspace", path="a", text="x", base=None
    )
    await refused(page, "search_files", "no folder is open", root="workspace", q="x")


async def test_a_root_the_host_does_not_know_is_refused_by_name(hosted):
    _, page, _ = await hosted("local")
    await refused(page, "list_dir", "unknown root 'elsewhere'", root="elsewhere")


# ---- write_file


async def test_a_workspace_write_is_atomic_keeps_its_mode_and_refuses_a_stale_base(
    workspace_hosted,
):
    _, page, _, folder = await workspace_hosted()
    path = f"{folder}/a.sh"

    async def write(rel, text, base):
        await page.op(op="write_file", root="workspace", path=rel, text=text, base=base)

    await write("a.sh", "one\n", None)  # new: base null
    assert await page.wait("file_saved") == {
        "ev": "file_saved",
        "root": "workspace",
        "path": "a.sh",
        "hash": sha("one\n"),
    }
    os.chmod(path, 0o755)
    await write("a.sh", "two\n", sha("one\n"))
    await page.wait("file_saved", hash=sha("two\n"))
    assert read(path).decode() == "two\n" and stat.S_IMODE(os.stat(path).st_mode) == 0o755
    assert [n for n in os.listdir(folder) if n.startswith(".skyde-save")] == []
    for rel, base in (("a.sh", sha("one\n")), ("a.sh", None), ("gone.py", sha("x"))):
        # a stale base, a file that exists while base says new, a base naming a missing file
        await write(rel, "three\n", base)
        stale = await page.wait("error", op="write_file", path=rel)
        # the refusal names the request's file, so a page with several saves in flight can tell
        # which one failed
        assert f"{rel}: changed on disk" in stale["msg"] and stale["root"] == "workspace"
    assert read(path).decode() == "two\n"


async def test_a_workspace_write_reaches_the_host_mirror(workspace_hosted):
    world, page, target, folder = await workspace_hosted("ssh")
    await connect(page, target)
    workspace_id = json.loads(world.read("talk/.skyde/workspace.json"))["id"]
    mirror = f"{world.home}/.skyde/mirrors/{workspace_id}"
    os.makedirs(f"{folder}/sub")
    await page.op(op="write_file", root="workspace", path="sub/x.txt", text="hi\n", base=None)
    await page.wait("file_saved", path="sub/x.txt")
    assert "sub/x.txt" in files_under(mirror)
    assert read(f"{mirror}/sub/x.txt").decode() == "hi\n"


@pytest.mark.parametrize("kind", KINDS)
async def test_a_target_write_creates_replaces_and_refuses_a_stale_base(hosted, kind):
    world, page, target = await hosted(kind)
    home = str(world.home)
    os.makedirs(f"{home}/proj")
    at_proj = {**target, "cwd": f"{home}/proj"}
    text = "no trailing newline, café\n\n  tail"

    async def write(path, text, base, where=at_proj):
        await page.op(op="write_file", root="target", target=where, path=path, text=text, base=base)

    await write("m.py", text, None)
    assert (await page.wait("file_saved"))["hash"] == sha(text)
    assert read(f"{home}/proj/m.py").decode() == text
    os.chmod(f"{home}/proj/m.py", 0o750)
    await write("m.py", "v2", sha(text))
    await page.wait("file_saved", hash=sha("v2"))
    assert stat.S_IMODE(os.stat(f"{home}/proj/m.py").st_mode) == 0o750
    assert [n for n in os.listdir(f"{home}/proj") if "skyde-save" in n] == []
    for base in (sha(text), None):
        await write("m.py", "v3", base)
        stale = await page.wait("error", op="write_file", path="m.py")
        assert "m.py: changed on disk" in stale["msg"]
    await write("nodir/n.py", "x", None)
    gone = await page.wait("error", op="write_file", path="nodir/n.py")
    assert "nodir/n.py: folder not found on the host" in gone["msg"]
    await write("proj", "x", None, {**target, "cwd": home})
    assert "proj: is a folder" in (await page.wait("error", op="write_file", path="proj"))["msg"]
    assert read(f"{home}/proj/m.py").decode() == "v2"
    # the read's hash is the write's base
    await page.op(op="read_file", target=at_proj, path="m.py")
    ev = await page.wait("file", path="m.py")
    assert ev["hash"] == sha("v2") and ev["root"] == "target"


# ---- watch_files


async def test_a_workspace_watch_reports_a_change_a_deletion_and_nothing_else(workspace_hosted):
    _, page, _, folder = await workspace_hosted()
    put(f"{folder}/a.txt", "1")
    put(f"{folder}/b.txt", "1")
    await page.op(op="watch_files", root="workspace", paths=["a.txt", "b.txt", "late.txt"])
    await silent(page, "file_changed", 1.5)  # untouched: silent
    put(f"{folder}/a.txt", "22")
    os.remove(f"{folder}/b.txt")
    put(f"{folder}/late.txt", "new")
    found = {e["path"]: e["hash"] for e in await changes(page, 3)}
    assert found == {"a.txt": sha("22"), "b.txt": None, "late.txt": sha("new")}
    await page.op(op="watch_files", root="workspace", paths=[])
    put(f"{folder}/a.txt", "333")
    await silent(page, "file_changed", 1.5)  # a stopped set reports nothing


async def test_our_own_save_is_not_reported_as_a_change(workspace_hosted):
    _, page, _, folder = await workspace_hosted()
    put(f"{folder}/a.txt", "1")
    await page.op(op="watch_files", root="workspace", paths=["a.txt"])
    await page.op(op="write_file", root="workspace", path="a.txt", text="2", base=sha("1"))
    await page.wait("file_saved", path="a.txt")
    await silent(page, "file_changed", 1.5)
    await page.op(op="watch_files", root="workspace", paths=[])


async def test_two_overlapping_watch_calls_on_one_root_leave_one_poller(workspace_hosted):
    _, page, _, folder = await workspace_hosted()
    put(f"{folder}/a.txt", "1")
    for _ in range(2):
        await page.op(op="watch_files", root="workspace", paths=["a.txt"])
    await asyncio.sleep(1.0)  # both calls are in, and a first check has taken the baseline
    put(f"{folder}/a.txt", "22")
    assert (await changes(page, 1))[0]["hash"] == sha("22")
    await silent(page, "file_changed", 1.5)  # two pollers would report the change twice
    await page.op(op="watch_files", root="workspace", paths=[])


@pytest.mark.parametrize("kind", KINDS)
async def test_a_target_watch_reports_a_change_and_a_deletion(hosted, kind):
    world, page, target = await hosted(kind)
    home = str(world.home)
    put(f"{home}/a.txt", "1")
    put(f"{home}/it's b.txt", "1")
    at_home = {**target, "cwd": home}
    paths = ["a.txt", "it's b.txt", "~/missing.txt"]
    await connect(page, target)  # a target watch checks only the connected host
    await page.op(op="watch_files", root="target", target=at_home, paths=paths)
    await silent(page, "file_changed", 3)  # untouched: silent
    put(f"{home}/a.txt", "22")
    os.remove(f"{home}/it's b.txt")
    found = {e["path"]: e["hash"] for e in await changes(page, 2)}
    assert found == {"a.txt": sha("22"), "it's b.txt": None}
    await page.op(op="watch_files", root="target", target=at_home, paths=[])


async def test_a_target_watch_waits_for_the_connection_without_opening_one(hosted):
    world, page, target = await hosted("ssh")
    home = str(world.home)
    put(f"{home}/a.txt", "1")
    at_home = {**target, "cwd": home}
    await page.op(op="watch_files", root="target", target=at_home, paths=["a.txt"])
    await silent(page, "file_changed", 5)  # several intervals while disconnected
    # no connection was opened for the watch: the page was neither asked to authenticate nor
    # told of a failure
    assert not [e for e in page.events if e["ev"] in ("auth_prompt", "error")]
    await connect(page, target)
    await asyncio.sleep(3)  # a check takes the baseline
    put(f"{home}/a.txt", "22")
    assert (await changes(page, 1))[0]["hash"] == sha("22")
    await page.op(op="watch_files", root="target", target=at_home, paths=[])


async def test_a_connect_that_replaces_a_live_one_keeps_the_workspace_watch(workspace_hosted):
    _, page, target, folder = await workspace_hosted()
    put(f"{folder}/a.txt", "1")
    await connect(page, target)
    await page.op(op="watch_files", root="workspace", paths=["a.txt"])
    await silent(page, "file_changed", 1.5)
    await connect(page, target)  # a second connect replaces the live connection
    put(f"{folder}/a.txt", "22")
    assert (await changes(page, 1))[0]["hash"] == sha("22")
    await page.op(op="watch_files", root="workspace", paths=[])


async def test_a_watch_set_is_capped_and_ends_with_the_connection(workspace_hosted):
    _, page, _, folder = await workspace_hosted()
    paths = [f"f{i}" for i in range(21)]
    await refused(page, "watch_files", "at most 20 files", root="workspace", paths=paths)
    put(f"{folder}/a", "1")
    await page.op(op="watch_files", root="workspace", paths=["a"])
    await page.op(op="disconnect")
    # the state says disconnected only after the disconnect hooks stopped the watches: a change
    # made before that is a change the watch still rightly reports
    await page.wait("state", conn="disconnected")
    put(f"{folder}/a", "22")
    await silent(page, "file_changed", 1.5)


# ---- search_files


def lay_out_searchable(root):
    """Files a search must find or skip."""
    put(f"{root}/src/a.py", "alpha\nBeta here\nalpha again\n")
    put(f"{root}/.git/config", "alpha in git\n")
    put(f"{root}/node_modules/p/i.js", "alpha in modules\n")
    put(f"{root}/__pycache__/c.txt", "alpha cache\n")
    put(f"{root}/.skyde/renders/1.txt", "alpha render\n")
    put(f"{root}/bin.dat", b"alpha\0binary")
    put(f"{root}/huge.txt", "alpha\n" + "x" * (1 << 20))


@pytest.mark.parametrize("kind", KINDS)
async def test_a_target_search_skips_what_the_mirror_and_trust_skip(hosted, kind):
    world, page, target = await hosted(kind)
    lay_out_searchable(f"{world.home}/proj")
    at_proj = {**target, "cwd": f"{world.home}/proj"}
    await page.op(op="search_files", root="target", target=at_proj, q="alpha", tag="s1")
    ev = await page.wait("search", tag="s1")
    assert ev["matches"] == [
        {"path": "src/a.py", "line": 1, "text": "alpha"},
        {"path": "src/a.py", "line": 3, "text": "alpha again"},
    ]
    assert (ev["root"], ev["q"], ev["truncated"]) == ("target", "alpha", False)
    await page.op(op="search_files", root="target", target=at_proj, q="BETA", tag="s2")
    assert [m["text"] for m in (await page.wait("search", tag="s2"))["matches"]] == ["Beta here"]
    await page.op(op="search_files", root="target", target=at_proj, q="BETA", case=True, tag="s3")
    assert (await page.wait("search", tag="s3"))["matches"] == []


async def test_a_workspace_search_skips_the_same_files_and_caps_its_matches(workspace_hosted):
    _, page, _, folder = await workspace_hosted()
    lay_out_searchable(folder)
    await page.op(op="search_files", root="workspace", q="alpha", tag="s1")
    assert (await page.wait("search", tag="s1"))["matches"] == [
        {"path": "src/a.py", "line": 1, "text": "alpha"},
        {"path": "src/a.py", "line": 3, "text": "alpha again"},
    ]
    put(f"{folder}/many.txt", "hit\n" * 250)
    await page.op(op="search_files", root="workspace", q="hit", tag="s2")
    ev = await page.wait("search", tag="s2")
    assert len(ev["matches"]) == 200 and ev["truncated"] is True
    await refused(page, "search_files", "the query is empty", root="workspace", q="")


@pytest.mark.parametrize("kind", KINDS)
async def test_a_target_search_caps_its_matches(hosted, kind):
    world, page, target = await hosted(kind)
    put(f"{world.home}/many.txt", "hit\n" * 250)
    at_home = {**target, "cwd": str(world.home)}
    await page.op(op="search_files", root="target", target=at_home, q="hit")
    ev = await page.wait("search")
    assert len(ev["matches"]) == 200 and ev["truncated"] is True


async def test_a_refused_read_names_the_request_so_a_page_can_match_it(workspace_hosted):
    _, page, _, _ = await workspace_hosted()
    await page.op(op="read_file", root="workspace", path="no.txt", tag="t2")
    missing = await page.wait("error", op="read_file")
    assert (missing["path"], missing["tag"]) == ("no.txt", "t2")
