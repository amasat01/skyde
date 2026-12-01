"""Export a workspace bundle from the Export menu and open it as a new workspace."""

import json
import os
import pathlib
import subprocess

from helpers import VIEW, export_row, open_rig_page


def git(folder, *args):
    """Run git in `folder` as an independent oracle of what the app committed."""
    return subprocess.run(
        ["git", "-C", str(folder), *args], capture_output=True, text=True, check=True
    ).stdout


def test_export_the_bundle_then_open_it_as_a_new_workspace(browser, rig, tmp_path):
    folder = pathlib.Path(rig.workspace())
    rig.world.plant("talk/talk.md", "# Talk\n")
    rig.post("/api/versions", {"name": "second"})
    page = browser.new_page(accept_downloads=True, **VIEW)
    page.errors = []
    page.on("pageerror", lambda e: page.errors.append(str(e)))
    open_rig_page(page, rig)
    with page.expect_download() as download:
        export_row(page, "bundle")
    assert download.value.suggested_filename == "talk.skydebundle"
    bundle = tmp_path / "talk.skydebundle"
    download.value.save_as(str(bundle))
    listed = page.evaluate(
        "fetch('/api/versions?token=" + rig.token + "').then((r) => r.json())"
        ".then((j) => j.versions.map((v) => v.name))"
    )
    page.click("#file")
    page.click('#bs-nav [data-page="workspace"]')
    page.fill("#ws-path", str(tmp_path / "received"))
    page.fill("#bundle-path", str(bundle))
    page.click("#bundle-open")
    page.wait_for_selector("#backstage", state="hidden")
    page.click("#tab-file")
    page.click('#bs-nav [data-page="versions"]')
    page.wait_for_selector("#ver-list .ver-row")
    names = page.locator("#ver-list .ver-row span").all_inner_texts()
    received = tmp_path / "received"
    assert names == ["Open the bundle as a new workspace", *listed]
    assert names[1:] == ["second", "Create the workspace"]
    ids = [
        json.loads((f / ".skyde" / "workspace.json").read_text())["id"] for f in (folder, received)
    ]
    assert ids[0] != ids[1] and os.path.isfile(received / "talk.md")
    assert git(received, "show", "HEAD~1:talk.md") == "# Talk\n" and page.errors == []
    page.close()
