"""A web-docs theme (assets, code tokens, default logo) applied by the frontend."""

from helpers import WEB, at

DECK = "---\ntemplate: docs\n---\n# One\n```{code-cell} python\n:id: a\nx = 1\n```\n"


def style(p, name, sel="#stage"):
    return p.evaluate(
        "([s, n]) => getComputedStyle(document.querySelector(s)).getPropertyValue(n).trim()",
        [sel, name],
    )


def test_web_theme_tokens_fonts_and_default_logo(open_deck, rig):
    requests = []
    p = open_deck(
        DECK, theme=WEB, before=lambda pg: pg.on("request", lambda r: requests.append(r.url))
    )
    at(p, "1/1")
    assert (
        style(p, "--code-bg") == "#f4f1ea"
        and style(p, "--hl-keyword") == "#112233"
        and style(p, "--header-bg") == "#123456"
    )
    assert style(p, "--font-code").startswith('"Webmono"')
    assert (
        p.evaluate("getComputedStyle(document.querySelector('.cell')).backgroundColor")
        == "rgb(244, 241, 234)"
    )
    assert p.evaluate(
        "getComputedStyle(document.querySelector('.editor .cm-editor')).fontFamily"
    ).startswith("Webmono")
    css = p.evaluate("document.getElementById('theme-fonts').textContent")
    assert (
        'font-family: "Webmono"' in css
        and f"/plugins/slides/api/theme_asset/abc123/mono.woff2?token={rig.token}" in css
    )
    assert (
        p.get_attribute(".master img.logo, .m-logo img", "src")
        == f"/plugins/slides/api/theme_asset/abc123/logo.png?token={rig.token}"
    )
    assert p.evaluate("[...document.fonts].some((f) => f.family.includes('Webmono'))")


def test_deck_logo_wins_and_no_assets_means_no_fontface(open_deck, rig):
    p = open_deck(DECK.replace("template: docs", "template: docs\nlogo: mine.png"), theme=WEB)
    at(p, "1/1")
    assert (
        p.get_attribute(".m-logo img, .master img.logo", "src")
        == f"/files/mine.png?token={rig.token}"
    )
    q = open_deck(DECK, theme={**WEB, "assets": {}})
    at(q, "1/1")
    assert (
        q.evaluate("document.getElementById('theme-fonts').textContent") == ""
        and q.locator("img.logo").count() == 0
    )
