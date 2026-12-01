"""Edits made outside the page show up in the open page.

That covers the deck file and the theme; the page keeps its state.
"""

from helpers import THEME, WEB, at, until

THEME_DECK = "---\ntemplate: a\n---\n# One\n\n---\n\n# Two\n"


def token(p, name):
    return p.evaluate(
        "n => getComputedStyle(document.querySelector('#stage')).getPropertyValue(n).trim()", name
    )


def test_external_template_switch_rethemes_and_same_keys_do_not(open_deck, rig):
    rig.themes = {"a": THEME, "b": WEB}
    reqs = []
    p = open_deck(
        THEME_DECK,
        theme=THEME,
        before=lambda pg: pg.on(
            "request",
            lambda r: (
                reqs.append(r.post_data)
                if r.url.split("?")[0].endswith("/plugins/slides/api/theme")
                else None
            ),
        ),
    )
    p.keyboard.press("ArrowRight")
    at(p, "2/2")
    assert token(p, "--header-bg") != "#123456"
    rig.set_deck(THEME_DECK.replace("template: a", "template: b"))
    p.wait_for_function(
        (
            "getComputedStyle(document.querySelector('#stage')).getPropertyValue('--header-bg').tri"
            "m() === '#123456'"
        )
    )
    # the load asked for "a" itself; the switch is the second request
    assert len(reqs) == 2 and '"template":"b"' in reqs[1] and p.inner_text("#pos").startswith("2/2")
    rig.set_deck(
        THEME_DECK.replace("template: a", "template: b").replace("# Two", "# Two again")
    )  # same keys: no theme request
    p.wait_for_function("document.querySelector('#stage')?.textContent.includes('Two again')")
    # a later request than any re-theme request the change could have made; the wait is armed
    # before the fetch, which can finish before a wait started after it
    page_url = p.url.split("?")[0]
    with p.expect_event("requestfinished", lambda r: r.url.split("?")[0] == page_url):
        p.evaluate("fetch(location.href)")
    assert len(reqs) == 2
    p.keyboard.press(
        "ControlOrMeta+z"
    )  # undo across the reload brings back the text of "b"; undo once more goes to "a"
    p.wait_for_function("!document.querySelector('#stage')?.textContent.includes('Two again')")
    p.keyboard.press("ControlOrMeta+z")
    p.wait_for_function(
        (
            "getComputedStyle(document.querySelector('#stage')).getPropertyValue('--header-bg').tri"
            "m() !== '#123456'"
        )
    )
    assert len(reqs) == 3 and '"template":"a"' in reqs[2] and p.errors == []


WATCHED_DECK = """# One

---

# Two
```{code-cell} python
:id: a
x = 1
```

---

# Three
"""


THEIRS = WATCHED_DECK.replace("# Two", "# Two by script").replace("x = 1", "x = 99")


def disk(rig):
    return rig.deck["text"]


def test_external_write_reloads_in_place_and_one_undo_restores(open_deck, rig):
    p = open_deck(WATCHED_DECK)
    p.keyboard.press("ArrowRight")
    at(p, "2/3")
    rig.set_deck(THEIRS)
    p.wait_for_function("document.querySelector('#stage')?.textContent.includes('Two by script')")
    assert p.inner_text("#pos").startswith("2/3") and p.is_hidden("#chg") and p.is_hidden("#dirty")
    assert "x = 99" in p.inner_text(".cell .cm-content")
    p.keyboard.press("ControlOrMeta+z")
    p.wait_for_function("!document.querySelector('#stage')?.textContent.includes('by script')")
    assert "x = 1" in p.inner_text(".cell .cm-content") and p.errors == []


def test_changed_on_disk_with_unsaved_edits_offers_both_choices(open_deck, rig):
    p = open_deck(WATCHED_DECK)
    p.keyboard.press("ArrowRight")
    at(p, "2/3")
    p.click("#autosave")  # autosave off: this test is about the bar
    p.click(".cell .cm-content")
    p.keyboard.press("ControlOrMeta+End")
    p.keyboard.type("\ny = 2")
    p.wait_for_selector("#dirty:not([hidden])")
    rig.set_deck(THEIRS)
    p.wait_for_selector("#chg:not([hidden])")
    assert "changed on disk" in p.inner_text("#chg")
    p.click("#chg-keep")
    assert p.is_hidden("#chg")
    p.evaluate("document.activeElement.blur()")
    p.keyboard.press("ControlOrMeta+s")
    until(lambda: "y = 2" in disk(rig))
    assert "by script" not in disk(rig)  # Keep mine: the save overwrote theirs, no 409
    p.click(".cell .cm-content")
    p.keyboard.press("ControlOrMeta+End")
    p.keyboard.type("\nz = 3")
    p.wait_for_selector("#dirty:not([hidden])")
    rig.set_deck(THEIRS.replace("Three", "Three by script"))
    p.wait_for_selector("#chg:not([hidden])")
    p.click("#chg-take")
    p.wait_for_function("document.querySelector('#stage')?.textContent.includes('Two by script')")
    assert p.is_hidden("#chg") and "z = 3" not in p.inner_text("#stage")
    p.evaluate("document.activeElement.blur()")
    p.keyboard.press("ControlOrMeta+z")
    p.wait_for_function(
        "document.querySelector('.cell .cm-content')?.textContent.includes('z = 3')"
    )
    assert p.errors == []


def test_autosave_after_idle_and_the_toggle_stops_it(open_deck, rig):
    p = open_deck(WATCHED_DECK)
    p.keyboard.press("ArrowRight")
    at(p, "2/3")
    assert p.get_attribute("#autosave", "aria-pressed") == "true"
    p.click(".cell .cm-content")
    p.keyboard.press("ControlOrMeta+End")
    p.keyboard.type("\ny = 2")
    assert "y = 2" not in disk(rig)  # not at once
    until(lambda: "y = 2" in disk(rig), timeout=8)  # idle >= 2 s, even with the editor focused
    p.click("#autosave")
    assert p.get_attribute("#autosave", "aria-pressed") == "false"
    p.clock.install()  # timers set from here on run on a clock the test drives, not on wall time
    p.click(".cell .cm-content")
    p.keyboard.press("ControlOrMeta+End")
    p.keyboard.type("\nz = 3")
    p.evaluate("document.activeElement.blur()")
    p.clock.run_for(
        10_000
    )  # far past the 2 s autosave delay: a scheduled autosave would have fired
    assert "z = 3" not in disk(rig) and not p.is_hidden("#dirty")
    p.keyboard.press("ControlOrMeta+s")
    until(lambda: "z = 3" in disk(rig))  # Cmd+S still saves at once
    p.reload()
    p.wait_for_selector(".slide")
    assert p.get_attribute("#autosave", "aria-pressed") == "false"  # the toggle is remembered


def test_a_disk_change_while_the_page_is_still_loading_reaches_the_page(browser, rig):
    # The page opens its socket while its deck request is still out; the file watcher's file_changed
    # can therefore arrive before there is a deck. Hold the deck request, answer it with the text
    # from BEFORE the change, and let the change arrive in between: the page must end up showing the
    # new text, without a page error.
    rig.set_deck(WATCHED_DECK)
    pg = browser.new_page()
    errors, held, sockets = [], [], []
    pg.on("pageerror", lambda e: errors.append(str(e)))
    pg.on("websocket", lambda ws: sockets.append(ws))
    pg.route(
        "**/plugins/slides/api/deck*",
        lambda r: held.append(r) if not held else r.continue_(),
    )
    try:
        # the deck request goes out once the Deck view is mounted, after the plugin list
        with pg.expect_request("**/plugins/slides/api/deck*"):
            pg.goto(f"http://127.0.0.1:{rig.port}/?token={rig.token}")
        pg.wait_for_selector("body[data-conn]")
        before = held[0].fetch()
        with sockets[0].expect_event("framereceived", lambda f: '"file_changed"' in f):
            rig.set_deck(WATCHED_DECK.replace("# One", "# One by script"))
        held[0].fulfill(response=before)
        pg.wait_for_function(
            "document.querySelector('#stage')?.textContent.includes('One by script')"
        )
        assert errors == []
    finally:
        pg.close()
