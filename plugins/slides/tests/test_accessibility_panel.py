"""The accessibility panel lists findings and selects the item they name."""

from helpers import VIEW, ready, selected_blocks, tab

A11Y = """---
background: "#ffffff"
---
# T
::: block {#pic x=10 y=30 w=30 h=20}
![](chart.png)
:::
::: block {#pale x=10 y=60 w=40 h=10 color=#dddddd}
pale text
:::
"""


def test_accessibility_panel_lists_findings_and_selects_the_item(open_deck):
    p = ready(open_deck(A11Y, **VIEW))
    tab(p, "review").click("[data-command='slides.a11y']")
    p.wait_for_selector("#a11y", state="visible")
    ls = p.eval_on_selector_all("#a11y-list li", "l => l.map((x) => x.textContent)")
    assert any("without alt text (chart.png)" in x for x in ls) and any(
        "contrast" in x and "pale text" in x for x in ls
    )
    assert p.eval_on_selector_all("#a11y-order li", "l => l.map((x) => x.textContent)")[:2] == [
        "pic (block)",
        "pale (block)",
    ]
    p.locator("#a11y-list li", has_text="alt text").click()
    assert selected_blocks(p) == ["pic"]
    p.locator("#a11y-list li", has_text="pale text").click()
    assert selected_blocks(p) == ["pale"]
