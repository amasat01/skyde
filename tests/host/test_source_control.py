"""Source control on real git repositories: the workspace's and a target standing in the home."""

import os
import subprocess
from pathlib import Path

import pytest
import pytest_asyncio

TARGET, WORKSPACE = "target", "workspace"


def git(folder, *args):
    """Run git in `folder` as an independent oracle of what the host did to the repository."""
    return subprocess.run(
        ["git", "-C", str(folder), *args], capture_output=True, text=True, check=True
    ).stdout


class Repos:
    """The page socket of a host on a new workspace, and a target repository `proj` beside it."""

    def __init__(self, page, workspace, target, alias):
        """Keep the socket, the workspace and target folders and the world's ssh alias."""
        self.page, self.workspace, self.target, self.alias = page, workspace, target, alias

    def at(self, cwd=None):
        """The local target dict, at `cwd` (the target repository by default)."""
        return {"kind": "local", "host": "local", "cwd": str(cwd or self.target)}

    async def ask(self, op, answer="git_status", **fields):
        """Send `op` and return the host's `answer` event."""
        await self.page.op(op=op, **fields)
        return await self.page.wait(answer)

    async def refused(self, op, expect, **fields):
        """Send `op`; the host answers an `error` for `op` containing `expect`."""
        await self.page.op(op=op, **fields)
        assert expect in (await self.page.wait("error", op=op))["msg"]


@pytest_asyncio.fixture
async def repos(workspace_hosted):
    """A workspace and a target repository, each with a committed history."""
    world, page, target, workspace = await workspace_hosted("ssh")
    proj = world.path("proj")
    proj.mkdir()
    for name, text in {"a.py": "one\n", "b.py": "two\n"}.items():
        (proj / name).write_text(text)
    for step in (
        ["init", "-q", "--initial-branch=trunk"],
        ["config", "user.name", "target"],
        ["config", "user.email", "target@localhost"],
        ["config", "commit.gpgsign", "false"],
        ["add", "-A"],
        ["commit", "-q", "-m", "first"],
    ):
        git(proj, *step)
    return Repos(page, workspace, str(proj), target["host"])


async def test_status_lists_each_repository_with_its_branch_and_changed_files(repos):
    Path(repos.target, "a.py").write_text("x\n")
    Path(repos.workspace, "new.txt").write_text("n\n")
    theirs = await repos.ask("git_status", root=TARGET, target=repos.at(), tag="t1")
    mine = await repos.ask("git_status", root=WORKSPACE)
    assert (mine["root"], mine["branch"], mine["files"]) == (
        WORKSPACE,
        "main",
        [{"path": "new.txt", "status": "untracked"}],
    )
    assert theirs["root"] == TARGET and theirs["branch"] == "trunk" and theirs["tag"] == "t1"
    assert theirs["files"] == [{"path": "a.py", "status": "modified"}]


async def test_status_words_cover_deleted_added_and_untracked_files(repos):
    target = repos.target
    os.remove(f"{target}/b.py")
    Path(f"{target}/c.py").write_text("c\n")
    git(target, "add", "c.py")
    Path(f"{target}/d.py").write_text("d\n")
    event = await repos.ask("git_status", root=TARGET, target=repos.at())
    words = {f["path"]: f["status"] for f in event["files"]}
    assert words == {"b.py": "deleted", "c.py": "added", "d.py": "untracked"}


async def test_a_target_without_a_repository_says_so_by_name(repos, hosted):
    bare = Path(repos.target).parent / "plain"
    bare.mkdir()
    event = await repos.ask("git_status", root=TARGET, target=repos.at(bare))
    assert event["files"] == [] and event["branch"] is None
    assert event["error"] == f"{bare}: not a git repository"
    await repos.refused(
        "git_commit", "not a git repository", root=TARGET, target=repos.at(bare), message="msg"
    )


async def test_diff_of_a_modified_file_shows_both_sides_whole(repos):
    Path(f"{repos.target}/a.py").write_text("one\nmore\n")
    diff = await repos.ask(
        "git_diff", "git_diff", root=TARGET, target=repos.at(), path="a.py", tag="d1"
    )
    assert diff["path"] == "a.py" and diff["tag"] == "d1" and not diff["truncated"]
    lines = diff["diff"].splitlines()
    assert " one" in lines and "+more" in lines


async def test_diff_of_an_untracked_file_is_all_additions(repos):
    Path(f"{repos.target}/new.py").write_text("x\ny\n")
    event = await repos.ask("git_diff", "git_diff", root=TARGET, target=repos.at(), path="new.py")
    lines = event["diff"].splitlines()
    body = [line for line in lines if line[:1] in "+-" and line[1:2] != line[:1]]
    assert body == ["+x", "+y"]


async def test_discard_restores_only_the_named_file(repos):
    target = repos.target
    Path(f"{target}/a.py").write_text("changed\n")
    Path(f"{target}/b.py").write_text("changed\n")
    Path(f"{target}/u.py").write_text("new\n")
    status = await repos.ask("git_discard", root=TARGET, target=repos.at(), path="a.py")
    assert Path(f"{target}/a.py").read_text() == "one\n"
    assert Path(f"{target}/b.py").read_text() == "changed\n"
    assert {f["path"] for f in status["files"]} == {"b.py", "u.py"}
    await repos.ask("git_discard", root=TARGET, target=repos.at(), path="u.py")
    assert not os.path.exists(f"{target}/u.py")
    assert Path(f"{target}/b.py").read_text() == "changed\n"


async def test_discard_of_a_file_added_to_the_index_removes_it(repos):
    Path(f"{repos.target}/c.py").write_text("c\n")
    git(repos.target, "add", "c.py")
    await repos.ask("git_discard", root=TARGET, target=repos.at(), path="c.py")
    assert git(repos.target, "status", "--porcelain") == ""


async def test_commit_stages_everything_and_commits_only_that_repository(repos):
    target, ws = repos.target, repos.workspace
    Path(f"{target}/a.py").write_text("changed\n")
    Path(f"{target}/u.py").write_text("new\n")
    Path(f"{ws}/loose.txt").write_text("w\n")
    before = git(ws, "rev-parse", "HEAD")
    status = await repos.ask(
        "git_commit", root=TARGET, target=repos.at(), message="  Change a, add u  "
    )
    assert git(target, "log", "-1", "--format=%s") == "Change a, add u\n"
    assert git(target, "status", "--porcelain") == ""
    assert status["files"] == []
    assert git(ws, "rev-parse", "HEAD") == before and "loose.txt" in git(
        ws, "status", "--porcelain"
    )


async def test_a_workspace_commit_carries_the_apps_identity(repos):
    Path(f"{repos.workspace}/loose.txt").write_text("w\n")
    status = await repos.ask("git_commit", root=WORKSPACE, message="Add loose")
    assert git(repos.workspace, "log", "-1", "--format=%an %s") == "SkyDE Add loose\n"
    assert status["files"] == []


@pytest.mark.parametrize("path", ["../x", "/etc/passwd", "", "a/../../x", "nul\0"])
async def test_a_path_outside_the_repository_is_refused_by_every_op(repos, path):
    for op in ("git_diff", "git_discard"):
        await repos.refused(
            op, "not a path inside the repository", root=TARGET, target=repos.at(), path=path
        )


async def test_a_path_that_did_not_change_is_refused_and_touches_nothing(repos):
    await repos.refused(
        "git_discard", "a.py: no change in", root=TARGET, target=repos.at(), path="a.py"
    )
    assert Path(f"{repos.target}/a.py").read_text() == "one\n"


async def test_commit_refuses_an_empty_message_and_a_clean_tree(repos):
    Path(f"{repos.target}/a.py").write_text("changed\n")
    for message in ("", "   ", None):
        await repos.refused(
            "git_commit", "commit message is empty", root=TARGET, target=repos.at(), message=message
        )
    assert "a.py" in git(repos.target, "status", "--porcelain")
    await repos.ask("git_discard", root=TARGET, target=repos.at(), path="a.py")
    await repos.refused(
        "git_commit", "nothing to commit", root=TARGET, target=repos.at(), message="msg"
    )


async def test_a_file_name_with_glob_characters_is_taken_literally(repos):
    Path(f"{repos.target}/p*.py").write_text("p\n")
    Path(f"{repos.target}/pa.py").write_text("q\n")
    await repos.ask("git_discard", root=TARGET, target=repos.at(), path="p*.py")
    assert Path(f"{repos.target}/pa.py").read_text() == "q\n"


async def test_the_target_is_the_workspace_repository_when_both_lie_in_one_repo(repos):
    status = await repos.ask("git_status", root=TARGET, target=repos.at())
    assert status["same_as"] is None  # a repository of its own
    status = await repos.ask("git_status", root=TARGET, target=repos.at(repos.workspace))
    assert status["same_as"] == WORKSPACE
    inside = Path(repos.workspace, "scripts")  # a folder inside the workspace's repository
    inside.mkdir(exist_ok=True)
    status = await repos.ask("git_status", root=TARGET, target=repos.at(inside))
    assert status["same_as"] == WORKSPACE
    remote = {"kind": "ssh", "host": repos.alias, "cwd": repos.target}
    assert (await repos.ask("git_status", root=TARGET, target=remote))["same_as"] is None
    assert (await repos.ask("git_status", root=WORKSPACE))["same_as"] is None
