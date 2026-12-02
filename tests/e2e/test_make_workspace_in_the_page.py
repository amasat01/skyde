"""Make a workspace from a plain deck in the page, then open the original again."""

import os
import subprocess

from helpers import VIEW, asks, open_rig_page, record_asks

from tests.harness.rig import Rig

DECK = """---
template: tpl
---
# One

![a picture](assets/pic.png)

```{include} part.md
```
"""


def git(folder, *args):
    """Run git in `folder` as an independent oracle of what the app committed."""
    return subprocess.run(
        ["git", "-C", str(folder), *args], capture_output=True, text=True, check=True
    ).stdout


def put(path, text="x"):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w") as f:
        f.write(text)


def test_make_a_workspace_then_open_the_original_again(browser, world, tmp_path):
    deck = tmp_path / "deck" / "talk.md"
    put(str(deck), DECK)
    put(str(deck.parent / "part.md"), "# Part\n")
    put(str(deck.parent / "assets" / "pic.png"), "png")
    put(str(deck.parent / "tpl" / "conf.py"), "project = 'x'\n")
    for name, text, when in (("first", "# First\n", 100), ("second", "# Second\n", 200)):
        put(str(deck.parent / "talk.md.snapshots" / f"{name}.md"), text)
        os.utime(deck.parent / "talk.md.snapshots" / f"{name}.md", (when, when))
    folder = tmp_path / "made" / "my-talk"
    page = browser.new_page(**VIEW)
    page.errors = []
    page.on("pageerror", lambda e: page.errors.append(f"{e}\n{e.stack}"))
    page.on("dialog", lambda d: d.accept(str(folder)) if d.type == "prompt" else d.accept())
    rig = Rig(world)
    rig.start(str(deck))
    rig.post("/plugins/slides/api/trust", {"path": str(deck.resolve()), "template": "tpl"})
    try:
        open_rig_page(page, rig)
        page.click("#tab-file")
        page.click('#bs-nav [data-page="workspace"]')
        page.click("#bs-make-workspace")
        page.wait_for_function("document.querySelector('#file')?.textContent === 'my-talk.md'")
        page.wait_for_selector('#bs-nav [data-page="versions"]', state="attached")
        assert page.is_hidden("#backstage")
        assert page.locator("dialog.ptrust").count() == 0 and page.locator(".slide").count() == 1
    finally:
        rig.close()
    assert git(folder, "log", "--topo-order", "--format=%s").splitlines() == [
        "Create the workspace from talk.md",
        "second",
        "first",
    ]
    for rel in ("assets/pic.png", "part.md", "tpl/conf.py", "my-talk.md"):
        assert (folder / rel).is_file()
    assert deck.is_file() and (deck.parent / "assets" / "pic.png").is_file()  # the original stays
    page.close()

    again = browser.new_page(**VIEW)  # the original again: the notice
    again.errors = []
    again.on("pageerror", lambda e: again.errors.append(f"{e}\n{e.stack}"))
    rig = Rig(world)
    rig.start(str(deck))
    try:
        record_asks(again)
        open_rig_page(again, rig)
        again.click("dialog.ptrust [data-ask=yes]")
        again.wait_for_function("document.querySelector('#file')?.textContent === 'my-talk.md'")
        assert asks(again) == [f"This deck moved to {folder.resolve()}: open it?"]
    finally:
        rig.close()
    assert page.errors == [] and again.errors == [], (page.errors, again.errors)  # with stacks
    again.close()
