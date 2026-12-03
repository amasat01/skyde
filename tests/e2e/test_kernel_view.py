"""The Kernel view: state and buttons, environment, live variables and the bus topics."""

import platform
import sys

from helpers import LOCAL, connect, open_edit, ops, put, refuse_sockets_until, until
from test_plugin_views import mcp

DECK = '# T\n```{code-cell} python\nprint("stream")\n```\n'
VIEW_ICON = "#ibar [data-view=kernel]"
PYTHON = platform.python_version()  # what the world's kernel runs: this interpreter


def field(key):
    """The selector of a value of the view, by its stable `data-field`."""
    return f"#kernel-view [data-field={key}]"


def rows(p, section):
    """The body rows of a section's table, as lists of cell texts."""
    return [
        r.split("\t")
        for r in p.locator(f"#kernel-view [data-section={section}] tbody tr").evaluate_all(
            "(trs) => trs.map((tr) => [...tr.children].map((c) => c.textContent).join('\\t'))"
        )
    ]


def asked(rig):
    """How many `kernel_inspect` ops the page has sent."""
    return sum(op["op"] == "kernel_inspect" for op in rig.ops)


def test_the_state_section_shows_the_kernel_and_its_buttons_act(workspace_page):
    page, folder, rig = workspace_page
    put(f"{folder}/helper.py", "a = 1\n")
    page.click(VIEW_ICON)
    assert page.is_visible("#kernel-view")
    assert page.inner_text(field("state")) == "disconnected"
    assert page.inner_text(field("language")) == "python"
    assert all(page.is_disabled(f"#kv-{b}") for b in ("interrupt", "run-all"))
    connect(page)
    until(lambda: page.inner_text(field("state")) == "idle")
    assert page.inner_text(field("connection")) == "connected"
    assert page.inner_text(field("host")) == "local"
    assert page.is_enabled("#kv-interrupt") and page.is_enabled("#kv-restart")
    page.wait_for_selector("#kv-run-all:enabled")  # the deck is in front
    page.click("#ibar [data-view=explorer]")
    page.click("#ftree .kids[data-root=workspace] .ff:text-is('helper.py')")
    page.click(VIEW_ICON)
    page.wait_for_selector("#kv-run-all:enabled")  # the deck is the one that was last in front
    page.click("#kv-interrupt")
    until(lambda: {"op": "interrupt"} in rig.ops)
    page.click("#kv-restart")
    page.click("dialog.ptrust [data-ask=yes]")  # Restart asks first
    until(lambda: {"op": "restart"} in rig.ops)


def test_restart_asks_in_the_page_where_the_webview_shows_no_browser_dialog(workspace_page):
    page, _folder, rig = workspace_page
    page.evaluate("window.confirm = () => false")  # the macOS app's webview answers no like this
    page.click(VIEW_ICON)
    connect(page)
    until(lambda: page.inner_text(field("state")) == "idle")
    page.click("#kv-restart")
    page.click("dialog.ptrust [data-ask=no]")
    assert {"op": "restart"} not in rig.ops
    page.click("#kv-restart")
    page.click("dialog.ptrust [data-ask=yes]")
    until(lambda: {"op": "restart"} in rig.ops)


def test_run_all_with_a_deck_open_is_the_decks_own_command(open_deck, rig):
    page = open_edit(open_deck, DECK)
    page.click(VIEW_ICON)
    assert page.is_disabled("#kv-run-all")  # not connected
    connect(page)
    page.wait_for_selector("#kv-run-all:enabled")
    page.click("#kv-run-all")
    until(lambda: any(op["op"] == "execute" for op in rig.ops))


def test_run_all_asks_first_only_in_a_deck_whose_run_all_key_says_confirm(open_deck, rig):
    page = open_edit(open_deck, "---\nrun_all: confirm\n---\n" + DECK)
    page.evaluate("window.__answerAsksMyself = true")  # the rig would answer yes itself
    page.click(VIEW_ICON)
    connect(page)
    page.wait_for_selector("#kv-run-all:enabled")
    page.click("#kv-run-all")
    page.click("dialog.ptrust [data-ask=no]")
    assert not any(op["op"] == "execute" for op in rig.ops)
    page.click("#kv-run-all")
    page.click("dialog.ptrust [data-ask=yes]")
    until(lambda: any(op["op"] == "execute" for op in rig.ops))


def test_run_all_runs_at_once_in_a_deck_without_the_run_all_key(open_deck, rig):
    page = open_edit(open_deck, DECK)
    page.evaluate("window.__answerAsksMyself = true")  # a question would stay unanswered
    page.click(VIEW_ICON)
    connect(page)
    page.wait_for_selector("#kv-run-all:enabled")
    page.click("#kv-run-all")
    until(lambda: any(op["op"] == "execute" for op in rig.ops))
    assert not page.query_selector("dialog.ptrust")


def test_restart_and_run_all_runs_the_deck_only_after_the_restarted_kernel_is_ready(open_deck, rig):
    page = open_edit(open_deck, DECK)
    connect(page)
    page.click(VIEW_ICON)
    page.wait_for_selector("#kv-restart-run-all:enabled")
    seen = len(rig.events)
    page.click("#kv-restart-run-all")
    until(lambda: len(ops(rig, "restart")) == 1)
    until(lambda: len(ops(rig, "execute")) == 1)
    states = [e["kernel"] for e in rig.events[seen:] if e["ev"] == "state"]
    assert "idle" in states[states.index("starting") :]  # the run came after the kernel came back


def test_restart_and_run_all_runs_nothing_when_the_restart_is_refused(open_deck, rig):
    page = open_edit(open_deck, DECK)
    page.evaluate("window.__answerAsksMyself = true")  # the page's default answer is yes
    connect(page)
    page.click(VIEW_ICON)
    page.wait_for_selector("#kv-restart-run-all:enabled")
    page.click("#kv-restart-run-all")
    page.click("dialog.ptrust [data-ask=no]")
    page.wait_for_selector("#kv-run-all:enabled")
    until(lambda: page.inner_text(field("state")) == "idle")
    page.click("#kv-run-all")  # the only run: the refused one left no wait behind
    until(lambda: len(ops(rig, "execute")) == 1)
    assert not ops(rig, "restart")


def test_clear_all_outputs_empties_every_cell_of_the_deck_and_keeps_its_code(open_deck, rig):
    page = open_edit(open_deck, DECK + DECK.split("\n", 1)[1].replace("stream", "other"))
    connect(page)
    page.click(VIEW_ICON)
    page.click("#kv-run-all")
    page.wait_for_function("document.querySelectorAll('.cell[data-status=ok]').length === 2")
    assert all(page.locator(".cell .out").all_inner_texts())  # both cells show an output
    page.click("#kv-clear-all")
    page.wait_for_function(
        "[...document.querySelectorAll('.cell .out')].every((o) => !o.textContent)"
    )
    assert 'print("other")' in page.inner_text(".cell >> nth=1")
    assert not ops(rig, "restart")


def test_the_environment_lists_the_kernel_and_the_folder_switch_changes_it(workspace_page):
    page, folder, rig = workspace_page
    home = str(rig.world.home.resolve())
    rig.connect({**LOCAL, "cwd": home})  # the target folder differs from the workspace
    page.click(VIEW_ICON)
    page.wait_for_selector(f"{field('python')}:text-is('{PYTHON}')")
    assert page.inner_text(field("executable")) == sys.executable
    assert page.inner_text(field("workspace")) == folder
    assert page.inner_text(field("target")) == home
    assert page.locator(f"{field('path')} li").all_inner_texts()[0] == folder  # workspace first
    assert page.input_value("#kv-cwd") == "target"
    assert page.inner_text("#kernel-view .kv-path") == home
    page.select_option("#kv-cwd", "workspace")
    until(lambda: {"op": "set_kernel_cwd", "cwd": "workspace"} in rig.ops)
    page.wait_for_selector(f"#kernel-view .kv-path:text-is('{folder}')")  # asked again
    assert page.input_value("#kcwd") == "workspace"  # the connection sheet's choice agrees


def test_the_working_folder_choice_is_absent_without_a_workspace(page):
    page.click(VIEW_ICON)
    connect(page)
    page.wait_for_selector(f"{field('python')}:text-is('{PYTHON}')")
    assert page.is_hidden("#kv-cwd")


def test_variables_are_listed_and_refreshed_after_each_run(open_deck, rig):
    page = open_edit(open_deck, DECK)
    page.click(VIEW_ICON)
    connect(page)
    rig.op(op="set_var", name="answer", value=42)
    rig.op(op="kernel_inspect")
    page.wait_for_selector("#kernel-view [data-section=variables] td:text-is('answer')")
    assert rows(page, "variables") == [["answer", "int", "42"]]
    rig.op(op="set_var", name="total", value=3.5)
    before = asked(rig)
    page.click("#kv-run-all")
    page.wait_for_selector("#kernel-view [data-section=variables] td:text-is('total')")
    assert rows(page, "variables") == [["answer", "int", "42"], ["total", "float", "3.5"]]
    assert asked(rig) > before


def test_a_long_listing_says_how_many_variables_it_leaves_out(workspace_page):
    page, _, rig = workspace_page
    page.click(VIEW_ICON)
    connect(page)
    rig.op(op="setup", code="for i in range(130): globals()[f'v{i}'] = i\ndel i")
    rig.op(op="kernel_inspect")
    page.wait_for_selector("#kernel-view [data-section=variables] .kv-note:has-text('more')")
    assert len(rows(page, "variables")) == 100
    assert page.inner_text("#kernel-view [data-section=variables] .kv-note") == "30 more not shown"


def test_the_view_asks_the_kernel_only_while_it_shows(page, rig):
    ended = {"ev": "done", "cell": "c", "status": "ok", "count": 1, "ms": 1}
    page.click("#ibar [data-view=explorer]")
    connect(page)
    page.host_event(ended)
    page.wait_for_selector("#status:has-text('idle')")
    assert asked(rig) == 0  # a hidden view costs the kernel nothing
    page.click(VIEW_ICON)
    until(lambda: asked(rig) == 1)
    page.host_event(ended)  # an execution ended while the view shows
    until(lambda: asked(rig) == 2)


def test_the_topics_follow_the_bus_live_with_writer_value_and_age(page, rig):
    page.click(VIEW_ICON)
    page.wait_for_selector("#kernel-view [data-section=topics] .kv-note:text-is('No topics yet.')")
    mcp(rig, "bus_write", {"topic": "agent/level", "type": "scalar", "value": 0.25})
    page.wait_for_selector("#kernel-view [data-section=topics] td:text-is('agent/level')")
    first = rows(page, "topics")[0]
    assert first[:3] == ["agent/level", "agent", "0.25"] and first[3].endswith(" s")
    page.wait_for_function(  # the age ticks on the page's own timer
        "(was) => document.querySelector('#kernel-view [data-section=topics] td:last-child')"
        ".textContent !== was",
        arg=first[3],
    )
    mcp(rig, "bus_write", {"topic": "agent/level", "type": "scalar", "value": 0.75})
    page.wait_for_selector("#kernel-view [data-section=topics] td:text-is('0.75')")
    mcp(
        rig,
        "bus_write",
        {"topic": "agent/grid", "type": "table", "value": {"columns": ["a"], "rows": [[1], [2]]}},
    )
    page.wait_for_selector("#kernel-view [data-section=topics] td:text-is('2 rows: a')")
    assert [r[0] for r in rows(page, "topics")] == ["agent/grid", "agent/level"]
    assert len(page.sent("bus_overview")) == 1  # the bus pushed the rest: no request repeated


def test_the_topics_stop_being_followed_when_another_view_opens(page):
    page.click(VIEW_ICON)
    until(lambda: page.sent("bus_overview"))
    assert page.sent("bus_overview")[-1]["follow"] is True
    page.click("#ibar [data-view=explorer]")
    until(lambda: page.sent("bus_overview")[-1]["follow"] is False)


def test_the_topics_are_followed_once_a_socket_opens_after_the_view(page, rig):
    page.click(VIEW_ICON)
    until(lambda: len(ops(rig, "bus_overview")) == 1)
    let_through = refuse_sockets_until(page)
    page.reload()  # the remembered view opens at once, before the page has a socket
    page.wait_for_selector("#kernel-view:visible")
    let_through()
    page.wait_for_selector("#banner", state="hidden")  # the page's backoff reaches 10 s
    until(lambda: len(ops(rig, "bus_overview")) == 2)
    assert ops(rig, "bus_overview")[-1]["follow"] is True
