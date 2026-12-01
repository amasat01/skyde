"""The slides tests' shared pieces: this folder on the import path, the StubHost and the `half`.

The shared test steps are modules of this folder; the slides half is the Rust binary halfproc runs.
"""

import pathlib
import sys

HERE = pathlib.Path(__file__).resolve().parent
sys.path[:0] = [str(HERE)]

import os  # noqa: E402  (after the path is set)

import pytest  # noqa: E402
from halfproc import Half, StubHost  # noqa: E402


@pytest.fixture
def half(tmp_path):
    """The Rust slides half as a process, its host requests answered by `half.stub` (a StubHost).

    Its state folder is under `tmp_path`, so built themes are cached there.
    """
    running = Half(StubHost(), state=tmp_path / "state")
    yield running
    running.close()


def pytest_collection_modifyitems(config, items):
    """Deselect the `chromium_only` tests when the suite runs in WebKit.

    Playwright can print a page to PDF only in headless Chromium; the app's own PDF is the
    native webview's print, which a browser-driven test cannot reach.
    """
    if os.environ.get("SKYDE_BROWSER", "chrome") != "webkit":
        return
    dropped = [item for item in items if item.get_closest_marker("chromium_only")]
    if dropped:
        config.hook.pytest_deselected(items=dropped)
        items[:] = [item for item in items if item not in dropped]


@pytest.fixture(scope="session")
def google_like_template(tmp_path_factory):
    """The path of the generated Google-export-like template (see google_like_template.py)."""
    from google_like_template import build_google_like_template

    path = tmp_path_factory.mktemp("template") / "google-like.pptx"
    build_google_like_template(path)
    return path
