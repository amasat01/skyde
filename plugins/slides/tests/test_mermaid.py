"""Mermaid diagrams: lazy loading, errors, theme-derived colours and the Diagram style panel."""

from helpers import THEME, VIEW, open_edit, ready, rgb, save


def test_mermaid_lazy_and_errors(open_deck):
    reqs = []
    p = open_edit(
        open_deck,
        "# A\n\nplain\n",
        before=lambda pg: pg.on("request", lambda r: reqs.append(r.url)),
    )
    assert not any("mermaid" in u for u in reqs)  # no mermaid block: the bundle is never fetched
    d = (
        "# D\n::: block {#g x=5 y=25 w=50 h=50}\n```mermaid\ngraph LR\n  A[Start] --> B{Ok?}\n  B "
        "--> C[Done]\n```\n:::\n\n---\n# E\n::: block {#h x=5 y=25 w=50 h=30}\n```mermaid\ngraph "
        "LR\n  A --> -->\n```\n:::\n"
    )
    p = open_edit(open_deck, d, before=lambda pg: pg.on("request", lambda r: reqs.append(r.url)))
    p.wait_for_selector("#stage .slide .mermaid svg", timeout=20000)
    assert any("mermaid.js" in u for u in reqs)
    assert (
        p.evaluate(
            (
                "getComputedStyle(document.querySelector('.mermaid svg .node rect, .mermaid svg "
                ".node polygon')).fill"
            )
        )
        != "rgb(236, 236, 255)"
    )  # theme colours, not mermaid's default
    p.evaluate("location.hash = '#/2'")
    p.wait_for_selector("#stage .slide .mermaid.err")
    assert p.inner_text("#stage .slide .mermaid.err").strip()
    assert not p.errors


LIGHT = {
    **THEME,
    "tokens": {
        **THEME["tokens"],
        "--fg": "#102030",
        "--bg": "#FFFFFF",
        "--accent1": "#D62828",
        "--accent2": "#1B6CA8",
    },
}


G = "graph LR\n  A[Start] --> B{Ok?}\n  B --> C[Done]\n"


def deck(attrs="", head="", body=G):
    return (
        f"{head}# D\n::: block {{#g x=10 y=25 w=50 h=50{(' ' + attrs) if attrs else ''}}}\n"
        f"```mermaid\n{body}```\n:::\n"
    )


def open_diagram(open_deck, text, **kw):
    p = open_deck(
        text, **VIEW, **kw
    )  # open at the final size: a resize after load re-fits the stage later
    ready(p)
    p.wait_for_selector("#stage .mermaid svg", timeout=20000)
    return p


def rect(p, sel):
    return p.evaluate(
        (
            "s => { const r = document.querySelector(s).getBoundingClientRect(); return [r.width, "
            "r.height]; }"
        ),
        sel,
    )


def colours(p):
    return p.evaluate("""() => { const n = document.querySelector(
          '#stage .mermaid .node rect, #stage .mermaid .node polygon'),
        l = document.querySelector('#stage .mermaid .nodeLabel, #stage .mermaid .node text');
      const c = getComputedStyle(n), t = getComputedStyle(l); return [c.fill, c.stroke, t.color ||
        t.fill]; }""")


def hand(p):
    return p.evaluate("document.querySelectorAll('#stage .mermaid .rough-node').length")


def test_fit_contain_fills_and_natural_keeps(open_deck):
    p = open_diagram(open_deck, deck())
    bw, bh = rect(p, "#stage .slot[data-block]")
    sw, sh = rect(p, "#stage .mermaid svg")
    assert (
        sw >= bw * 0.97 or sh >= bh * 0.97 and abs(sw / sh - 3.0) < 3
    )  # fills one dimension; aspect kept
    assert sw > 330  # the natural size is ~ 320 px wide at this scale
    p2 = open_diagram(open_deck, deck("fit=natural"))
    nw, _ = rect(p2, "#stage .mermaid svg")
    assert nw < sw * 0.8


def test_colours_follow_the_theme_tokens(open_deck):
    out = {}
    for name, th, fg, acc in (
        ("dark", THEME, "#FFFFFF", "#E4572E"),
        ("light", LIGHT, "#102030", "#D62828"),
    ):
        p = open_diagram(open_deck, deck(), theme=th)
        fill, stroke, text = colours(p)

        def want(h):
            return [str(int(h[i : i + 2], 16)) for i in (1, 3, 5)]

        assert [str(int(float(x))) for x in rgb(stroke)] == want(acc), (name, stroke)
        assert [str(int(float(x))) for x in rgb(text)] == want(fg), (name, text)
        assert fill != "rgb(236, 236, 255)" and rgb(fill) != rgb(
            stroke
        )  # not Mermaid's default lavender, a tint
        out[name] = fill
    assert out["dark"] != out["light"]


def test_layers_deck_default_then_block_override(open_deck):
    assert hand(open_diagram(open_deck, deck())) == 0  # theme default: classic
    p = open_diagram(open_deck, deck(head="---\nmermaid: look=handDrawn\n---\n"))
    assert hand(p) > 0  # deck key: hand drawn
    p = open_diagram(open_deck, deck("look=classic", head="---\nmermaid: look=handDrawn\n---\n"))
    assert hand(p) == 0  # block attribute wins
    p = open_diagram(open_deck, deck("curve=step radius=0 line=6"))
    assert (
        p.evaluate("getComputedStyle(document.querySelector('#stage .node rect')).strokeWidth")
        == "6px"
    )
    p = open_diagram(open_deck, deck("palette=accents"), theme=THEME)
    fills = p.evaluate(
        (
            "[...document.querySelectorAll('#stage .mermaid .node')].map(n => "
            "getComputedStyle(n.querySelector('rect, polygon')).fill)"
        )
    )
    assert len(set(fills)) >= 2  # accent1, accent2 (accent3 falls back to accent1)


def test_panel_writes_attrs_one_undo(open_deck, rig):
    p = open_diagram(open_deck, deck())
    p.click("#stage .slot[data-block]", button="right")
    p.click("#menu button:text-is('Diagram style…')")
    p.wait_for_selector("#mmstyle .mermaid svg")
    p.select_option("#mmstyle select[aria-label=Look]", "handDrawn")
    p.wait_for_function("document.querySelectorAll('#stage .mermaid .rough-node').length > 0")
    t = save(p, rig)
    assert "look=handDrawn" in t
    p.select_option("#mmstyle select[aria-label=Curve]", "step")
    p.click("#mmstyle button:text-is('Use as deck default')")
    t = save(p, rig)
    assert (
        "mermaid: look=handDrawn curve=step" in t
        and "look=handDrawn}" not in t.split("---")[-1].split("::: block")[1]
    )
    p.keyboard.press("ControlOrMeta+z") if False else p.evaluate("document.activeElement?.blur()")
    p.click("#mmstyle button:text-is('Close')")
    p.click("#stage", position={"x": 5, "y": 5})
    p.keyboard.press("ControlOrMeta+z")
    t2 = save(p, rig)
    assert (
        "mermaid:" not in t2 and "look=handDrawn" in t2 and "curve=step" in t2
    )  # one undo undid the whole "use as default"
    assert not p.errors


def test_a_diagram_queued_while_its_slide_is_detached_takes_the_slide_colours_once_attached(
    open_deck,
):
    # the stage can queue a slide's diagram before the slide is in the document; a detached
    # element has no computed style, so drawing then would paint every colour black
    p = open_edit(open_deck, "# A\n\nplain\n")
    fills = p.evaluate(
        """async () => {
          const { renderDiagram, diagramsDrawn } = await import('/plugins/slides/page/rich.js');
          const stage = document.getElementById('stage');
          const slideWith = () => {
            const slide = Object.assign(document.createElement('div'), { className: 'slide' });
            const box = Object.assign(document.createElement('div'), { className: 'mermaid' });
            slide.append(box);
            return [slide, box];
          };
          const src = 'graph LR\\n  A --> B';
          const [early, earlyBox] = slideWith();
          stage.append(early);
          renderDiagram(earlyBox, src, {});
          await diagramsDrawn();
          const [late, lateBox] = slideWith();
          renderDiagram(lateBox, src, {});
          await diagramsDrawn();
          const drawnDetached = lateBox.querySelector('svg') !== null;
          stage.append(late);
          while (!lateBox.querySelector('svg')) await new Promise((r) => setTimeout(r, 20));
          await diagramsDrawn();
          const fill = (box) =>
            getComputedStyle(box.querySelector('.node rect, .node polygon')).fill;
          return [drawnDetached, fill(earlyBox), fill(lateBox)];
        }"""
    )
    drawn_detached, attached_fill, late_fill = fills
    assert not drawn_detached
    assert late_fill == attached_fill and late_fill != "rgb(0, 0, 0)"
