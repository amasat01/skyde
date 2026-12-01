"""Tests of the share UI: pairing codes for the remote and the audience.

They also cover what the audience viewer shows and may do.
"""

import pytest
from helpers import PRES, at, op, settle, until, urls

DECK = """---
title: Talk
---
# One

visible text

<!-- speaker notes of one -->

---

# Two

```{code-cell} python
:id: a
stream
```

```{qr}
:for: remote
:x: 70
:y: 10
:w: 22
:h: 38
```

---

# Three
"""


def test_present_asks_before_the_show_esc_cancels_off_starts_nothing(open_deck):
    p = op(open_deck, DECK, viewport={"width": 1600, "height": 900})
    p.keyboard.press("F5")
    p.wait_for_selector("dialog.pshare[open]")
    assert p.eval_on_selector_all(
        ".pshare button[data-share]", "bs => bs.map(b => b.textContent)"
    ) == [
        "Off",
        "Phone remote",
        "Audience link",
        "Both",
    ]
    assert p.evaluate("document.activeElement.dataset.share") == "off" and not p.evaluate(PRES)
    p.keyboard.press("Escape")
    p.wait_for_selector(".pshare", state="detached")
    assert not p.evaluate(PRES)  # cancel: no show
    p.keyboard.press("F5")
    p.wait_for_selector(".pshare")
    p.keyboard.press("Enter")
    p.wait_for_function(PRES)  # Enter = the preselected Off
    assert (
        not p.query_selector(".pshare")
        and not p.requested("share_start")
        and not p.evaluate("document.querySelector('.deck-root').classList.contains('sharing')")
    )


def test_a_refused_share_start_is_shown_to_the_user(open_deck):
    p = op(open_deck, DECK, viewport={"width": 1600, "height": 900})
    p.route(
        "**/plugins/slides/api/share_start**",
        lambda route: route.fulfill(
            status=409, content_type="application/json", body='{"error": "no network to share on"}'
        ),
    )
    p.keyboard.press("F5")
    p.wait_for_selector(".pshare")
    p.click(".pshare button[data-share=remote]")
    p.wait_for_function(
        "document.querySelector('#toast')?.textContent.includes('no network to share on')"
    )
    assert not p.evaluate("document.querySelector('.deck-root').classList.contains('sharing')")


def test_deck_default_is_preselected_and_remember_writes_the_key(open_deck, rig):
    p = op(
        open_deck,
        DECK.replace("title: Talk", "title: Talk\nshare: audience"),
        viewport={"width": 1600, "height": 900},
    )
    p.keyboard.press("F5")
    p.wait_for_selector(".pshare")
    assert p.evaluate("document.activeElement.dataset.share") == "audience"
    p.check(".pshare input[type=checkbox]")
    p.click(".pshare button[data-share=off]")
    p.wait_for_function(PRES)
    p.keyboard.press("Escape")
    p.wait_for_function(f"!{PRES}")
    n = len(rig.saved)
    p.keyboard.press("ControlOrMeta+s")
    until(lambda: len(rig.saved) == n + 1)
    assert (
        "share: audience" not in rig.saved[-1]["text"] and "share:" not in rig.saved[-1]["text"]
    )  # Off removes the default key


def test_qr_item_placeholder_in_edit_hidden_when_off_live_when_on(start, open_deck):
    p = op(open_deck, DECK, viewport={"width": 1600, "height": 900})
    p.keyboard.press("ArrowRight")
    at(p, "2/3")
    settle(p)
    assert "QR code appears here while presenting" in p.inner_text(".slot[data-qr]")
    p.keyboard.press("F5")
    p.wait_for_selector(".pshare")
    p.click(".pshare button[data-share=off]")
    p.wait_for_function(PRES)
    assert (
        p.evaluate("getComputedStyle(document.querySelector('.slot[data-qr]')).visibility")
        == "hidden"
    )
    p.keyboard.press("Escape")
    p.wait_for_function(f"!{PRES}")
    p.keyboard.press("F5")
    p.wait_for_selector(".pshare")
    p.click(".pshare button[data-share=both]")
    p.wait_for_function(PRES)
    p.wait_for_selector(".slot[data-qr][data-live] svg")
    assert (
        p.evaluate("getComputedStyle(document.querySelector('.slot[data-qr]')).visibility")
        == "visible"
    )


def test_phone_remote_navigates_and_shows_notes_and_timer(start):
    p = start("remote")
    u = urls(p)
    assert set(u) == {"r"}
    assert len(p.inner_text(".pv-share .fp")) > 90 and "SHA-256" in p.inner_text(".pv-share .fp")
    ph = start.phone(u["r"], 390, 844)
    ph.wait_for_function("document.getElementById('pos')?.textContent.startsWith('1 / 3')")
    assert (
        ph.inner_text("#notes") == "speaker notes of one"
        and ph.is_visible("#next")
        and ph.is_visible("#prev")
    )
    assert (
        ph.evaluate("document.querySelector('#next').getBoundingClientRect().height") >= 60
        and ph.evaluate("document.documentElement.scrollWidth") <= 390
    )
    ph.tap("#next")
    at(p, "2/3")
    ph.wait_for_function("document.getElementById('pos')?.textContent.startsWith('2 / 3')")
    ph.tap("#prev")
    at(p, "1/3")
    # desktop WebKit has no Touch or TouchEvent constructor, so the event is a plain one carrying
    # the touch lists the page reads (clientX of the first touch)
    ph.evaluate("""() => { const t = (x) => ({ identifier: 1, clientX: x, clientY: 300 });
      const f = (type, x) => document.dispatchEvent(Object.assign(new Event(type,
        { bubbles: true }), { touches: type === 'touchend' ? [] : [t(x)],
        changedTouches: [t(x)] }));
      f('touchstart', 300); f('touchend', 100); }""")  # swipe left: next
    at(p, "2/3")
    ph.set_viewport_size({"width": 844, "height": 390})
    assert (
        ph.is_visible("#next") and ph.evaluate("document.documentElement.scrollHeight") <= 390
    )  # landscape
    assert not ph.errors and not p.sent("execute")


def test_audience_viewer_gets_slides_only_on_phone_and_tablet_and_cannot_navigate(start):
    p = start("both")
    u = urls(p)
    assert set(u) == {"r", "v"}
    tab = start.phone(u["v"], 820, 1180)
    tab.wait_for_selector("#stage .slide h1")
    assert (
        tab.inner_text("#stage h1") == "One"
        and "speaker notes" not in tab.content()
        and not tab.query_selector("#notes")
    )
    r = tab.evaluate(
        (
            "(() => { const s = document.getElementById('stage').getBoundingClientRect(); return "
            "[s.left, s.right, s.width]; })()"
        )
    )
    assert r[0] >= -1 and r[1] <= 821  # scaled to fit, portrait
    tab.set_viewport_size({"width": 1180, "height": 820})
    settle(tab)
    r = tab.evaluate(
        (
            "(() => { const s = document.getElementById('stage').getBoundingClientRect(); return "
            "[s.top, s.bottom]; })()"
        )
    )
    assert r[0] >= -1 and r[1] <= 821  # landscape
    p.keyboard.press("ArrowRight")
    at(p, "2/3")
    tab.wait_for_function("document.querySelector('#stage h1')?.textContent === 'Two'")
    assert "SECRET" not in tab.content() and not tab.query_selector(
        "#stage .cell, #stage .out, #stage textarea"
    )
    ph = start.phone(u["v"], 390, 844)
    ph.wait_for_selector("#stage .slide h1")  # a phone too
    refused = tab.evaluate(
        (
            "() => new Promise((ok) => { const w = new WebSocket('wss://' + location.host + "
            "'/ws'); w.onopen = () => { w.send(JSON.stringify({ token: location.hash.slice(1) })); "
            "w.send(JSON.stringify({ cmd: 'next' })); }; w.onmessage = (e) => { const m = "
            "JSON.parse(e.data); if (m.refused) ok(m.refused); }; })"
        )
    )
    assert (
        refused == "view-only"
    )  # the listener answered, so the command was handled and not passed on
    at(p, "2/3")  # an audience socket cannot move the show
    assert not tab.errors and not ph.errors


def test_remote_nav_goto_and_end_show_tears_sharing_down(start, browser):
    p = start("remote")
    u = urls(p)
    ph = start.phone(u["r"], 390, 844)
    ph.wait_for_function("document.getElementById('pos')?.textContent.startsWith('1 / 3')")
    ph.evaluate(
        (
            "() => { const w = new WebSocket('wss://' + location.host + '/ws'); w.onopen = () => { "
            "w.send(JSON.stringify({ token: location.hash.slice(1) })); w.send(JSON.stringify({ "
            "cmd: 'goto', n: 3 })); }; }"
        )
    )
    at(p, "3/3")
    p.keyboard.press("Escape")
    p.wait_for_function(f"!{PRES}")
    p.wait_for_function("!document.querySelector('.deck-root').classList.contains('sharing')")
    assert p.requested("share_stop")
    ctx = browser.new_context(ignore_https_errors=True)
    pg = ctx.new_page()
    with pytest.raises(Exception):
        until(lambda: pg.goto(u["r"]) and False, 3)  # the listener is gone
    ctx.close()


def test_pages_work_under_their_own_csp(start, browser):
    p = start("both")
    u = urls(p)
    bad = []
    for role, sel in (("r", "#pos"), ("v", "#stage h1")):
        ctx = browser.new_context(viewport={"width": 390, "height": 844}, ignore_https_errors=True)
        pg = ctx.new_page()
        pg.on(
            "console", lambda m: bad.append(m.text) if "Content Security Policy" in m.text else None
        )
        pg.goto(u[role])
        pg.wait_for_selector(sel + ":text-matches('One|1 / 3')")
        ctx.close()
    assert not bad, bad


def test_cockpit_shows_mode_stop_and_copy_and_remote_goto_field(start):
    p = start("remote")
    p.keyboard.press("v")
    p.wait_for_selector(".pv-share figure")
    assert p.inner_text(".pv-share .mode").startswith("Sharing: Phone remote") and p.is_visible(
        ".pv-share >> text=Copy link"
    )
    ph = start.phone(p.get_attribute(".pv-share figure", "data-url"), 390, 844)
    ph.wait_for_function("document.getElementById('pos')?.textContent.startsWith('1 / 3')")
    assert ph.get_attribute("#n", "inputmode") == "numeric"
    ph.fill("#n", "3")
    ph.tap("#go button")
    at(p, "3/3")
    p.click(".pv-share >> text=Stop sharing")
    p.wait_for_function("!document.querySelector('.deck-root').classList.contains('sharing')")
    assert p.requested("share_stop")


HIDDEN_CODE_DECK = """---
title: Talk
---
# One

```{code-cell} python
:id: v
:x: 5
:y: 30
:w: 80
:h: 20
print("on the projector")
```

```{code-cell} python
:id: h
:show: none
:x: 5
:y: 55
:w: 80
:h: 20
API_KEY = "hidden-cell-secret"
```

<!-- speaker notes SECRETNOTE -->
"""


def test_audience_gets_visible_code_but_not_hidden_cells_or_notes(start):
    p = start("both", HIDDEN_CODE_DECK)
    u = urls(p)
    tab = start.phone(u["v"], 820, 1180)
    tab.wait_for_selector("#stage .slide h1")
    tab.wait_for_function(
        "document.querySelector('#stage')?.textContent.includes('on the projector')"
    )
    html = tab.content()
    assert "hidden-cell-secret" not in html and "API_KEY" not in html and "SECRETNOTE" not in html
