"""Slider, dropdown and toggle controls send typed values.

They take their initial value when the kernel is ready.
"""

from helpers import VIEW, connect, ops, until

CELL = "```{code-cell} python\n:id: c\n:x: 5\n:y: 40\n:w: 50\n:h: 40\n%s\n```\n"


CTL = "```{control}\n:var: n\n:kind: %s\n:x: 5\n:y: 10\n:w: 60\n:h: 10\n%s\n```\n"


def test_slider_sets_the_variable_once_when_dragged_and_runs_its_cells(open_deck, rig):
    p = open_deck(
        "# One\n"
        + CTL % ("slider", ":min: 0\n:max: 10\n:step: 1\n:value: 3\n:runs: c")
        + CELL % "print(n)",
        **VIEW,
    )
    connect(p)
    assert p.input_value(".control input") == "3" and p.inner_text(".control output") == "3"
    p.evaluate(
        """() => { const i = document.querySelector('.control input'); for (const v of ['5', '6',
              '7']) { i.value = v; i.dispatchEvent(new Event('input', { bubbles: true })); } }"""
    )
    until(lambda: len(ops(rig, "set_var")) == 2, timeout=4)
    assert ops(rig, "set_var") == [
        {"op": "set_var", "name": "n", "value": 3},
        {"op": "set_var", "name": "n", "value": 7},
    ]  # the initial value, then numbers once after the drag
    until(lambda: [o["cell"] for o in ops(rig, "execute")] == ["slides.c"], timeout=4)


def test_dropdown_and_toggle_send_typed_values_from_the_list(open_deck, rig):
    p = open_deck(
        "# One\n" + CTL % ("dropdown", ":options: fast|slow|a'b\n:value: slow") + CELL % "1", **VIEW
    )
    connect(p)
    assert p.input_value(".control select") == "slow" and p.locator(
        ".control option"
    ).all_inner_texts() == [
        "fast",
        "slow",
        "a'b",
    ]
    p.select_option(".control select", "a'b")
    until(lambda: len(ops(rig, "set_var")) == 2)
    assert ops(rig, "set_var")[-1] == {"op": "set_var", "name": "n", "value": "a'b"}


def test_toggle_sends_a_boolean(open_deck, rig):
    q = open_deck("# One\n" + CTL % ("toggle", ":value: true"), **VIEW)
    connect(q)
    assert q.is_checked(".control input")
    q.click(".control input")
    until(lambda: len(ops(rig, "set_var")) == 2)
    assert ops(rig, "set_var")[-1] == {"op": "set_var", "name": "n", "value": False}


def test_controls_set_their_initial_value_when_the_kernel_is_ready_and_after_a_restart(
    open_deck, rig
):
    ctl = (
        "```{control}\n:var: n\n:kind: slider\n:min: 0\n:max: 10\n:value: 4\n:runs: a\n:x: 5\n:y: "
        "5\n:w: 50\n:h: 8\n```\n```{control}\n:var: mode\n:kind: dropdown\n:options: fast|slow\n"
        ":value: slow\n:x: 5\n:y: 15\n:w: 50\n:h: 8\n```\n"
    )
    p = open_deck("# One\n" + ctl + "```{code-cell} python\n:id: a\nprint(n)\n```\n", **VIEW)

    def sv():
        return [(o["name"], o["value"]) for o in rig.ops if o["op"] == "set_var"]

    assert sv() == []
    connect(p)
    until(lambda: sv())
    assert sv() == [("n", 4), ("mode", "slow")] and not [
        o for o in rig.ops if o["op"] == "execute"
    ]  # values only: no cell ran
    rig.op(op="restart")  # the kernel goes down and comes back idle
    until(lambda: len(sv()) == 4)
    assert sv()[2:] == [("n", 4), ("mode", "slow")]
