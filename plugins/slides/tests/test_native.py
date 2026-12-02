"""Tests of native docs themes.

They cover the article chain, header, layouts and masters, buttons, and docs CSS kept away from the
terminal.
"""

from helpers import WEB, connect, settle, until

NATIVE = {
    "css": "native.css",
    "html_attrs": {"data-theme": "dark", "class": "site"},
    "body_class": "bodyc",
    "article": [
        {"tag": "div", "class": "bd-container", "attrs": {}},
        {"tag": "main", "class": "bd-main", "attrs": {"role": "main"}},
        {"tag": "article", "class": "bd-article", "attrs": {}},
    ],
    ("header"): (
        '<header class="bar"><a><img src="/plugins/slides/api/theme_asset/abc123/logo.png" '
        'alt=""><span>FX</span></a><script>window.__pwn = 1</script></header>'
    ),
    "footer": '<footer class="foot">footer text</footer>',
    "sidebar": {
        "container": "",
        "nav": "",
        "ul": "navul",
        "li": "navli",
        "a": "navlink",
        "current_li": "",
        "current_a": "cur",
        "nested_ul": "",
    },
    "stats": {},
}
THEME = {**WEB, "native": NATIVE}
CSS = (
    ".docs-native .md p { color: rgb(1, 2, 3); } .docs-native .bar { padding: 7px; } @font-face { "
    'font-family: X; src: url("/plugins/slides/api/theme_asset/abc123/x.woff2") format("woff2"); }'
)
DECK = """---
title: x
template_footer: true
---
# One

para

---
layout: docs
---
# Two

more

---
layout: title
---
# Three

```{code-cell} python
:id: c
print(1)
```
"""


def themed(open_deck, deck=DECK, theme=THEME, css=CSS):
    reqs = []

    def before(pg):
        pg.on("request", lambda r: reqs.append(r.url))
        pg.route(
            "**/plugins/slides/api/theme_asset/abc123/native.css*",
            lambda r: r.fulfill(body=css, content_type="text/css"),
        )

    p = open_deck(deck, theme=theme, before=before, viewport={"width": 1600, "height": 900})
    p.reqs = reqs
    p.wait_for_selector("#stage .docs-native")
    return p


def test_native_root_chain_header_inside_the_article_and_css_scoped(open_deck, rig):
    p = themed(open_deck)
    assert p.get_attribute(
        "#stage .docs-native", "data-theme"
    ) == "dark" and "site bodyc" in p.get_attribute("#stage .docs-native", "class")
    assert (
        p.locator(
            ".docs-native > .bd-container > main.bd-main > article.bd-article > header.bar"
        ).count()
        == 1
    )  # the header sits where the page has it
    assert (
        p.locator(".docs-native header script").count() == 0 and p.evaluate("window.__pwn") is None
    )
    assert (
        p.locator("article.bd-article .nat-body .md p").inner_text() == "para"
        and p.locator("footer.foot").count() == 1
    )
    p.wait_for_function("document.getElementById('native-css')?.dataset.ready")
    assert (
        p.evaluate("getComputedStyle(document.querySelector('#stage .md p')).color")
        == "rgb(1, 2, 3)"
    )
    assert (
        p.evaluate("getComputedStyle(document.querySelector('#top')).color") != "rgb(1, 2, 3)"
        and p.evaluate("getComputedStyle(document.querySelector('#top .light')).width") == "8px"
    )
    assert any(
        "/plugins/slides/api/theme_asset/abc123/logo.png" in u and f"token={rig.token}" in u
        for u in p.reqs
    )  # cache assets carry the token
    assert f'url("/plugins/slides/api/theme_asset/abc123/x.woff2?token={rig.token}")' in p.evaluate(
        "document.getElementById('native-css').textContent"
    )


def test_docs_layout_lists_the_slide_titles_and_follows_edits(open_deck):
    p = themed(open_deck)
    p.keyboard.press("ArrowRight")
    p.wait_for_function("document.querySelector('#pos')?.textContent === '2/3'")
    settle(p)
    assert p.locator(".nat-nav li a").all_inner_texts() == ["One", "Two", "Three"]
    assert (
        p.get_attribute(".nat-nav li:nth-child(2) a", "class") == "navlink cur"
        and p.get_attribute(".nat-nav li:nth-child(2) a", "aria-current") == "page"
    )
    assert p.get_attribute("#stage .nat-nav ul", "class") == "navul"
    p.dblclick("#stage .slide h1")
    p.fill("textarea.inline", "Zwei")
    p.keyboard.press("Enter")
    assert p.locator(".nat-nav li a").all_inner_texts() == ["One", "Zwei", "Three"]


def test_native_layouts_and_masters_and_cells_stay_usable(open_deck):
    p = themed(open_deck)
    connect(p)
    p.keyboard.press("End")
    p.wait_for_function("document.querySelector('#pos')?.textContent === '3/3'")
    settle(p)
    assert (
        p.get_attribute("#stage .slide", "data-layout") == "title"
        and p.locator(".nat-nav").count() == 0
    )
    p.click(".cell .run")
    p.wait_for_selector(".cell[data-status=ok]")
    assert [o["code"] for o in p.ops() if o["op"] == "execute"] == ["print(1)"] and p.evaluate(
        "!!document.querySelector('.cell .cm-editor')"
    )
    assert p.locator("#thumbs .th").count() == 3 and p.errors == []


def test_a_deck_theme_background_wins_over_the_sites_on_a_native_slide(open_deck):
    deck = DECK.replace("title: x", 'title: x\ntheme: {background: "#0a1210"}')
    p = themed(open_deck, deck)
    paint = p.evaluate(
        """() => {
          const slide = document.querySelector('#stage .slide.nat');
          return [getComputedStyle(slide).backgroundColor,
                  getComputedStyle(slide.querySelector('.docs-native')).backgroundColor];
        }"""
    )
    assert paint == ["rgb(10, 18, 16)", "rgba(0, 0, 0, 0)"] and p.errors == []


def test_a_shape_fills_its_box_on_a_code_slide(open_deck):
    shape = "::: shape {#bar x=0 y=90 w=100 h=2 kind=rect fill=red}\n:::\n"
    deck = f"---\ntitle: x\nlayout: code\ntemplate_footer: true\n---\n{shape}# T\n"
    p = themed(open_deck, deck)
    box = p.evaluate(
        """() => {
          const slide = document.querySelector('#stage .slide').getBoundingClientRect();
          const svg = document.querySelector('#stage .block.shape > svg').getBoundingClientRect();
          return svg.width / slide.width;
        }"""
    )
    assert box > 0.99 and p.errors == []


def test_template_header_false_leaves_out_the_site_header(open_deck):
    deck = DECK.replace("template_footer: true", "template_footer: true\ntemplate_header: false")
    p = themed(open_deck, deck)
    assert p.locator(".docs-native header.bar").count() == 0 and p.errors == []


def test_no_native_keeps_todays_look(open_deck):
    p = open_deck(DECK, theme=WEB, viewport={"width": 1600, "height": 900})
    p.wait_for_selector(".slide")
    assert p.locator(".docs-native").count() == 0 and p.locator("#native-css").count() == 0


def test_native_title_hero_and_primary_button(open_deck):
    deck = (
        "---\nlayout: title\ntemplate_footer: true\n---\n# Hero\n\nA muted subtitle with [a "
        "link](x).\n"
    )
    p = themed(open_deck, deck)
    a = ".nat-body .md a"
    assert p.get_attribute(a, "class") == "btn btn-primary nat-cta"
    assert (
        p.evaluate(
            "parseFloat(getComputedStyle(document.querySelector('.nat-body h1')).fontSize) > 60"
        )
        and p.evaluate("document.documentElement.hasAttribute('data-nbtn')") is False
    )
    assert (
        p.evaluate("getComputedStyle(document.querySelector('.nat-cta')).borderRadius") != "0px"
    )  # the accent pill when the docs have no .btn-primary


def test_native_primary_button_when_the_docs_have_one(open_deck):
    p = themed(
        open_deck,
        "---\nlayout: title\n---\n# Hero\n\n[go](x)\n",
        css=".docs-native .btn-primary { background: rgb(9, 9, 9); }",
    )
    p.wait_for_function("document.documentElement.hasAttribute('data-nbtn')")
    assert (
        p.evaluate("getComputedStyle(document.querySelector('.nat-cta')).backgroundColor")
        == "rgb(9, 9, 9)"
    )


def test_docs_css_cannot_letter_space_the_terminal(open_deck):
    p = themed(
        open_deck,
        "# T\n```{terminal}\n:x: 5\n:y: 30\n:w: 80\n:h: 40\n```\n",
        css=".docs-native * { letter-spacing: 6px; word-spacing: 9px; }",
    )
    p.wait_for_function("document.getElementById('native-css')?.dataset.ready")
    p.wait_for_selector(".xterm-rows")
    until(lambda: p.sent("term_open"))
    p.host_event({"ev": "term_output", "data": "abcdefghij"})
    p.wait_for_function("document.querySelector('.xterm-rows')?.textContent.includes('abcdefghij')")
    r = p.evaluate("""(() => { const m = document.querySelector('.xterm-char-measure-element'),
          s = [...document.querySelectorAll('.xterm-rows span')].find((e) =>
          e.textContent.includes('abcdefghij'));
      return [getComputedStyle(s).letterSpacing,
        m.getBoundingClientRect().width / m.textContent.length,
        s.getBoundingClientRect().width / s.textContent.length]; })()""")
    assert r[0] == "normal" and abs(r[1] - r[2]) < 0.6, r
