"""The theme methods of the slides service through the host's generic route.

A request needs the token and, as a POST, an Origin; a theme file is served from the plugin's
cache folder behind strict name patterns.
"""

import pytest
from deckapi import call
from hosted import serving

LOGO = b"<svg xmlns='http://www.w3.org/2000/svg'/>"
KEY = "a" * 40


@pytest.fixture
async def served(tmp_path):
    """(base URL with its token, http session) over a deck and a theme cache holding files."""

    def plant(folder):
        (folder / "talk.md").write_text("# One\n")
        (folder.parent / "secret.png").write_bytes(b"x")
        cache = folder.parent / ".cache" / "skyde" / "plugins" / "slides" / "themes" / KEY
        cache.mkdir(parents=True)
        (cache / "logo.svg").write_bytes(LOGO)
        (cache / "font0.woff2").write_bytes(b"wOF2")
        (cache / "theme.json").write_text("{}")

    async with serving(tmp_path, plant) as (http, base, _):
        yield base, http


async def test_the_theme_method_reports_no_theme_and_a_load_error_as_the_initial_load_does(served):
    server, http = served
    here = server.make_url("/api/deck").with_query(token=server.token)
    assert await (await call(http, here, "theme", {})).json() == {"theme": None}
    reply = await (await call(http, here, "theme", {"template": "missing.pptx"})).json()
    assert reply["theme"] is None and "missing.pptx" in reply["theme_error"]
    assert (await call(http, server.make_url("/api/deck"), "theme", {})).status == 403  # no token


async def test_a_theme_file_is_served_with_the_page_token_and_the_origin_guard(served):
    server, http = served

    def asset(tail):
        return server.make_url(f"/plugins/slides/api/theme_asset/{tail}")

    got = await http.get(asset(f"{KEY}/logo.svg").with_query(token=server.token))
    assert got.status == 200 and await got.read() == LOGO and got.content_type == "image/svg+xml"
    assert "frame-ancestors" in got.headers["Content-Security-Policy"]
    assert (
        await http.get(asset(f"{KEY}/font0.woff2").with_query(token=server.token))
    ).status == 200
    assert (await http.get(asset(f"{KEY}/logo.svg"))).status == 403  # no token
    foreign = await http.get(
        asset(f"{KEY}/logo.svg"),
        headers={"Origin": "http://evil.example"},
        params={"token": server.token},
    )
    assert foreign.status == 403


@pytest.mark.parametrize(
    "tail",
    [
        f"{'a' * 40}/theme.json",  # not an allowed file type
        f"{'a' * 40}/nope.png",  # not in the cache
        f"{'a' * 40}/..%2fsecret.png",  # traversal
        "short/logo.svg",  # not a hash
        f"{'a' * 40}/x/logo.svg",  # not one folder deep
    ],
)
async def test_a_theme_file_outside_the_patterns_or_the_cache_is_a_404(served, tail):
    server, http = served
    url = server.make_url("/plugins/slides/api/theme_asset/" + tail).with_query(token=server.token)
    assert (await http.get(url)).status == 404
