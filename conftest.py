"""Fixtures of the browser tests, shared by the host's tests and each plugin's tests.

They provide a host process behind a recording proxy, a browser page opened on a deck, and a
planted world. They live at the rootdir so that `tests/` and `plugins/<id>/tests/` reach them
from one place.
"""

import os
import shutil
import sys
import tempfile

import pytest
from helpers import PRES, VIEW, op, open_rig_page
from playwright.sync_api import sync_playwright

from tests.harness import browser as browsers
from tests.harness.rig import Rig
from tests.harness.world import OWNER_FILE, World, mark_owner, sweep_stale_worlds


def pytest_sessionstart(session):
    """Clean up after earlier runs that were killed before their worlds were closed."""
    sweep_stale_worlds(tempfile.gettempdir())


@pytest.fixture(autouse=True)
def tempfiles_are_removed(tmp_path_factory, monkeypatch):
    """Point Python's temporary folder at one folder of the test and fail if it is not empty after.

    A test or a rig that creates a temporary file or folder through `tempfile` must remove it. The
    folder sits directly under the system's temporary folder, not under pytest's `tmp_path`: a
    unix socket made in a temporary folder must fit its path in 104 bytes on macOS.
    """
    tmp_path_factory.getbasetemp()  # pytest's own folder is made before the redirect, not in it
    folder = tempfile.mkdtemp(prefix="skyde")
    mark_owner(folder)
    monkeypatch.setattr(tempfile, "tempdir", folder)
    yield
    leftovers = [name for name in os.listdir(folder) if name != OWNER_FILE]
    shutil.rmtree(folder)
    assert leftovers == []


@pytest.fixture
def world(tmp_path):
    """A planted machine for a host process to run against; closed after the test."""
    with World(tmp_path) as planted:
        yield planted


@pytest.fixture(scope="module")
def browser():
    """The browser shared by the module's tests (Chrome, or WebKit with SKYDE_BROWSER=webkit)."""
    with sync_playwright() as playwright:
        shared = browsers.launch(playwright)
        yield shared
        shared.close()


@pytest.fixture(autouse=True)
def no_csp_violation(request):
    """Fail a test whose pages broke the content security policy, whatever the test asserts."""
    if "browser" not in request.fixturenames:
        yield
        return
    browser = request.getfixturevalue("browser")
    browser.csp_violations.clear()
    yield
    assert browser.csp_violations == []


@pytest.fixture
def rig(world):
    """The rig: a host process on a deck in the world, behind the recording proxy.

    The world's ssh config lists `alpha` (key login) and `authhost` (password `pw`).
    """
    world.ssh_alias("alpha")
    world.ssh_alias("authhost", password="pw")
    running = Rig(world)
    yield running
    running.close()


def _open(browser, rig, query="", before=None, **kw):
    pg = browser.new_page(**kw)
    pg.add_init_script(
        "try { localStorage.setItem('skyde.plugin.slides.noshareask', '1'); } catch {}"
    )  # the share question is tested on its own; other tests present directly
    pg.on("dialog", lambda d: d.accept())  # a prompt of a test that still uses one
    # confirmAction() asks in the page: answer yes whenever the question shows, unless the test
    # sets window.__answerAsksMyself to answer it
    pg.add_init_script(
        """
        (() => {
          const yes = () => {
            if (window.__answerAsksMyself) return;
            document.querySelector('dialog.ptrust [data-ask=yes]')?.click();
          };
          const watch = () =>
            new MutationObserver(yes).observe(document.documentElement, {
              childList: true,
              subtree: true,
            });
          if (document.documentElement) watch();
          else document.addEventListener('DOMContentLoaded', watch);
        })();
        """
    )
    if before:
        before(pg)
    pg.add_init_script(
        (
            "const _s = WebSocket.prototype.send; window.__sent = []; WebSocket.prototype.send = "
            "function (d) { try { window.__sent.push(JSON.parse(d)); } catch {} return "
            "_s.call(this, d); };"
            # the page's own socket, and the unrecorded send, for `roundtrip`
            "window.__ping = (d) => _s.call(window.__ws, d); const _W = window.WebSocket; "
            "window.WebSocket = class extends _W { constructor(...a) { super(...a); "
            "window.__ws = this; } };"
        )
    )
    pg.sent = lambda op=None: [
        m for m in pg.evaluate("window.__sent") if op is None or m["op"] == op
    ]  # what the page sent (even ops this host build does not know)
    methods = []  # the slides service methods the page asked for, by name
    pg.on(
        "request",
        lambda r: (
            methods.append(r.url.split("?")[0].rsplit("/", 1)[-1])
            if "/plugins/slides/api/" in r.url
            else None
        ),
    )
    pg.requested = lambda method: [m for m in methods if m == method]
    pg.errors = []
    pg.on("pageerror", lambda e: pg.errors.append(str(e)))
    open_rig_page(pg, rig, query)
    pg.host_event = rig.broadcast
    pg.ops = lambda: list(rig.ops)
    return pg


@pytest.fixture
def page(browser, rig):
    """A page on the host, closed after the test."""
    pg = _open(browser, rig)
    yield pg
    pg.close()


@pytest.fixture
def open_deck(browser, rig):
    """Factory of a page showing a deck given as `text`, with optional `outputs` and `hash`.

    The deck is a file of the world, served by the host.
    """
    pages = []

    def f(text, outputs=None, hash="", theme=None, theme_error=None, untrusted=None, **kw):
        rig.set_deck(text, outputs, theme, theme_error, untrusted)
        pg = _open(browser, rig, **kw)
        pages.append(pg)
        if hash:
            pg.evaluate(f"location.hash = '{hash}'")
        return pg

    yield f
    for p in pages:
        p.close()


@pytest.fixture
def start(open_deck, browser, request):
    """Factory of a page with the sheet's `choice` selected; its contexts close after the test."""
    ctxs = []

    def f(choice, deck=None, **kw):
        p = op(
            open_deck, deck or request.module.DECK, viewport={"width": 1600, "height": 900}, **kw
        )
        p.keyboard.press("F5")
        p.wait_for_selector(".pshare")
        assert not p.evaluate(PRES)
        p.click(f".pshare button[data-share={choice}]")
        p.wait_for_function(PRES)
        return p

    def phone(url, w, h, touch=True, scheme="light", platform=None):
        """A page on a phone-sized context; `platform` is what the phone reports as its platform."""
        ctx = browser.new_context(
            color_scheme=scheme,
            viewport={"width": w, "height": h},
            has_touch=touch,
            is_mobile=touch,
            ignore_https_errors=True,
        )
        ctxs.append(ctx)
        if platform:
            ctx.add_init_script(
                "Object.defineProperty(Navigator.prototype, 'platform', "
                f"{{get: () => '{platform}'}});"
            )
        pg = ctx.new_page()
        pg.errors = []
        pg.on("pageerror", lambda e: pg.errors.append(str(e)))
        pg.goto(url)
        return pg

    f.phone = phone
    yield f
    for c in ctxs:
        c.close()


@pytest.fixture
def workspace_page(browser, rig):
    """(page, workspace folder, rig): a page on the host after it created a new workspace."""
    folder = rig.workspace()
    page = browser.new_page(**VIEW)
    page.add_init_script("localStorage.setItem('skyde.plugin.slides.noshareask', '1')")
    page.errors = []
    page.on("pageerror", lambda e: page.errors.append(str(e)))
    open_rig_page(page, rig)
    yield page, folder, rig
    page.close()


def set_host_path(request, monkeypatch, path):
    """Make `path` the PATH of whatever runs the host's commands: this process, and a world's host.

    The world's own `bin/` stays first, so a host there still finds the planted `python3`. The
    world's PATH is read when its host starts, so the fixtures of a test that has a world must
    run before the host does.
    """
    monkeypatch.setenv("PATH", path)
    if "world" in request.fixturenames:
        planted = request.getfixturevalue("world")
        planted.env["PATH"] = f"{planted.env['PATH'].split(':')[0]}:{path}"


@pytest.fixture
def with_ruff(request, monkeypatch):
    """The PATH of a host that has ruff: the dev environment's own bin folder."""
    bin_dir = os.path.dirname(sys.executable)
    assert os.path.exists(f"{bin_dir}/ruff"), "the dev environment must hold ruff"
    set_host_path(request, monkeypatch, f"{bin_dir}:/usr/bin:/bin")


@pytest.fixture
def without_ruff(request, monkeypatch, tmp_path):
    """The PATH of a host with Python and no ruff: one folder holding only a python3 link."""
    bare = tmp_path / "bare"
    bare.mkdir()
    (bare / "python3").symlink_to(shutil.which("python3", path=os.path.dirname(sys.executable)))
    assert not shutil.which("ruff", path=f"{bare}:/usr/bin:/bin")
    set_host_path(request, monkeypatch, f"{bare}:/usr/bin:/bin")
