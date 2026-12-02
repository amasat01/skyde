"""Shared helpers of the e2e tests (tests import from here, never from each other)."""

import json
import os
import pathlib
import re
import time

PNG = (
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z8DwHwAFAAH/q842iQAAAABJRU5ErkJggg"
    "=="
)
THEME = json.loads((pathlib.Path(__file__).parent / "theme_fixture.json").read_text())
WEB = json.loads((pathlib.Path(__file__).parent / "theme_web_fixture.json").read_text())
VIEW = {"viewport": {"width": 1600, "height": 900}}
B = ".slot[data-block=b]"  # block `b` of EDITOR_DECK
EDITOR_DECK = """# A
::: block {#b x=10 y=40 w=28 h=15}
text
:::
::: block {#free}
free text
:::
```{code-cell} python
:id: c
:x: 50
:y: 55
:w: 40
:h: 30
print(1)
```
```{gauges}
:x: 5
:y: 65
```

---

# B
::: block {#b x=60 y=60 w=20 h=20}
text
:::

---

# C
"""


def open_rig_page(page, rig, query=""):
    """Open the host's page through `rig` and wait until it can talk to the host.

    The deck is shown and the socket is open (`body[data-conn]`, set by the host's hello; Connect
    refuses while the socket is still opening).
    """
    page.goto(f"http://127.0.0.1:{rig.port}/?token={rig.token}{query}")
    page.wait_for_selector(".slide")
    page.wait_for_selector("body[data-conn]")


def at(p, want):
    """Wait until the position label reads `want` (e.g. "2/4")."""
    p.wait_for_function("w => document.querySelector('#pos')?.textContent === w", arg=want)
    return want


def settle(p):
    """Wait for the slide morph (a view transition) to finish.

    Infinite cell animations do not count.
    """
    p.evaluate("new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))")
    p.wait_for_function(
        (
            "!document.getAnimations().some((a) => "
            "String(a.effect?.pseudoElement).startsWith('::view-transition'))"
        )
    )


def sheet(pg):
    """Open the connection popover if it is closed."""
    if pg.is_hidden("#sheet"):
        pg.click("#pill")


def connect(p):
    """Connect through the popover and wait for an idle kernel."""
    sheet(p)
    p.click("#connect")
    p.wait_for_selector("#status:has-text('idle')")


def open_presenter(p):
    """Press `p` and return the presenter window once its preview is drawn.

    The bar can be used instead of the key while presenting.
    """
    with p.context.expect_page() as info:
        if p.evaluate("document.querySelector('.deck-root').classList.contains('presenting')"):
            p.evaluate(
                "document.querySelector('[data-act=presenter]').click()"
            )  # while presenting P is the pen
        else:
            p.keyboard.press("p")
    pp = info.value
    pp.errors = []
    pp.on("pageerror", lambda e: pp.errors.append(str(e)))
    pp.wait_for_selector("#pv-cur .slide")
    return pp


def rgb(c):
    """A CSS colour string as [r, g, b] on the 0-255 scale."""
    if c.startswith("color(srgb"):
        return [
            float(x) * 255
            for x in c[c.index("srgb") + 4 : c.index(")")].replace("/", " ").split()[:3]
        ]
    return c[c.index("(") + 1 : c.index(")")].replace("/", ",").split(",")[:3]


def lum(c):
    """The relative luminance of a CSS colour string."""

    def f(v):
        return v / 12.92 if v <= 0.03928 else ((v + 0.055) / 1.055) ** 2.4

    r, g, b = [f(float(x) / 255) for x in rgb(c)]
    return 0.2126 * r + 0.7152 * g + 0.0722 * b


def ratio(a, b):
    """WCAG contrast ratio of two CSS colour strings."""
    x, y = sorted([lum(a), lum(b)], reverse=True)
    return (x + 0.05) / (y + 0.05)


def until(fn, timeout=5.0):
    """Poll a server-side condition (the page cannot wait for it); returns its value."""
    end = time.monotonic() + timeout
    while not (v := fn()):
        assert time.monotonic() < end, "condition not met"
        time.sleep(0.02)
    return v


def css(p, sel, prop, pseudo=None):
    """Computed style `prop` of the first match of `sel` (of its `pseudo` element when given)."""
    return p.evaluate(
        "([s, q, ps]) => getComputedStyle(document.querySelector(s), ps)[q]", [sel, prop, pseudo]
    )


def roundtrip(p):
    """Wait until every op the page has sent so far has reached the host.

    The page's socket is ordered, so an op sent after them on that socket is recorded last. The
    ping is `bus_unsubscribe` of a topic nobody follows: the host answers nothing, so no event or
    toast follows it, and the page's own record of what it sent (`p.sent`) does not list it.
    Use it before asserting that something was NOT sent.
    """
    ping = json.dumps({"op": "bus_unsubscribe", "topic": "roundtrip-ping"})
    n = len([o for o in p.ops() if o["op"] == "bus_unsubscribe"])
    p.evaluate("(d) => window.__ping(d)", ping)
    until(lambda: len([o for o in p.ops() if o["op"] == "bus_unsubscribe"]) > n)


def frames(p):
    """Wait two animation frames.

    Whatever a handler started synchronously (an animation, a layer) exists by then.
    """
    p.evaluate("new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))")


# the deck is presenting (the state is on the deck's root)
PRES = "document.querySelector('.deck-root').classList.contains('presenting')"


def op(open_deck, text, **kw):
    """Open deck `text` with the share prompt reset."""
    p = open_deck(text, **kw)
    p.evaluate("localStorage.removeItem('skyde.plugin.slides.noshareask')")
    return p


def urls(p):
    """The share URLs shown in the presenter view, by role."""
    p.keyboard.press("v")
    p.wait_for_selector(".pv-share figure")
    return {
        f.get_attribute("data-url").split("/")[3][0]: f.get_attribute("data-url")
        for f in p.query_selector_all(".pv-share figure")
    }


def stage_box(p):
    """The stage's bounding box as [x, y, width, height]."""
    return p.evaluate(
        (
            "(() => { const r = document.querySelector('#stage').getBoundingClientRect(); return "
            "[r.x, r.y, r.width, r.height]; })()"
        )
    )


def centre(p, sel):
    """The centre of the element `sel` as [x, y]."""
    return p.evaluate(
        (
            "s => { const r = document.querySelector(s).getBoundingClientRect(); return [r.x + "
            "r.width / 2, r.y + r.height / 2]; }"
        ),
        sel,
    )


def style(p, sel, prop):
    """The inline style property `prop` of the element `sel`."""
    return p.evaluate("([s, q]) => document.querySelector(s).style[q]", [sel, prop])


def near(a, b):
    """True when percentage `a` (a string like "12.5%") is within 0.1 of `b`."""
    # 45.1 - 45 is 0.1000000000000014 in floats: a difference of exactly 0.1 must pass
    return abs(float(a.rstrip("%")) - b) <= 0.1 + 1e-9


def pointer_step(p):
    """The stage percentage one pointer step cannot resolve: 0 in Chrome, one pixel in WebKit.

    The percentage is that of the stage's shorter side, the larger share of a pixel.

    Playwright's WebKit input truncates mouse coordinates to whole pixels, so a drag meant to
    cover a fractional pixel distance lands up to one pixel off; Chrome delivers the fraction.
    """
    if os.environ.get("SKYDE_BROWSER", "chrome") != "webkit":
        return 0.0
    return 100 / min(stage_box(p)[2:])


def pos(p, sel=B):
    """The element's [left, top, width, height] style values as floats."""
    return [float(style(p, sel, k).rstrip("%")) for k in ("left", "top", "width", "height")]


def ready(p):
    """Wait until the thumbnails are drawn and return the page."""
    p.wait_for_selector("#thumbs .th")
    return p


def drag(p, sel, dx, dy, up=True):
    """Drag the element `sel` by (dx, dy) stage pixels, releasing the mouse when `up`."""
    x, y = centre(p, sel)
    sx, sy, sw, sh = stage_box(p)
    p.mouse.move(x, y)
    p.mouse.down()
    p.mouse.move(x + sw * dx / 100, y + sh * dy / 100, steps=6)
    if up:
        p.mouse.up()


def save(p, rig):
    """Press the save shortcut and wait until the host stored one more deck."""
    n = len(rig.saved)
    p.keyboard.press("ControlOrMeta+s")
    until(lambda: len(rig.saved) == n + 1)
    return rig.saved[-1]["text"]


def right_click(p, sel, pos=None):
    """Right-click `sel` (or the point `pos`) and wait for the context menu."""
    x, y = pos or centre(p, sel)
    p.mouse.click(x, y, button="right")
    p.wait_for_selector("#menu", state="visible")


def click_item(p, *path):
    """Click the context-menu entries named by `path`, one level after the other."""
    for label in path:
        p.locator("#menu button:visible").filter(
            has_text=re.compile(rf"^{re.escape(label)}")
        ).first.click()


def position(p):
    """The position label as shown ("2/4")."""
    return p.inner_text("#pos")


def go(p, key, want):
    """Press `key`, then wait until the position label reads `want`."""
    p.keyboard.press(key)
    return at(p, want)


def ops(rig, name):
    """The ops of kind `name` that the host has received so far."""
    return [o for o in rig.ops if o["op"] == name]


def click(p, sel, mod=None):
    """Click the centre of `sel`, holding the modifier key `mod` when given."""
    x, y = centre(p, sel)
    if mod:
        p.keyboard.down(mod)
    p.mouse.click(x, y)
    if mod:
        p.keyboard.up(mod)


def prefer(theme="device", mode="system"):
    """A `before` hook that stores the device's appearance choices ahead of the page's scripts."""
    return lambda pg: pg.add_init_script(
        f"try {{ localStorage.setItem('skyde.theme', '{theme}'); "
        f"localStorage.setItem('skyde.mode', '{mode}'); }} catch {{}}"
    )


# the deck's ribbon tabs are the slides plugin's: their names carry the plugin's id
DECK_TABS = {
    "home": "slides-home",
    "insert": "slides-insert",
    "design": "slides-design",
    "animations": "slides-animations",
    "slideshow": "slides-slide-show",
    "review": "slides-review",
}


def tab(p, name):
    """Open the ribbon tab `name` (home, insert, design, slideshow, code, view); return the page."""
    p.click(f"#tab-{DECK_TABS.get(name, name)}")
    return p


def export_row(p, key):
    """Open the File backstage's Export page and click the Export button of format `key`."""
    tab(p, "slideshow").click("[data-command='slides.export']")
    p.click(f"[data-export={key}]")


def selected_blocks(p):
    """Ids of the selected blocks."""
    return p.evaluate("[...document.querySelectorAll('.slot.sel')].map((s) => s.dataset.block)")


def open_edit(open_deck, text, **kw):
    """Open `text` in edit mode at the editor's final size.

    A resize after load re-fits the stage later.
    """
    return ready(open_deck(text, **VIEW, **kw))


def put(path, text):
    """Write `text` to the file `path`, replacing it."""
    with open(path, "w") as f:
        f.write(text)


def plant_listing(world):
    """Plant what the folder listing tests browse in the world's home: two folders, two files.

    The folder `proj` holds a helper.py too.

    Returns the home as the host reports it (symlinks resolved).
    """
    for rel in ("proj/helper.py", "helper.py"):
        world.plant(rel, "VALUE = 7\nprint(VALUE)\n")
    for rel in ("data/values.csv", "notes.txt"):
        world.plant(rel, "x")
    return str(world.home.resolve())


LOCAL = {"kind": "local", "host": "", "python": "python3", "session": "default"}  # a connect target


def at_home(rig):
    """The connect target whose working folder is the world's home (not the workspace)."""
    return {**LOCAL, "cwd": str(rig.world.home.resolve())}


def refuse_sockets_until(page):
    """Refuse the page's sockets until the returned function is called, then let them through.

    A refused socket is closed at once and the page reconnects with its backoff (frontend/net.js),
    so whatever the page sends meanwhile reaches no host.
    """
    open_now = []

    def socket(ws):
        if open_now:
            ws.connect_to_server()
        else:
            ws.close()

    page.route_web_socket("**/ws?*", socket)
    return lambda: open_now.append(True)


def record_asks(page):
    """Note the text of every question the page asks (its confirmation dialogs), from now on.

    Installed for the pages it loads next and for the one that is showing.
    """
    script = """
        (() => {
          window.__asked = [];
          const watch = () =>
            new MutationObserver((records) =>
              records.forEach((r) =>
                r.addedNodes.forEach((n) => {
                  if (n.matches?.('dialog.ptrust'))
                    window.__asked.push(n.querySelector('p').textContent);
                }),
              ),
            ).observe(document.documentElement, { childList: true, subtree: true });
          if (document.documentElement) watch();
          else document.addEventListener('DOMContentLoaded', watch);
        })();
        """
    page.add_init_script(script)
    page.evaluate(script)


def asks(page):
    """The questions noted since `record_asks`."""
    return page.evaluate("window.__asked")


def accept_asks(page):
    """Answer yes whenever the page asks a question (its confirmation dialog)."""
    page.add_init_script(
        """
        (() => {
          const yes = () => document.querySelector('dialog.ptrust [data-ask=yes]')?.click();
          const watch = () =>
            new MutationObserver(yes).observe(document.documentElement, {
              childList: true,
              subtree: true,
            });
          if (document.documentElement) watch();
          else document.addEventListener('DOMContentLoaded', watch);
        })();
        """
    )
