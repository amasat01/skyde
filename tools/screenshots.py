"""Regenerate the pictures in docs/images/ from the sample deck, through the test rig's browser.

The page is opened as the end-to-end tests open it: a host process on a copy of examples/tour.md,
in a temporary home, with a real local kernel (this interpreter's ipykernel). No app window is
started. Run it after `make host app-resources`, from the repository root:

    .venv/bin/python tools/screenshots.py
"""

import pathlib
import shutil
import sys
import tempfile

from playwright.sync_api import sync_playwright

ROOT = pathlib.Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))
sys.path.insert(0, str(ROOT / "tests" / "e2e"))

from helpers import open_rig_page, prefer, settle, tab  # noqa: E402

from tests.harness import browser as browsers  # noqa: E402
from tests.harness.rig import Rig  # noqa: E402
from tests.harness.world import World  # noqa: E402

OUT = ROOT / "docs" / "images"
SIZE = {"width": 1440, "height": 900}
EXAMPLES = ["tour.md", "skyline.pptx"]
TARGET = {"kind": "local", "host": "", "python": sys.executable, "session": "tour"}


def open_page(browser, rig, mode, theme="glass"):
    """A page of the rig in `mode` (light or dark) with the share question already answered."""
    page = browser.new_page(viewport=SIZE, color_scheme=mode)
    prefer(theme, mode)(page)
    page.add_init_script("localStorage.setItem('skyde.plugin.slides.noshareask', '1')")
    open_rig_page(page, rig)
    page.wait_for_selector(".slide")
    return page


def go_to(page, slide):
    """Show slide number `slide` (1-based) in the editor by clicking its thumbnail."""
    page.click(f"#thumbs .th:nth-child({slide})")
    page.wait_for_function(f"document.querySelector('#pos')?.textContent.startsWith('{slide}/')")
    settle(page)


def shoot(page, name):
    """Save the page as docs/images/<name>.png."""
    page.screenshot(path=str(OUT / f"{name}.png"))


def main():
    """Start the rig on the sample deck and take every picture."""
    OUT.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="deck-") as scratch, World(scratch) as world:
        for name in EXAMPLES:
            shutil.copy(ROOT / "examples" / name, world.home / name)
        rig = Rig(world)
        rig.path = str(world.home / "tour.md")
        with sync_playwright() as playwright:
            browser = browsers.launch(playwright)
            try:
                take_all(browser, rig)
            finally:
                browser.close()
                rig.close()


def run_plot(page):
    """Show the sample deck's plot slide with the cell run, once a kernel is connected."""
    go_to(page, 3)
    page.click(".slide .cell .cm-content")
    page.keyboard.press("Control+Enter")
    page.wait_for_selector(".cell[data-status='ok']", timeout=60000)
    page.wait_for_selector(".slide img")
    page.keyboard.press("Escape")


def take_all(browser, rig):
    """Take the pictures: editor and presenting with the cell's plot, source text, file tree."""
    page = open_page(browser, rig, "light")
    rig.connect(TARGET)
    run_plot(page)
    tab(page, "home")
    shoot(page, "editor-light")
    page.close()

    page = open_page(browser, rig, "dark")
    run_plot(page)
    page.keyboard.press("f")
    page.wait_for_function("document.querySelector('.deck-root').classList.contains('presenting')")
    settle(page)
    shoot(page, "presenting-dark")
    page.keyboard.press("Escape")
    go_to(page, 4)
    tab(page, "design")
    shoot(page, "design-dark")
    page.click("#ibar [data-view=explorer]")
    page.wait_for_selector("#ftree .ff:text-is('tour.md')")
    shoot(page, "files-dark")
    page.click("#ftree .ff:text-is('tour.md')")
    page.wait_for_selector(".cm-content")
    page.wait_for_timeout(500)
    shoot(page, "source-dark")
    page.close()


if __name__ == "__main__":
    main()
