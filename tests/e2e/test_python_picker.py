"""The Python picker lists interpreters and fills the path."""

from helpers import VIEW, until

DECK = """---
title: x
---
# One
```{terminal}
:x: 10
:y: 40
:w: 80
:h: 40
```

---

# Two
```{media} fig*.png
:x: 10
:y: 30
:w: 40
:h: 40
```
```{code-cell} python
:id: c
:timeout: 5
:x: 55
:y: 30
:w: 40
:h: 30
print(1)
```
"""


def open_page(open_deck, deck=DECK, **kw):
    p = open_deck(deck, **VIEW, **kw)
    p.wait_for_selector(".slide")
    return p


def test_python_picker_lists_pythons_and_fills_the_path(open_deck, rig):
    p = open_page(open_deck)
    p.click("#pill")
    until(lambda: p.sent("list_pythons"))
    assert p.sent("list_pythons")[-1]["target"] == {"kind": "local", "host": ""}
    p.select_option("#host", "alpha")
    until(lambda: len(p.sent("list_pythons")) == 2)
    assert p.sent("list_pythons")[-1]["target"] == {"kind": "ssh", "host": "alpha"}
    until(lambda: any(e["ev"] == "pythons" and e["host"] == "alpha" for e in rig.events))
    p.host_event(
        {
            "ev": "pythons",
            "host": "alpha",
            "items": [
                {
                    "path": "/usr/bin/python3",
                    "label": "system",
                    "version": "3.12.1",
                    "ipykernel": True,
                },
                {
                    "path": "/opt/py/bin/python",
                    "label": "bare",
                    "version": "3.9.2",
                    "ipykernel": False,
                },
            ],
        }
    )
    p.wait_for_selector("#pys .py")
    assert p.locator("#pys .py").count() == 2 and "✓" in p.inner_text("#pys .py:nth-child(1)")
    assert "no-ik" in p.get_attribute(
        "#pys .py:nth-child(2)", "class"
    ) and "pip install ipykernel" in p.inner_text("#pys .py:nth-child(2)")
    p.click("#pys .py:nth-child(1)")
    assert p.input_value("#python") == "/usr/bin/python3"
    p.host_event({"ev": "pythons", "host": "other", "items": []})
    assert p.locator("#pys .py").count() == 2  # another host's answer is ignored
