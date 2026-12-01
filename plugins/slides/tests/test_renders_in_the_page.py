"""Render slides for review from the Export menu: PNG files in the workspace's .skyde/renders/."""

import pathlib
import struct
import subprocess

from helpers import VIEW, export_row, open_rig_page


def png_size(path):
    """(width, height) from a PNG file's IHDR chunk."""
    with open(path, "rb") as f:
        head = f.read(24)
    assert head[:8] == b"\x89PNG\r\n\x1a\n"
    return struct.unpack(">II", head[16:24])


def test_the_menu_item_writes_one_png_per_slide_in_the_slide_aspect(browser, rig):
    folder = pathlib.Path(rig.workspace())
    (folder / "talk.md").write_text("# One\ntext\n\n---\n\n# Two\ntext\n\n---\n\n# Three\ntext\n")
    for step in (["add", "-A"], ["commit", "-m", "three slides"]):  # a saved version, as a user's
        subprocess.run(
            [
                "git",
                "-C",
                str(folder),
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@example.org",
                *step,
            ],
            check=True,
            capture_output=True,
        )
    page = browser.new_page(**VIEW)
    page.errors = []
    page.on("pageerror", lambda e: page.errors.append(str(e)))
    open_rig_page(page, rig)
    export_row(page, "renders")
    page.wait_for_selector("#toast:has-text('Rendered 3 slides')")
    renders = folder / ".skyde" / "renders"
    assert sorted(p.name for p in renders.iterdir()) == ["1.png", "2.png", "3.png"]
    for n in (1, 2, 3):
        width, height = png_size(renders / f"{n}.png")
        assert width * 9 == height * 16  # the slide's 16:9
    status = subprocess.run(
        ["git", "-C", str(folder), "status", "--porcelain"], capture_output=True, text=True
    ).stdout
    assert status == "" and page.errors == []  # git-ignored
    page.close()
