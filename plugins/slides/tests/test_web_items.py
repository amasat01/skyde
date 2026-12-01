"""Tests of {web} items inserted from the editor.

They are lazy and sandboxed, pointed at the proxy, opened only for a saved deck.
"""

import re

from helpers import VIEW, at, connect, ops, ready, save, tab, until


def test_insert_web_asks_for_a_port_or_address_and_selects_the_item(open_deck, rig):
    p = ready(open_deck("# W\n", **VIEW))
    tab(p, "insert").click("[data-command='slides.web']")
    p.wait_for_selector("#ask-in", state="visible")
    p.fill("#ask-in", "8050")
    p.keyboard.press("Enter")
    p.wait_for_selector(".slot[data-web].sel")
    p.wait_for_selector("#dirty", state="hidden")  # the item saves the deck itself before it opens
    t = save(p, rig)
    assert "```{web} /\n" in t and ":port: 8050" in t
    tab(p, "insert").click("[data-command='slides.web']")
    p.fill("#ask-in", "nonsense")
    p.keyboard.press("Enter")
    assert "http(s)" in p.inner_text("#toast") or p.locator(".slot[data-web]").count() == 1
    tab(p, "insert").click("[data-command='slides.web']")
    p.fill("#ask-in", "https://example.org/x")
    p.keyboard.press("Enter")
    p.wait_for_selector(".slot[data-web='https://example.org/x']")  # the item is on the slide
    p.wait_for_selector("#dirty", state="hidden")
    assert "```{web} https://example.org/x" in save(p, rig)


def test_a_new_web_item_is_opened_only_after_the_deck_was_saved(open_deck, rig):
    """The host opens only targets that are in the deck file on disk.

    The page therefore flushes its pending autosave first (before the 2 s timer).
    """
    p = ready(open_deck("# W\n", **VIEW))
    assert not rig.saved
    tab(p, "insert").click("[data-command='slides.web']")
    p.fill("#ask-in", "8050")
    p.keyboard.press("Enter")
    until(lambda: [o for o in p.ops() if o["op"] == "web_open"])
    assert rig.saved and ":port: 8050" in rig.saved[-1]["text"]  # on disk before the host was asked


DECK = """---
env_file: .env
---
# One
```{code-cell} python
:id: a
:x: 5
:y: 20
:w: 40
:h: 30
x = 1
```
```{code-cell} python
:id: b
:x: 50
:y: 20
:w: 40
:h: 30
y = 2
```

---

# Two
```{code-cell} python
:id: c
z = 3
```
"""


def test_web_item_is_lazy_sandboxed_and_pointed_at_the_proxy(open_deck, rig):
    deck = DECK.replace(
        "# Two", "# Two\n```{web} /dash\n:port: 8050\n:x: 10\n:y: 30\n:w: 80\n:h: 50\n```"
    )
    p = open_deck(deck, **VIEW)
    connect(p)
    assert not ops(rig, "web_open")  # slide 1: nothing opened
    p.keyboard.press("ArrowRight")
    at(p, "2/2")
    until(lambda: ops(rig, "web_open"))
    o = ops(rig, "web_open")[0]
    assert o["port"] == 8050 and o["id"].startswith("w")
    p.wait_for_function("document.querySelector('.slot[data-web] iframe')?.getAttribute('src')")
    src = p.get_attribute(".slot[data-web] iframe", "src")
    assert re.fullmatch(
        r"http://127\.0\.0\.1:\d+/web/[\w-]+/" + o["id"] + "/dash", src
    ) and "tok" not in src.split("/web/")[1].split(
        "/"
    )  # the web origin, the item's own token (never the page token "tok")
    sb = p.get_attribute(".slot[data-web] iframe", "sandbox")
    assert "allow-scripts" in sb and "allow-same-origin" not in sb


def test_full_url_web_item_loads_as_is(open_deck, rig):
    deck = DECK.replace(
        "# Two", "# Two\n```{web} https://example.org/board\n:x: 10\n:y: 30\n:w: 80\n:h: 50\n```"
    )
    p = open_deck(deck, **VIEW)
    p.keyboard.press("ArrowRight")
    at(p, "2/2")
    p.wait_for_function("document.querySelector('.slot[data-web] iframe')?.getAttribute('src')")
    assert p.get_attribute(
        ".slot[data-web] iframe", "src"
    ) == "https://example.org/board" and not ops(rig, "web_open")


def test_base_path_web_item_opens_with_its_id_and_the_token_once(open_deck, rig):
    deck = (
        "# One\n\n---\n\n# Two\n```{web} /\n:port: 6006\n:base: true\n:id: board\n:x: 10\n:y: 30\n"
        ":w: 80\n:h: 50\n```\n"
    )
    p = open_deck(deck, **VIEW)
    connect(p)
    p.keyboard.press("ArrowRight")
    at(p, "2/2")
    until(lambda: ops(rig, "web_open"))
    assert ops(rig, "web_open")[0] == {
        "op": "web_open",
        "id": "board",
        "port": 6006,
        "base": True,
    }
    p.wait_for_function("document.querySelector('.slot[data-web] iframe')?.getAttribute('src')")
    src = p.get_attribute(".slot[data-web] iframe", "src")
    assert re.fullmatch(
        r"http://127\.0\.0\.1:\d+/web/board/\?token=[\w-]+", src
    ) and not src.endswith("token=tok")


WEB_ITEM_DECK = (
    "# One\n\n---\n\n# Two\n```{web} /dash\n:port: 8050\n:x: 10\n:y: 30\n:w: 80\n:h: 50\n```\n"
)


def test_frame_is_on_the_web_origin_without_the_page_token(open_deck, rig):
    p = open_deck(WEB_ITEM_DECK, **VIEW)
    connect(p)
    p.keyboard.press("ArrowRight")
    at(p, "2/2")
    p.wait_for_function("document.querySelector('.slot[data-web] iframe')?.getAttribute('src')")
    src = p.get_attribute(".slot[data-web] iframe", "src")
    assert not src.startswith("/") and p.evaluate(
        "new URL(arguments[0], location).origin !== location.origin".replace(
            "arguments[0]", repr(src)
        )
    )
    assert "tok" not in src.replace("127.0.0.1", "").split("/") and "token=tok" not in src
    csp = p.evaluate(
        "fetch('/api/hosts?token=tok').then(r => r.headers.get('content-security-policy'))"
    )
    assert src.split("/web/")[0] in csp and "http://127.0.0.1:*" not in csp
