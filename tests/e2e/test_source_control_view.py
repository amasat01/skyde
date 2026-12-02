"""The Source control view: both repositories, per-file diff and discard, one commit each."""

import os
import subprocess

from helpers import LOCAL, at_home, refuse_sockets_until, until

VIEW_ICON = "#ibar [data-view=scm]"
REPO = {"helper.py": "VALUE = 7\nprint(VALUE)\n", "keep.txt": "keep\n"}
EDITOR = "#editor-area .ed-pane:not([hidden]) .cm-content"


def repo(root):
    """The selector of one repository's box in the view."""
    return f"#scm-view [data-repo={root}]"


def rows(p, root):
    """The changed files of a repository as {path: status}, from the view."""
    return dict(
        p.locator(f"{repo(root)} li").evaluate_all(
            "(lis) => lis.map((li) => [li.dataset.path, li.dataset.status])"
        )
    )


def git(folder, *args):
    """Run git in `folder` as an independent oracle of what the app did."""
    return subprocess.run(
        ["git", "-C", str(folder), *args], capture_output=True, text=True, check=True
    ).stdout


def start_target_repo(world):
    """Make the world's home, the target's folder, a repository of `REPO` on branch `trunk`.

    What the world itself keeps in the home is ignored, so the target starts clean. The commit
    uses the repository's own identity.
    """
    for rel, text in REPO.items():
        world.plant(rel, text)
    world.plant(".gitignore", ".ssh/\n.cache/\n.ipython/\n.skyde/\ntalk/\ntalk.md*\n")
    steps = (
        ["init", "-q", "--initial-branch=trunk"],
        ["config", "user.name", "target"],
        ["config", "user.email", "target@localhost"],
        ["config", "commit.gpgsign", "false"],
        ["add", "-A"],
        ["commit", "-q", "-m", "first"],
    )
    for step in steps:
        subprocess.run(["git", "-C", str(world.home), *step], check=True)


def open_view(workspace_page, tmp_path):
    """(page, workspace folder, target folder, rig) with the target repository started."""
    page, folder, rig = workspace_page
    start_target_repo(rig.world)
    rig.connect(at_home(rig))
    # connecting with a folder records it in the workspace's manifest: that edit is committed, so
    # the repositories start clean
    for step in (
        ["add", "-A"],
        ["-c", "user.name=t", "-c", "user.email=t@localhost", "commit", "-qm", "target"],
    ):
        subprocess.run(["git", "-C", folder, *step], check=True)
    page.click(VIEW_ICON)
    return page, folder, str(rig.world.home), rig


def test_both_repositories_are_listed_with_their_branch_and_changed_files(workspace_page, tmp_path):
    page, folder, target, _ = open_view(workspace_page, tmp_path)
    with open(f"{folder}/notes.txt", "w") as f:
        f.write("n\n")
    with open(f"{target}/helper.py", "w") as f:
        f.write("VALUE = 8\n")
    page.click(f"{repo('target')} [aria-label^=Refresh]")
    page.click(f"{repo('workspace')} [aria-label^=Refresh]")
    page.wait_for_selector(f"{repo('workspace')} li[data-path='notes.txt']")
    page.wait_for_selector(f"{repo('target')} li[data-path='helper.py']")
    assert page.inner_text(f"{repo('workspace')} [data-field=branch]") == "main"
    assert page.inner_text(f"{repo('target')} [data-field=branch]") == "trunk"
    assert rows(page, "workspace") == {"notes.txt": "untracked"}
    assert rows(page, "target") == {"helper.py": "modified"}


def test_a_file_edited_in_the_code_editor_appears_changed(workspace_page, tmp_path):
    page, _, target, _ = open_view(workspace_page, tmp_path)
    page.wait_for_selector(f"{repo('target')} .scm-note:text-is('No changes.')")
    page.click("#ibar [data-view=explorer]")
    page.click("#ftree .kids[data-root=target] .ff:text-is('helper.py')")
    page.wait_for_selector(EDITOR)
    page.click(VIEW_ICON)
    page.click(EDITOR)
    page.keyboard.press("ControlOrMeta+End")
    page.keyboard.type("# edited")
    page.keyboard.press("ControlOrMeta+S")
    page.wait_for_selector(f"{repo('target')} li[data-path='helper.py'][data-status=modified]")
    assert "# edited" in git(target, "diff")


def test_a_diff_is_shown_side_by_side_and_read_only(workspace_page, tmp_path):
    page, _, target, _ = open_view(workspace_page, tmp_path)
    with open(f"{target}/helper.py", "w") as f:
        f.write("VALUE = 8\nprint(VALUE)\n")
    page.click(f"{repo('target')} [aria-label^=Refresh]")
    page.click(f"{repo('target')} li[data-path='helper.py'] [data-action=diff]")
    page.wait_for_selector("#scm-diff[open]")
    assert page.inner_text("#scm-diff-title") == "helper.py"
    assert page.inner_text("#scm-diff-body td.del") == "VALUE = 7"
    assert page.inner_text("#scm-diff-body td.add") == "VALUE = 8"
    assert page.locator("#scm-diff-body td:not(.none) >> nth=2").inner_text() == "print(VALUE)"
    assert (
        page.locator("#scm-diff input, #scm-diff textarea, #scm-diff [contenteditable]").count()
        == 0
    )
    page.click("#scm-diff-close")
    assert page.locator("#scm-diff[open]").count() == 0


def test_discard_asks_first_then_restores_only_that_file(workspace_page, tmp_path):
    page, _, target, _ = open_view(workspace_page, tmp_path)
    for name, text in (("helper.py", "VALUE = 8\n"), ("keep.txt", "changed\n")):
        with open(f"{target}/{name}", "w") as f:
            f.write(text)
    page.click(f"{repo('target')} [aria-label^=Refresh]")
    page.wait_for_selector(f"{repo('target')} li[data-path='keep.txt']")
    page.click(f"{repo('target')} li[data-path='helper.py'] [data-action=discard]")
    assert "helper.py" in page.inner_text("dialog.ptrust p")
    page.click("dialog.ptrust [data-ask=no]")
    page.wait_for_selector("dialog.ptrust", state="detached")
    assert rows(page, "target") == {"helper.py": "modified", "keep.txt": "modified"}
    page.click(f"{repo('target')} li[data-path='helper.py'] [data-action=discard]")
    page.click("dialog.ptrust [data-ask=yes]")
    page.wait_for_selector(f"{repo('target')} li[data-path='helper.py']", state="detached")
    with open(f"{target}/helper.py") as f:
        assert f.read() == REPO["helper.py"]
    with open(f"{target}/keep.txt") as f:
        assert f.read() == "changed\n"
    assert rows(page, "target") == {"keep.txt": "modified"}


def test_commit_needs_a_message_and_clears_that_repository_only(workspace_page, tmp_path):
    page, folder, target, _ = open_view(workspace_page, tmp_path)
    with open(f"{target}/helper.py", "w") as f:
        f.write("VALUE = 8\n")
    with open(f"{folder}/notes.txt", "w") as f:
        f.write("n\n")
    page.click(f"{repo('target')} [aria-label^=Refresh]")
    page.click(f"{repo('workspace')} [aria-label^=Refresh]")
    page.wait_for_selector(f"{repo('target')} li[data-path='helper.py']")
    page.wait_for_selector(f"{repo('workspace')} li[data-path='notes.txt']")
    assert page.is_disabled(f"{repo('target')} button[type=submit]")
    page.fill(f"{repo('target')} input", "Raise VALUE")
    page.click(f"{repo('target')} button[type=submit]")
    page.wait_for_selector(f"{repo('target')} .scm-note:text-is('No changes.')")
    assert git(target, "log", "-1", "--format=%s") == "Raise VALUE\n"
    assert page.input_value(f"{repo('target')} input") == ""
    assert rows(page, "workspace") == {"notes.txt": "untracked"}
    assert os.path.exists(f"{folder}/notes.txt") and "notes.txt" in git(folder, "status", "-s")


def test_a_target_without_a_repository_says_so(workspace_page):
    page, _, rig = workspace_page
    rig.connect(at_home(rig))
    page.click(VIEW_ICON)
    page.wait_for_selector(f"{repo('target')} .scm-note:has-text('not a git repository')")
    assert str(rig.world.home.resolve()) in page.inner_text(f"{repo('target')} .scm-note")
    assert rows(page, "target") == {}
    assert page.is_hidden(f"{repo('target')} form")


def test_a_target_in_the_workspace_repository_is_listed_once(workspace_page):
    page, folder, rig = workspace_page
    rig.connect(LOCAL)  # a local target without a folder works in the workspace itself
    with open(f"{folder}/notes.txt", "w") as f:
        f.write("n\n")
    page.click(VIEW_ICON)
    page.wait_for_selector(f"{repo('workspace')} li[data-path='notes.txt']")
    page.wait_for_selector(
        f"{repo('workspace')} [data-field=title]:text-is('Workspace (also the target)')"
    )
    assert page.is_hidden(repo("target"))
    assert page.locator("#scm-view .scm-repo:visible").count() == 1


def test_the_view_open_before_the_socket_lists_both_repositories_once_the_socket_opens(
    workspace_page, tmp_path
):
    page, _, _, rig = open_view(workspace_page, tmp_path)
    page.wait_for_selector(f"{repo('workspace')} [data-field=branch]:text-is('main')")
    asked = lambda root: sum(  # noqa: E731
        o["op"] == "git_status" and o["root"] == root for o in rig.ops
    )
    before = asked("workspace"), asked("target")
    let_through = refuse_sockets_until(page)
    page.reload()  # the remembered view opens at once, before the page has a socket
    page.wait_for_selector("#scm-view:visible")
    let_through()
    page.wait_for_selector("#banner", state="hidden")  # the page's backoff reaches 10 s
    until(lambda: (asked("workspace"), asked("target")) == (before[0] + 1, before[1] + 1))
