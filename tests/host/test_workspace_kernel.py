"""What the kernel sees of a workspace: environment, import path and working folder."""

import json
import os
import subprocess

from hosthelp import connect, post, run, text

KINDS = ["local", "ssh"]


async def reconnect(page, target):
    """Connect `target` again and wait until the kernel is idle."""
    await page.op(op="connect", target=target)
    await page.wait("state", conn="connecting")  # earlier idle states are not this connect's
    return await page.wait("state", conn="connected", kernel="idle", timeout=40)


async def restart(page):
    """Restart the kernel and wait until the fresh one is idle."""
    await page.op(op="restart")
    await page.wait("state", kernel="starting")
    await page.wait("state", kernel="idle", timeout=40)


async def test_a_local_kernel_sees_both_folders_with_the_workspace_first(workspace_hosted):
    world, page, target, folder = await workspace_hosted()
    home = os.path.realpath(world.home)
    world.plant("proj/helper.py", "WHERE = 'target'\n")
    (world.path("talk") / "helper.py").write_text("WHERE = 'workspace'\n")
    await reconnect(page, {**target, "cwd": "~/proj"})
    assert await text(page, "import os; os.environ['SKYDE_WORKSPACE']") == repr(folder)
    assert await text(page, "import os; os.environ['SKYDE_TARGET']") == repr(f"{home}/proj")
    both = [folder, f"{home}/proj"]
    assert await text(page, f"import sys; sys.path[:2] == {both!r}") == "True"
    assert await text(page, "import os; os.getcwd()") == repr(f"{home}/proj")  # the default
    assert await text(page, "import helper; helper.WHERE") == "'workspace'"  # a helper overrides
    assert "_skyde_setup" not in await text(
        page, "sorted(globals())"
    )  # the user's namespace is clean


async def test_the_cwd_choice_changes_the_folder_without_a_restart_and_survives(workspace_hosted):
    world, page, target, folder = await workspace_hosted()
    home = os.path.realpath(world.home)
    # a connect without a folder starts in the workspace, so the target folder is named
    target = {**target, "cwd": "~/proj"}
    world.plant("proj/x.py", "")
    await connect(page, target)
    await run(page, "kept = 41")
    await page.op(op="set_kernel_cwd", cwd="workspace")
    await page.wait("kernel_cwd", cwd="workspace")
    assert await text(page, "import os; os.getcwd()") == repr(folder)
    assert await text(page, "kept + 1") == "42"  # no restart
    assert json.loads(world.read("talk/.skyde/workspace.json"))["kernel"]["cwd"] == "workspace"
    await reconnect(page, target)  # reattach to the running kernel
    assert await text(page, "import os; os.getcwd()") == repr(folder)
    await restart(page)
    assert await text(page, "import os; os.getcwd()") == repr(folder)
    assert await text(page, "import os; os.environ['SKYDE_TARGET']") == repr(f"{home}/proj")
    await page.op(op="set_kernel_cwd", cwd="target")
    await page.wait("kernel_cwd", cwd="target")
    assert await text(page, "import os; os.getcwd()") == repr(f"{home}/proj")
    await page.op(op="set_kernel_cwd", cwd="home")
    assert "one of target, workspace" in (await page.wait("error", op="set_kernel_cwd"))["msg"]


async def test_the_cwd_choice_needs_a_workspace(hosted):
    _, page, _ = await hosted("local")
    await page.op(op="set_kernel_cwd", cwd="workspace")
    assert "needs a workspace" in (await page.wait("error", op="set_kernel_cwd"))["msg"]


async def test_switching_workspace_updates_a_running_kernel(hosting, workspace_hosted):
    world, page, target, _ = await workspace_hosted()
    await connect(page, target)
    other = os.path.realpath(world.path("other"))
    status, _ = await post(hosting.last_host, "/api/workspace", path=other)
    assert status == 200
    assert await text(page, "import os; os.environ['SKYDE_WORKSPACE']") == repr(other)
    assert await text(page, "import sys; sys.path[0]") == repr(other)


async def test_switching_workspace_or_target_leaves_no_stale_path_entry(hosting, workspace_hosted):
    world, page, target, _ = await workspace_hosted()
    home = os.path.realpath(world.home)
    os.makedirs(f"{home}/a")
    os.makedirs(f"{home}/b")
    await reconnect(page, {**target, "cwd": "~/a"})
    other = os.path.realpath(world.path("other"))
    status, _ = await post(hosting.last_host, "/api/workspace", path=other)  # another workspace
    assert status == 200
    await reconnect(page, {**target, "cwd": "~/b"})  # another target
    mine = [other, f"{home}/b"]
    ours = f"p.startswith({home!r})"
    code = f"import sys; [p for p in sys.path if {ours}] == {mine!r}"
    assert await text(page, code) == "True"


async def test_a_remote_kernel_sees_the_mirror_as_its_workspace(workspace_hosted):
    world, page, target, _ = await workspace_hosted("ssh")
    home = os.path.realpath(world.home)
    (world.path("talk") / "helper.py").write_text("WHERE = 'mirrored'\n")
    state = await reconnect(page, target)
    workspace_id = json.loads(world.read("talk/.skyde/workspace.json"))["id"]
    mirror = f"{home}/.skyde/mirrors/{workspace_id}"
    assert state["detail"] == ""
    assert await text(page, "import os; os.environ['SKYDE_WORKSPACE']") == repr(mirror)
    assert await text(page, "import os; os.environ['SKYDE_TARGET']") == repr(home)
    assert await text(page, "import helper; helper.WHERE") == "'mirrored'"  # imported on the host
    await page.op(op="set_kernel_cwd", cwd="workspace")
    await page.wait("kernel_cwd", cwd="workspace")
    assert await text(page, "import os; os.getcwd()") == repr(mirror)
    assert json.loads(world.read("talk/.skyde/workspace.json"))["kernel"]["cwd"] == "workspace"


async def test_a_plain_deck_kernel_only_changes_folder(hosted):
    _, page, target = await hosted("local")
    await connect(page, target)
    code = "import os; 'SKYDE_WORKSPACE' in os.environ or 'SKYDE_TARGET' in os.environ"
    assert await text(page, code) == "False"


async def test_connect_defaults_to_the_target_last_used_and_records_the_choice(workspace_hosted):
    world, page, target, folder = await workspace_hosted()
    local = {"kind": "local", "host": "", "python": target["python"], "session": "s1"}
    elsewhere = os.path.realpath(world.path("elsewhere"))
    os.makedirs(elsewhere)
    assert (await reconnect(page, local))["cwd"] == folder
    assert (await reconnect(page, {**local, "cwd": elsewhere}))["cwd"] == elsewhere
    manifest = json.loads(world.read("talk/.skyde/workspace.json"))
    assert manifest["target"] == {"host": "local", "path": elsewhere}
    assert (await reconnect(page, local))["cwd"] == elsewhere
    # the Mac's target folder is not a folder of another host: a remote connect starts in its home
    alias = world.ssh_alias("alpha")
    remote = await reconnect(page, {**local, "kind": "ssh", "host": alias})
    assert remote["cwd"] == os.path.realpath(world.home)
    saved = subprocess.run(
        ["git", "-C", folder, "status", "--porcelain"], capture_output=True, text=True
    ).stdout
    assert ".skyde/workspace.json" in saved  # the manifest is a tracked file: a version can save it
