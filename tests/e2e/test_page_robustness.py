"""The page survives a failed load, odd fences and a runaway stream."""

import re

from helpers import connect, tab

DECK = "# One\n```{code-cell} python\n:id: a\nx = 1\n```\n"


TOAST = "document.querySelector('#toast').textContent"


def edit(p, code):
    p.click(".cell .cm-content")
    p.keyboard.press("ControlOrMeta+a")
    p.keyboard.type(code)


def test_failed_deck_load_is_read_only(open_deck, rig):
    p = open_deck(DECK, before=lambda pg: setattr(rig, "deck_fail", True))
    p.wait_for_function(f'{TOAST}.startsWith("Couldn\'t load the deck")')
    assert p.locator(".cell").count() == 0 and "Couldn't load the deck" in p.inner_text(".slide")
    p.keyboard.press("ControlOrMeta+s")
    p.wait_for_function(f"{TOAST}.startsWith('Read-only')")
    assert rig.saved == []


def test_cell_with_backticks_saved_with_longer_fences(open_deck, rig):
    p = open_deck(DECK)
    edit(p, "s = 1  # ```")
    p.keyboard.press("ControlOrMeta+s")
    p.wait_for_function(f"{TOAST} === 'Saved'")
    text = rig.saved[-1]["text"]
    assert text == "# One\n````{code-cell} python\n:id: a\ns = 1  # ```\n````\n"
    q = open_deck(text)
    assert "s = 1  # ```" in q.inner_text(".cell .cm-content")


def test_version_sent_and_conflict_toast(open_deck, rig):
    p = open_deck(DECK)
    edit(p, "y = 2")
    v0 = rig.version
    p.keyboard.press("ControlOrMeta+s")
    p.wait_for_function(f"{TOAST} === 'Saved'")
    assert rig.saved[-1]["version"] == v0
    v1 = rig.version
    p.evaluate("document.querySelector('#toast').textContent = ''")
    p.keyboard.press("ControlOrMeta+s")
    p.wait_for_function(f"{TOAST} === 'Saved'")
    assert rig.saved[-1]["version"] == v1  # the version from the save response is used next
    rig.touch()
    n = len(rig.saved)
    p.evaluate("document.querySelector('#toast').textContent = ''")
    p.keyboard.press("ControlOrMeta+s")
    p.wait_for_function(f"{TOAST}.startsWith('The deck changed on disk')")
    assert len(rig.saved) == n


def test_send_failure_toasts_and_cell_not_left_running(open_deck, rig):
    p = open_deck(DECK)
    connect(p)
    rig.drop()
    p.wait_for_selector("#banner:not([hidden])")
    p.click(".cell .run")
    p.wait_for_function(f'{TOAST}.startsWith("Can\'t run")')
    assert p.get_attribute(".cell", "data-status") == "idle"


def test_hello_pending_marks_unfinished_cells_lost(open_deck, rig):
    p = open_deck(DECK.replace("x = 1", "ticker"))
    connect(p)
    p.click(".cell .run")
    p.wait_for_selector(".cell[data-status=running]")
    rig.drop()
    p.wait_for_selector("#banner:not([hidden])")
    p.wait_for_selector("#banner", state="hidden", timeout=6000)
    assert (
        p.get_attribute(".cell", "data-status") == "running"
    )  # the host still runs it: hello.pending lists it
    rig.drop()
    p.wait_for_selector("#banner:not([hidden])")
    rig.op(op="interrupt")  # the cell ends while the page is away: the next hello omits it
    p.wait_for_selector(".cell[data-status=lost]", timeout=8000)
    tab(p, "code")
    p.click("#interrupt")


def test_dead_kernel_disables_run(open_deck, rig):
    p = open_deck(DECK)
    connect(p)
    p.host_event(
        {"ev": "state", "conn": "connected", "kernel": "dead", "target": None, "detail": ""}
    )
    p.wait_for_function("document.querySelector('.cell .run')?.disabled")
    assert (
        p.get_attribute(".cell .run", "title") == "Kernel stopped. Restart it from the status menu."
    )
    p.click(".cell .cm-content")
    p.keyboard.press("Control+Enter")
    assert not [o for o in p.ops() if o["op"] == "execute"]
    p.host_event(
        {"ev": "state", "conn": "connected", "kernel": "idle", "target": None, "detail": ""}
    )
    p.wait_for_function("!document.querySelector('.cell .run')?.disabled")


def test_carriage_return_overwrites_the_line(open_deck):
    p = open_deck(DECK.replace("x = 1", "progress"))
    connect(p)
    p.click(".cell .run")
    p.wait_for_selector(".cell[data-status=ok]")
    assert [ln.strip() for ln in p.inner_text(".out pre.stderr").splitlines() if ln.strip()] == [
        "100%|bar|",
        "100%|two|",
    ]


def test_stream_cap_and_responsive_on_100k_lines(open_deck, rig):
    p = open_deck(DECK.replace("x = 1", "flood"))
    connect(p)
    p.click(".cell .run")
    p.wait_for_selector(".cell[data-status=ok]", timeout=20000)
    assert p.locator(".out pre.stdout > span:not(.more)").count() <= 5000
    note = p.inner_text(".out pre.stdout .more")
    assert int(re.match(r"(\d+) earlier lines hidden", note).group(1)) >= 95000
    assert "line 99999" in p.inner_text(".out pre.stdout")
    assert (
        p.evaluate(
            (
                "new Promise((r) => { const t = performance.now(); requestAnimationFrame(() => "
                "r(performance.now() - t)); })"
            )
        )
        < 1000
    )
    p.keyboard.press("ControlOrMeta+s")
    p.wait_for_function(f"{TOAST} === 'Saved'")
    saved = rig.saved[-1]["outputs"]["a"]
    assert (
        sum(e["content"]["text"].count("\n") for e in saved if e["type"] == "stream") <= 6000
    )  # the log is capped too


def test_single_chunk_of_100k_lines_stays_cheap(open_deck):
    p = open_deck(DECK)
    big = "".join(f"l{i}\n" for i in range(100000))
    p.host_event(
        {
            "ev": "output",
            "cell": "slides.a",
            "type": "stream",
            "content": {"name": "stdout", "text": big},
        }
    )
    p.wait_for_selector(".out pre.stdout .more", timeout=10000)
    assert p.locator(".out pre.stdout > span:not(.more)").count() <= 5000
    assert (
        p.evaluate(
            (
                "new Promise((r) => { const t = performance.now(); requestAnimationFrame(() => "
                "r(performance.now() - t)); })"
            )
        )
        < 1000
    )
