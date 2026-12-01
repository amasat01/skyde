"""Failure paths: a failed step leaves nothing half-made, and a failed read never ends a watcher.

The faults come from the planted machine (a `git` that fails to commit, an unreadable file, a
vanished ssh server, a read-only mirror), never from patched code.
"""

import hashlib
import json
import os
import shutil
import zipfile

import aiohttp
from deckapi import get_deck
from hosthelp import connect, post, put, read

REAL_GIT = shutil.which("git")


def break_git(world):
    """Make the world's `git` fail on every commit and behave as usual otherwise."""
    script = '#!/bin/sh\ncase "$*" in *commit*) echo "simulated failure" >&2; exit 1;; esac\n'
    script += f'exec {REAL_GIT} "$@"\n'
    git = world.path("../bin/git")
    git.write_text(script)
    git.chmod(0o755)
    return git


async def test_a_workspace_that_fails_to_start_leaves_no_folder(hosting):
    world, _, _, _ = await hosting.start("local", deck=False)
    break_git(world)
    status, reply = await post(hosting.last_host, "/api/workspace", path=str(world.path("talk")))
    assert status >= 400, reply
    assert not world.path("talk").exists()


async def test_a_failed_start_keeps_a_folder_that_already_existed_and_empties_it(hosting):
    world, _, _, _ = await hosting.start("local", deck=False)
    world.path("talk").mkdir()
    break_git(world)
    status, _ = await post(hosting.last_host, "/api/workspace", path=str(world.path("talk")))
    assert status >= 400
    assert os.listdir(world.path("talk")) == []  # the folder was the caller's, its content ours


async def exported_bundle(hosting, workspace_hosted, tmp_path):
    """`(world, host, bundle path)`: a host on a workspace, and its exported bundle on disk."""
    world, _, _, _ = await workspace_hosted()
    host = hosting.last_host
    async with aiohttp.ClientSession() as http:
        route = f"http://127.0.0.1:{host.port}/api/workspace/export?token={host.token}"
        reply = await http.post(route, headers={"Origin": f"http://127.0.0.1:{host.port}"})
        data = await reply.read()
    bundle = tmp_path / "src.skydebundle"
    bundle.write_bytes(data)
    return world, host, bundle


async def test_a_bundle_that_fails_to_open_leaves_no_folder(hosting, workspace_hosted, tmp_path):
    world, host, bundle = await exported_bundle(hosting, workspace_hosted, tmp_path)
    break_git(world)
    status, _ = await post(
        host, "/api/workspace/from-bundle", bundle=str(bundle), path=str(tmp_path / "copy")
    )
    assert status >= 400
    assert not (tmp_path / "copy").exists()


async def test_a_workspace_made_from_a_deck_that_fails_leaves_no_folder(hosting):
    world, _, _, _ = await hosting.start("local", deck="deck/deck.md")
    world.plant("deck/deck.md", "# One\n\n![p](pic.png)\n")
    world.plant("deck/pic.png", "png").chmod(0)  # the copy cannot read it
    status, _ = await post(
        hosting.last_host, "/api/workspace/from-deck", path=str(world.path("ws"))
    )
    assert status >= 400
    assert not world.path("ws").exists()


async def test_an_absolute_template_inside_the_deck_folder_is_copied_and_pointed_at(hosting):
    world, _, _, _ = await hosting.start("local", deck="deck/deck.md")
    world.plant("deck/tpl/a.css", "body {}")
    world.plant("deck/deck.md", f"---\ntemplate: {world.path('deck/tpl')}\n---\n# One\n")
    status, reply = await post(
        hosting.last_host, "/api/workspace/from-deck", path=str(world.path("ws"))
    )
    assert status == 200, reply
    assert world.read("ws/tpl/a.css") == "body {}"
    assert "template: tpl\n" in world.read("ws/ws.md")


async def test_a_mirror_that_cannot_come_up_leaves_the_open_workspace_in_place(
    hosting, workspace_hosted
):
    world, page, target, folder = await workspace_hosted("ssh")
    two = str(world.path("two"))
    host = hosting.last_host
    assert (await post(host, "/api/workspace", path=two))[0] == 200  # a second workspace exists
    assert (await post(host, "/api/workspace/open", path=folder))[0] == 200  # and this one is open
    await connect(page, target)
    mirrors = world.path(".skyde/mirrors")
    os.chmod(mirrors, 0o555)  # the host cannot take a second mirror
    try:
        status, reply = await post(host, "/api/workspace/open", path=two)
    finally:
        os.chmod(mirrors, 0o755)
    assert status == 409 and "mirror" in str(reply), reply
    async with aiohttp.ClientSession() as http:
        deck = await get_deck(http, f"http://127.0.0.1:{host.port}/api/deck?token={host.token}")
    assert deck["path"] == "talk.md"  # still the workspace that was open


async def test_a_failed_push_to_the_mirror_is_a_mirror_error_and_the_save_stands(workspace_hosted):
    world, page, target, folder = await workspace_hosted("ssh")
    await connect(page, target)
    workspace_id = json.loads(read(f"{folder}/.skyde/workspace.json"))["id"]
    mirror = f"{os.path.realpath(world.home)}/.skyde/mirrors/{workspace_id}"
    os.chmod(mirror, 0o555)  # the host refuses new files in the mirror
    try:
        put(f"{folder}/scripts/new.py", "x = 1\n")
        text = "# saved\n"
        base = hashlib.sha256(read(f"{folder}/talk.md")).hexdigest()
        await page.op(op="write_file", root="workspace", path="talk.md", text=text, base=base)
        assert (await page.wait("error", op="mirror"))["op"] == "mirror"
        assert (await page.wait("file_saved", path="talk.md"))["root"] == "workspace"
        assert read(f"{folder}/talk.md").decode() == text  # the save stands
    finally:
        os.chmod(mirror, 0o755)


async def test_a_damaged_sent_record_on_the_host_is_resent_not_a_failed_connect(workspace_hosted):
    world, page, target, folder = await workspace_hosted("ssh")
    await connect(page, target)
    workspace_id = json.loads(read(f"{folder}/.skyde/workspace.json"))["id"]
    record = f"{os.path.realpath(world.home)}/.skyde/mirrors/{workspace_id}.sent.json"
    assert os.path.isfile(record)
    put(record, "{not json")
    await connect(page, target)  # no refusal: the mirror syncs everything again
    assert json.loads(read(record))


async def test_a_bundle_holding_a_link_is_refused_by_name(hosting, workspace_hosted, tmp_path):
    _, host, bundle = await exported_bundle(hosting, workspace_hosted, tmp_path)
    with zipfile.ZipFile(bundle, "a") as z:
        link = zipfile.ZipInfo("files/escape")
        link.external_attr = 0o120777 << 16  # a symbolic link member
        z.writestr(link, "/etc/passwd")
    status, reply = await post(
        host, "/api/workspace/from-bundle", bundle=str(bundle), path=str(tmp_path / "copy")
    )
    assert status == 409 and "has a link" in str(reply) and "files/escape" in str(reply)
    assert not (tmp_path / "copy").exists()
