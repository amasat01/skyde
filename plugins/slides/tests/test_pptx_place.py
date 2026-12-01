"""The .pptx post carries where the stage lays every piece of a slide out, and the layout it shows.

The oracle is the live stage: the page's own DOM, measured by the test while each slide is shown,
never the function that builds the post.
"""

import base64
import json

from helpers import THEME, VIEW, export_row, ready, settle
from pictures import png_bytes

PICTURE = "data:image/png;base64," + base64.b64encode(png_bytes(200, 100)).decode()

# slide 1: no `layout:` (the view shows `default`); 2: two columns with a picture; 3: the title
# layout with a subtitle; 4: the `code` layout with a cell in the flow
DECK = f"""# Plain

Body *one*

![]({PICTURE})

---
layout: two-cols
---
# Columns

::left::

Left *one*

![]({PICTURE})

::right::

Right two

---
layout: title
---
# Big title

Sub line

---
layout: code
---
# Code

```{{code-cell}} python
:id: a
print(1)
```
"""

GAUGES_DECK = "# Load\n\n```{gauges}\n```\n"


# the boxes the stage marks (`data-box`), and the post's role names for them
LIVE = """(() => {
  const slide = document.querySelector('#stage .slide'), s = slide.getBoundingClientRect();
  const pct = (el) => { const r = el.getBoundingClientRect(); return [
    (r.left - s.left) / s.width * 100, (r.top - s.top) / s.height * 100,
    r.width / s.width * 100, r.height / s.height * 100]; };
  const boxes = Object.fromEntries([...slide.querySelectorAll('[data-box]')]
    .map((el) => [el.dataset.box, pct(el)]));
  const images = [...slide.querySelectorAll('.md img')].filter((i) => !i.closest('.slot')).map(pct);
  const slot = slide.querySelector('.slot[data-for]');
  return {layout: slide.dataset.layout, boxes, images, slot: slot && pct(slot)};
})()"""


def posted_spec(p):
    """The spec the page posts for the .pptx export."""
    with p.expect_request(lambda r: r.method == "POST" and "export" in r.url) as request:
        export_row(p, "pptx")
    return json.loads(request.value.post_data)["spec"]


def within(got, want, tolerance=0.5):
    """True when two [x, y, w, h] percent rects agree to `tolerance` percent of the slide."""
    return all(abs(a - b) <= tolerance for a, b in zip(got, want, strict=True)) and len(got) == 4


def rect_list(rect):
    """The [x, y, w, h] of a posted rect."""
    return [rect[k] for k in "xywh"]


def test_each_slide_is_posted_with_the_layout_and_the_rects_the_stage_shows_it_at(open_deck):
    p = ready(open_deck(DECK, theme=THEME, **VIEW))
    spec = posted_spec(p)
    assert len(spec["slides"]) == 4
    for index, slide in enumerate(spec["slides"]):
        if index:
            p.keyboard.press("ArrowRight")
            p.wait_for_function(
                "n => document.querySelector('#pos')?.textContent.startsWith(n)",
                arg=f"{index + 1}/",
            )
            settle(p)
        live = p.evaluate(LIVE)
        assert slide["layout"] == live["layout"], index
        flow = [i for i in slide["items"] if i.get("role")]
        assert flow, index
        for posted in flow:
            if posted["type"] == "md":
                assert within(rect_list(posted["stage"]), live["boxes"][posted["role"]]), (
                    index,
                    posted["role"],
                )
            else:
                assert within(rect_list(posted["stage"]), live["slot"]), (index, posted["type"])
        pictures = [rect_list(r) for i in slide["items"] for r in i.get("images", [])]
        assert len(pictures) == len(live["images"]), index
        assert all(within(a, b) for a, b in zip(pictures, live["images"], strict=True)), index
    assert [s["layout"] for s in spec["slides"]] == ["default", "two-cols", "title", "code"]
    assert p.errors == []


def test_a_gauges_item_in_the_flow_is_posted_at_the_size_the_live_stage_gives_it(open_deck):
    p = ready(open_deck(GAUGES_DECK, **VIEW))
    live = p.evaluate(
        "(() => { const s = document.querySelector('#stage .slide').getBoundingClientRect();"
        " const r = document.querySelector('#stage .slot[data-gauges]').getBoundingClientRect();"
        " return [(r.left - s.left) / s.width * 100, (r.top - s.top) / s.height * 100,"
        " r.width / s.width * 100, r.height / s.height * 100]; })()"
    )
    (gauges,) = [i for i in posted_spec(p)["slides"][0]["items"] if i["type"] == "gauges"]
    assert live[3] > 0 and within(rect_list(gauges["stage"]), live)
    assert p.evaluate("document.querySelectorAll('.gauges').length") == 1


LIVE_ONLY = {
    "terminal": "```{terminal}\n```",
    "web": "```{web}\n:port: 8050\n```",
    "control": "```{control}\n:var: n\n:kind: slider\n:min: 0\n:max: 10\n```",
    "qr": "```{qr}\n:for: remote\n```",
}


def test_every_live_only_item_in_the_flow_is_posted_at_the_size_the_live_stage_gives_it(open_deck):
    deck = "\n\n---\n\n".join(f"# {kind}\n\n{text}" for kind, text in LIVE_ONLY.items())
    p = ready(open_deck(deck, **VIEW))
    spec = posted_spec(p)
    for index, kind in enumerate(LIVE_ONLY):
        if index:
            p.keyboard.press("ArrowRight")
            p.wait_for_function(
                "n => document.querySelector('#pos')?.textContent.startsWith(n)",
                arg=f"{index + 1}/",
            )
            settle(p)
        live = p.evaluate(
            "(k => { const s = document.querySelector('#stage .slide').getBoundingClientRect();"
            " const r = document.querySelector(`#stage .slot[data-${k}]`).getBoundingClientRect();"
            " return [(r.left - s.left) / s.width * 100, (r.top - s.top) / s.height * 100,"
            " r.width / s.width * 100, r.height / s.height * 100]; })",
            kind,
        )
        (posted,) = [i for i in spec["slides"][index]["items"] if i["type"] == kind]
        assert live[3] > 0 and within(rect_list(posted["stage"]), live), (kind, live, posted)
    assert p.evaluate("document.querySelectorAll('.term-host').length") <= 1
