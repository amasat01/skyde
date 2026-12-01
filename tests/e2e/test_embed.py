"""The {embed} slide item: a plugin's presented view on a slide, its still picture, its tab.

Host behaviour over the plugin contract; the graph plugin serves as the embedded view, and its
service half, the bus and the theme hooks are exercised through it.
"""

import json
import pathlib
import shutil

import pytest
from helpers import VIEW, export_row, open_rig_page, until
from pptx import Presentation
from pptx.enum.shapes import MSO_SHAPE_TYPE
from test_plugin_views import mcp

from tests.harness.rig import Rig

ROOT = pathlib.Path(__file__).resolve().parents[2]
DECK = """# One

```{embed} a.graph.json
:plugin: graph
:view: present
:x: 10
:y: 20
:w: 60
:h: 60
```

---

# Two
"""
EMBED = ".slot[data-embed]"
NODE = f"{EMBED} .node"
TOPIC = "graph/a.graph.json/n3"


@pytest.fixture
def platform(browser, world, tmp_path, request):
    """(page, workspace folder, rig): a two-slide deck whose first slide embeds a graph.

    `request.param`, when given, replaces the interactions the graph's presented view declares.
    """
    plugins = tmp_path / "plugins"
    shutil.copytree(ROOT / "plugins" / "graph", plugins / "graph")
    shutil.copytree(
        ROOT / "plugins" / "slides", plugins / "slides"
    )  # the exports and the deck routes ask it
    if hasattr(request, "param"):
        manifest = plugins / "graph" / "manifest.json"
        edited = json.loads(manifest.read_text())
        edited["views"][1]["embeddable"]["interactions"] = request.param
        manifest.write_text(json.dumps(edited))
    rig = Rig(world, plugins=plugins)
    try:
        folder = pathlib.Path(rig.workspace())
        (folder / "talk.md").write_text(DECK)
        shutil.copy(ROOT / "examples" / "demo.graph.json", folder / "a.graph.json")
        page = browser.new_page(**VIEW)
        page.add_init_script("localStorage.setItem('skyde.plugin.slides.noshareask', '1')")
        page.errors = []
        page.on("pageerror", lambda e: page.errors.append(str(e)))
        open_rig_page(page, rig)
        page.wait_for_selector(NODE)
        yield page, folder, rig
        page.close()
        assert page.errors == []
    finally:
        rig.close()


def seq(rig):
    """The sequence number of the scope topic on the bus, 0 before it has a message."""
    result = mcp(rig, "bus_read", {"topic": TOPIC})["result"]
    return 0 if result.get("isError") else json.loads(result["content"][0]["text"])["seq"]


def test_the_embedded_graph_draws_its_live_sparkline_from_the_service_over_the_bus(platform):
    page, _folder, rig = platform
    assert page.locator(NODE).count() == 3
    until(lambda: len((page.get_attribute(f"{EMBED} .spark", "points") or "").split()) == 256)
    until(lambda: seq(rig) > 0)


def test_only_the_declared_interaction_acts_while_presenting(platform):
    page, _folder, _rig = platform
    page.keyboard.press("f")
    page.click(f"{NODE}[data-id=n2]")
    until(lambda: page.locator(f"{NODE}.selected").count() == 1)
    assert page.get_attribute(f"{NODE}.selected", "data-id") == "n2"


@pytest.mark.parametrize("platform", [[]], indirect=True)
def test_an_interaction_the_manifest_does_not_declare_does_nothing(platform):
    page, _folder, _rig = platform
    page.keyboard.press("f")
    page.click(f"{NODE}[data-id=n2]")
    page.wait_for_timeout(300)
    assert page.locator(f"{NODE}.selected").count() == 0


def test_a_double_click_opens_the_views_own_tab_and_the_ribbon_follows_it(platform):
    page, _folder, _rig = platform
    assert page.is_hidden("#rtabs [data-tab=graph-graph]")  # an embed adds nothing to the ribbon
    page.dblclick(EMBED)
    until(lambda: "a.graph.json" in page.locator("#ed-tabs [role=tab]").all_inner_texts())
    until(lambda: page.is_visible("#rtabs [data-tab=graph-graph]"))


def test_the_view_pauses_off_screen_and_resumes_when_shown_again(platform):
    page, _folder, rig = platform
    until(lambda: seq(rig) > 0)
    page.click("#thumbs .th:nth-child(2)")
    until(lambda: page.is_hidden(EMBED))
    page.wait_for_timeout(1500)  # the stills of the thumbnails also lease the graph, briefly
    quiet = seq(rig)
    page.wait_for_timeout(600)
    assert seq(rig) == quiet
    page.click("#thumbs .th:nth-child(1)")
    until(lambda: seq(rig) > quiet)


def test_the_still_is_a_picture_in_the_pptx_export_the_thumbnail_and_the_slide_renders(
    platform, tmp_path
):
    page, folder, _rig = platform
    thumb = (
        "document.querySelector('#thumbs .th .tb').root.querySelector('.embed-still')?.src ?? ''"
    )
    until(lambda: page.evaluate(thumb).startswith("data:image/png;base64,"))
    with page.expect_download() as download:
        export_row(page, "pptx")
    out = tmp_path / "x.pptx"
    download.value.save_as(out)
    pictures = [
        s for s in Presentation(str(out)).slides[0].shapes if s.shape_type == MSO_SHAPE_TYPE.PICTURE
    ]
    assert [p.image.content_type for p in pictures] == ["image/png"]
    export_row(page, "renders")
    page.wait_for_selector("#toast:has-text('Rendered 2 slides')")
    assert (folder / ".skyde" / "renders" / "1.png").stat().st_size > 5000


def test_a_theme_change_reaches_the_view_through_host_theme(platform):
    page, _folder, _rig = platform
    spark = f"{EMBED} .spark"
    before = page.get_attribute(spark, "stroke")
    page.evaluate(
        "(() => { const t = document.querySelector('#ap-theme');"
        " t.value = t.value === 'expressive' ? 'glass' : 'expressive';"
        " t.dispatchEvent(new Event('change', { bubbles: true })); })()"
    )
    until(lambda: page.get_attribute(spark, "stroke") not in (None, before))


def test_a_still_waits_for_the_views_first_bus_value(platform):
    page, _folder, _rig = platform
    points = page.evaluate(
        """async () => {
  const plugins = await import('/plugins.js');
  const box = document.body.appendChild(document.createElement('div'));
  const view = await plugins.mountEmbedded(
    { plugin: 'graph', view: 'present', target: 'a.graph.json' }, box);
  await view.settled();
  const points = box.querySelector('.spark').getAttribute('points') ?? '';
  view.close();
  box.remove();
  return points.split(' ').length;
}"""
    )
    assert points == 256


def test_a_state_change_of_an_embedded_view_is_one_deck_edit_saved_with_the_deck(platform):
    page, folder, _rig = platform
    page.keyboard.press("f")
    page.click(f"{NODE}[data-id=n2]")
    page.keyboard.press("f")
    page.click("#save-btn")
    until(lambda: ':state: {"selected":"n2"}' in (folder / "talk.md").read_text())
    page.click("#undo-btn")
    page.click("#save-btn")
    until(lambda: ":state:" not in (folder / "talk.md").read_text())


def test_a_state_write_back_keeps_the_live_view_in_place(platform):
    # the edit that writes `:state:` rebuilds the slide; the view that made the change stays
    # mounted in its box (no blank frame), only an edit from elsewhere mounts it afresh
    page, folder, _rig = platform
    page.evaluate("document.querySelector('#stage .slot[data-embed] .embed').dataset.mark = 'live'")
    page.keyboard.press("f")
    page.click(f"{NODE}[data-id=n2]")
    page.keyboard.press("f")
    page.click("#save-btn")
    until(lambda: ':state: {"selected":"n2"}' in (folder / "talk.md").read_text())
    assert page.evaluate("document.querySelector('#stage .slot[data-embed] .embed').dataset.mark")
    assert page.locator(f"#stage {NODE}").count() > 0
