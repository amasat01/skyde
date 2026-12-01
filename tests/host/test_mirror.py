"""The one-way mirror of a workspace on a remote kernel's host."""

import hashlib
import json
import os

import aiohttp
from deckapi import get_deck, save_deck
from hosthelp import connect, files_under, put, read


def sha(text):
    """The SHA-256 of `text`, the base a `write_file` names."""
    return hashlib.sha256(text.encode()).hexdigest()


async def mirrored(workspace_hosted):
    """`(world, page, target, workspace folder, mirror folder on the host)` over ssh."""
    world, page, target, folder = await workspace_hosted("ssh")
    workspace_id = json.loads(read(f"{folder}/.skyde/workspace.json"))["id"]
    mirror = f"{os.path.realpath(world.home)}/.skyde/mirrors/{workspace_id}"
    return world, page, target, folder, mirror


async def save(page, folder, rel, text):
    """Write `text` to workspace file `rel` through `write_file`, which pushes the mirror."""
    path = os.path.join(folder, rel)
    base = hashlib.sha256(read(path)).hexdigest() if os.path.exists(path) else None
    await page.op(op="write_file", root="workspace", path=rel, text=text, base=base)
    await page.wait("file_saved", path=rel)


def mirror_events(page):
    """The `mirror` events the page has received."""
    return [e for e in page.events if e["ev"] == "mirror"]


async def test_the_first_connect_mirrors_everything_but_git_and_the_caches(workspace_hosted):
    _, page, target, folder, mirror = await mirrored(workspace_hosted)
    put(f"{folder}/assets/pic.bin", bytes(range(256)) * 3)  # not valid text
    put(f"{folder}/.skyde/outputs.json", "{}")
    put(f"{folder}/.skyde/renders/1.png", b"png")
    await connect(page, target)
    assert files_under(mirror) == [
        ".gitignore",
        ".skyde/workspace.json",
        "README.md",
        "assets/.gitkeep",
        "assets/pic.bin",
        "scripts/.gitkeep",
        "talk.md",
    ]
    assert ".git" not in os.listdir(mirror)
    assert not os.path.exists(f"{mirror}/.skyde/outputs.json")
    assert not os.path.exists(f"{mirror}/.skyde/renders")
    assert read(f"{mirror}/assets/pic.bin") == bytes(range(256)) * 3
    assert read(f"{mirror}/talk.md") == b"# talk\n"
    assert not mirror_events(page)  # nothing was replaced


async def test_a_save_sends_the_changed_files_only(workspace_hosted):
    _, page, target, folder, mirror = await mirrored(workspace_hosted)
    await connect(page, target)

    def stamps():
        return {name: os.stat(f"{mirror}/{name}").st_mtime_ns for name in files_under(mirror)}

    before = stamps()
    await save(page, folder, "talk.md", "# edited\n")
    await save(page, folder, "scripts/helper.py", "X = 1\n")
    assert read(f"{mirror}/talk.md") == b"# edited\n"
    assert read(f"{mirror}/scripts/helper.py") == b"X = 1\n"
    after = stamps()
    changed = {name for name in after if before.get(name) != after[name]}
    assert changed == {"talk.md", "scripts/helper.py"}  # every other file was left alone
    await save(page, folder, "talk.md", "# edited\n")  # nothing changed: nothing is sent
    assert stamps() == after


async def test_a_host_edit_is_replaced_and_reported_and_a_host_only_file_stays(workspace_hosted):
    _, page, target, folder, mirror = await mirrored(workspace_hosted)
    await connect(page, target)
    put(f"{mirror}/talk.md", "# edited on the host\n")
    put(f"{mirror}/notes-from-the-kernel.txt", "keep me")  # only on the host
    await page.op(op="disconnect")
    await page.wait("state", conn="disconnected")
    put(f"{folder}/scripts/new.py", "Y = 2\n")  # a Mac edit while disconnected: not a conflict
    await connect(page, target)
    assert [e["replaced"] for e in mirror_events(page)] == [["talk.md"]]
    assert read(f"{mirror}/talk.md") == b"# talk\n"  # the Mac's version
    assert read(f"{mirror}/scripts/new.py") == b"Y = 2\n"
    assert read(f"{mirror}/notes-from-the-kernel.txt") == b"keep me"


async def test_a_file_deleted_on_the_mac_is_deleted_in_the_mirror_unless_edited_there(
    workspace_hosted,
):
    _, page, target, folder, mirror = await mirrored(workspace_hosted)
    for name in ("gone", "edited", "kept"):
        put(f"{folder}/scripts/{name}.py", f"{name} = 1\n")
    await connect(page, target)
    put(f"{mirror}/scripts/edited.py", "edited on the host\n")
    put(f"{mirror}/scripts/host_only.py", "mine")
    os.unlink(f"{folder}/scripts/gone.py")
    os.unlink(f"{folder}/scripts/edited.py")
    await save(page, folder, "talk.md", "# talk\n")  # a save while connected
    listing = [".gitkeep", "edited.py", "host_only.py", "kept.py"]
    assert files_under(f"{mirror}/scripts") == listing
    assert read(f"{mirror}/scripts/edited.py") == b"edited on the host\n"
    await page.op(op="disconnect")
    await page.wait("state", conn="disconnected")
    os.unlink(f"{folder}/scripts/kept.py")  # deleted while disconnected: the next sync handles it
    await connect(page, target)
    assert files_under(f"{mirror}/scripts") == [".gitkeep", "edited.py", "host_only.py"]
    assert "scripts/kept.py" not in json.loads(read(f"{mirror}.sent.json"))


async def test_the_host_mirrors_a_saved_deck_and_tells_the_page_what_it_replaced(
    workspace_hosted, hosting
):
    _, page, target, _, mirror = await mirrored(workspace_hosted)
    host = hosting.last_host
    base, token = f"http://127.0.0.1:{host.port}", host.token
    await connect(page, target)
    async with aiohttp.ClientSession() as http:
        deck = await get_deck(http, f"{base}/api/deck?token={token}")
        body = {"text": "# saved\n", "outputs": {}, "version": deck["version"]}
        saved = await save_deck(http, f"{base}/api/deck?token={token}", body=body)
    assert saved.status == 200 and read(f"{mirror}/talk.md") == b"# saved\n"
    put(f"{mirror}/talk.md", "# host\n")
    await connect(page, target)  # reattach: sync again
    assert mirror_events(page)[-1]["replaced"] == ["talk.md"]
    assert read(f"{mirror}/talk.md") == b"# saved\n"
    await page.op(op="shutdown")
    await page.wait("state", kernel="none")
    assert json.loads(read(f"{mirror}.sent.json"))["talk.md"]


async def test_a_connection_cut_mid_file_leaves_the_previous_file_in_the_mirror(workspace_hosted):
    world, page, target, folder, mirror = await mirrored(workspace_hosted)
    # the same home through a second server that drops the connection 30000 bytes into a command's
    # input: the small files of the first sync pass, the big one below is cut in half
    cutting = {**target, "host": world.ssh_alias("cutting", cut_after=30_000)}
    await connect(page, cutting)
    previous = "previous version\n" * 10
    await save(page, folder, "scripts/big.txt", previous)
    assert read(f"{mirror}/scripts/big.txt") == previous.encode()
    base = sha(previous)
    text = "next version\n" * 5_000  # 65000 bytes
    await page.op(op="write_file", root="workspace", path="scripts/big.txt", text=text, base=base)
    failed = await page.wait("error", op="mirror")  # the push is cut; the save itself stands
    assert "upload of" in failed["msg"] and "scripts/big.txt" in failed["msg"]
    await page.wait("file_saved", path="scripts/big.txt")
    assert read(f"{mirror}/scripts/big.txt") == previous.encode()
