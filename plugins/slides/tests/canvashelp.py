"""The deck and the steps that the canvas tests and the pane and zoom tests share."""

from helpers import click, stage_box

DECK = """---
cells: editor
---
# One

::: block {#a x=10 y=30 w=10 h=10}
A
:::
::: block {#b x=40 y=30 w=10 h=10}
B
:::
::: block {#c x=70 y=60 w=10 h=10}
C
:::
::: block {#d x=10 y=70 w=10 h=10}
D
:::

---

# Two

::: block {#e x=25 y=50 w=10 h=10}
E
:::
"""

B = ".slot[data-block=b]"
FIELD = "#fmt-pos-{}"


def view_tab(p):
    """Open the View ribbon tab."""
    p.click("#tab-view")


def toggle(p, name):
    """Flip the View tab's switch `name` (rulers, rays, grid, snap)."""
    view_tab(p)
    p.click(f"[data-command='slides.{name}']")


def zero_at_the_centre(p):
    """True when both rulers have their 0 tick on the stage's centre (after the refit)."""
    x, y, w, h = stage_box(p)
    return p.evaluate(
        "([cx, cy]) => ['top', 'left'].every((side) => {"
        " const r = document.querySelector('#ruler-' + side);"
        " const t = r.querySelector('.tick[data-pt=\"0\"]');"
        " if (!t) return false;"
        " const at = t.getBoundingClientRect();"
        " return Math.abs(side === 'top' ? at.left - cx : at.top - cy) < 1.5;})",
        [x + w / 2, y + h / 2],
    )


def select(p, sel):
    """Click the item `sel` and wait until it shows as selected."""
    click(p, sel)
    p.wait_for_selector(f"{sel}.sel")
