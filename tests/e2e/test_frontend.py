"""Tests of the page's basic flows.

They cover connect, authentication, running cells, the toolbar, gauges and error display.
"""

import re
import time
import urllib.error

import pytest
from helpers import connect, sheet, tab, until


def metrics_event(cpu):
    return {
        "ev": "metrics",
        "t": 0,
        "cpu": {"pct": cpu, "n": 8},
        "ram": {"used": 2 * 2**30, "total": 8 * 2**30},
        "gpus": [],
    }


def test_the_gauge_history_is_drawn_as_a_sparkline(page):
    page.keyboard.press("g")
    for n, v in enumerate((10, 50, 90), 1):
        page.host_event(metrics_event(v))
        page.wait_for_function(
            (
                "(document.querySelector('.gauge[data-key=cpu] .spark "
                "polyline')?.getAttribute('points') || '').split(' ').filter(Boolean).length === "
                f"{n}"
            )
        )
    page.wait_for_function(
        (
            "document.querySelector('.gauge[data-key=cpu] .spark "
            "polyline').getAttribute('points').split(' ').length === 3"
        )
    )
    ys = [
        float(pt.split(",")[1])
        for pt in page.get_attribute(".gauge[data-key=cpu] .spark polyline", "points").split(" ")
    ]
    assert ys[0] > ys[1] > ys[2]  # rising load -> y falls


def test_metrics_error_shows_na_with_the_reason_until_the_next_good_sample(page):
    page.keyboard.press("g")
    page.host_event(metrics_event(40))
    page.wait_for_function(
        "document.querySelector('.gauge[data-key=cpu] text')?.textContent === '40%'"
    )
    page.host_event({"ev": "metrics_error", "reason": "psutil failed: boom"})
    page.wait_for_function(
        "document.querySelector('.gauge[data-key=cpu] .sub')?.textContent === 'psutil failed: boom'"
    )
    assert page.get_attribute(".gauge[data-key=cpu]", "title") == "psutil failed: boom"
    assert (
        page.text_content(".gauge[data-key=cpu] text") == "n/a"
        and page.locator(".gauge.na").count() == 2
    )
    page.host_event(metrics_event(10))
    page.wait_for_function(
        "document.querySelector('.gauge[data-key=cpu] text')?.textContent === '10%'"
    )
    assert (
        not page.get_attribute(".gauge[data-key=cpu]", "title")
        and page.locator(".gauge.na").count() == 0
    )


def run(page, code, key="Control+Enter"):
    page.click(".cell .cm-content")
    page.keyboard.press("ControlOrMeta+a")
    page.keyboard.type(code)
    page.keyboard.press(key)


def test_connecting_goes_through_connecting_to_an_idle_kernel(page, rig):
    assert page.locator("#host option").all_text_contents() == ["local", "alpha", "authhost"]
    sheet(page)
    page.select_option("#host", "alpha")
    sheet(page)
    page.fill("#python", "python3")
    connect(page)
    op = [o for o in page.ops() if o["op"] == "connect"][0]
    assert op["target"] == {
        "kind": "ssh",
        "host": "alpha",
        "python": "python3",
        "session": "default",
    }
    assert page.get_attribute("#light", "data-s") == "idle"
    page.reload()
    page.wait_for_selector(".slide")
    sheet(page)
    assert page.input_value("#python") == "python3"


def test_the_page_refuses_to_connect_without_a_token(rig):
    port = rig.port
    with pytest.raises(urllib.error.HTTPError) as e:
        urllib.request.urlopen(f"http://127.0.0.1:{port}/api/hosts")
    assert e.value.code == 403
    e.value.close()


def auth_prompts(rig):
    """The password prompts the host has sent."""
    return [e for e in rig.events if e["ev"] == "auth_prompt"]


def answer(page, button="#auth-ok"):
    """Press `button` on the open prompt: #auth-ok with the password filled in, or #auth-cancel."""
    page.wait_for_selector("dialog[open]")
    if button == "#auth-ok":
        page.fill("#auth-fields input", "pw")
    page.click(button)


def listings_ended(rig, n):
    """Wait until `n` Python listings of the host have ended, answered or refused."""
    until(
        lambda: (
            sum(
                e["ev"] == "pythons" or (e["ev"] == "error" and e.get("op") == "list_pythons")
                for e in rig.events
            )
            >= n
        )
    )


def reach_connect(page, rig):
    """Choose the password host and get to a clickable Connect, answering its listing prompts.

    Choosing the host lists its Pythons, which logs in; so does opening the sheet again after the
    prompt hid it. Connect is clicked only when no such login is pending, so that the prompt the
    test answers next is Connect's own.
    """
    sheet(page)
    page.select_option("#host", "authhost")
    page.fill("#python", "python3")
    answer(page)
    listings_ended(rig, 1)


def submit_sheet(page):
    """Submit the connection sheet as Connect does.

    Answering a prompt is a click outside the sheet, which closes it; opening it again would list
    the host's Pythons again and log in again, so the form is submitted where it is.
    """
    page.evaluate("document.getElementById('sheet').requestSubmit()")


def prompt(ident, text):
    """An `auth_prompt` event asking one hidden answer to `text`."""
    return {
        "ev": "auth_prompt",
        "id": ident,
        "title": f"Login {ident}",
        "prompts": [{"text": text, "echo": False}],
    }


def replies(page):
    """The `auth_reply` ops the page sent, in order."""
    return [o for o in page.ops() if o["op"] == "auth_reply"]


def test_two_prompts_at_once_are_asked_in_turn_and_each_is_answered(page):
    page.host_event(prompt("p1", "Password:"))
    page.host_event(prompt("p2", "Code:"))
    page.wait_for_selector("#auth-title:text-is('Login p1')")
    page.fill("#auth-fields input", "first")
    page.click("#auth-ok")
    page.wait_for_selector("#auth-title:text-is('Login p2')")  # the second waited its turn
    page.fill("#auth-fields input", "second")
    page.click("#auth-ok")
    assert until(lambda: len(replies(page)) == 2)
    assert replies(page) == [
        {"op": "auth_reply", "id": "p1", "answers": ["first"]},
        {"op": "auth_reply", "id": "p2", "answers": ["second"]},
    ]
    page.wait_for_selector("#auth", state="hidden")
    assert page.errors == []


def test_a_prompt_the_host_withdraws_leaves_the_queue_unanswered(page):
    for ident in ("p1", "p2", "p3"):
        page.host_event(prompt(ident, "Password:"))
    page.wait_for_selector("#auth-title:text-is('Login p1')")
    page.host_event({"ev": "auth_cancel", "id": "p2"})  # a waiting one: p1 stays on screen
    page.host_event({"ev": "auth_cancel", "id": "p1"})  # the one on screen: p3 takes its place
    page.wait_for_selector("#auth-title:text-is('Login p3')")
    page.host_event({"ev": "auth_cancel", "id": "p3"})  # the last one: the modal closes
    page.wait_for_selector("#auth", state="hidden")
    assert replies(page) == []
    assert page.errors == []


def test_escape_on_a_prompt_answers_it_as_cancel_does(page):
    page.host_event(prompt("p1", "Password:"))
    page.wait_for_selector("dialog#auth[open]")
    page.keyboard.press("Escape")
    assert until(lambda: {"op": "auth_reply", "id": "p1", "answers": []} in page.ops())


def test_a_password_prompt_opens_a_modal_and_sends_the_answer(page, rig):
    sheet(page)
    page.select_option("#host", "authhost")
    page.fill("#python", "python3")
    page.wait_for_selector("dialog[open]")
    assert (
        page.input_value("#auth-fields input") == ""
        and page.get_attribute("#auth-fields input", "type") == "password"
    )
    page.fill("#auth-fields input", "pw")
    page.click("#auth-ok")
    prompt = auth_prompts(rig)[0]
    until(lambda: {"op": "auth_reply", "id": prompt["id"], "answers": ["pw"]} in page.ops())
    listings_ended(rig, 1)
    submit_sheet(page)
    answer(page)
    page.wait_for_selector("#status:has-text('idle')")


def test_cancelling_a_password_prompt_sends_no_answer(page, rig):
    reach_connect(page, rig)  # the Python listing is answered; the connection's prompt is not
    submit_sheet(page)
    answer(page, "#auth-cancel")
    page.wait_for_selector("#status:has-text('disconnected')")
    last = auth_prompts(rig)[-1]
    until(lambda: {"op": "auth_reply", "id": last["id"], "answers": []} in page.ops())
    assert [o["answers"] for o in page.ops() if o["op"] == "auth_reply"].count([]) == 1


def test_a_running_cell_streams_its_text_output(page):
    connect(page)
    run(page, "stream")
    page.wait_for_selector(".out pre.stdout")
    assert page.inner_text(".out pre.stdout").strip() == "hello red"
    assert page.locator(".out pre.stdout span span").count() == 1  # ansi colour span
    page.wait_for_selector(".cell[data-status=ok]")
    assert page.text_content(".count") == "[1]"
    assert re.fullmatch(r"\d+ ms", page.text_content(".ms").strip())  # the kernel's own timing
    ex = [o for o in page.ops() if o["op"] == "execute"][0]
    assert ex["code"] == "stream" and ex["cell"] == "slides.c1"


def test_a_cell_that_plots_shows_its_picture(page):
    connect(page)
    run(page, "png")
    page.wait_for_selector(".out img")
    assert page.get_attribute(".out img", "src").startswith("data:image/png;base64,")
    assert page.eval_on_selector(".out img", "i => i.naturalWidth") == 1
    assert "42" in page.inner_text(".out")


def test_run_cell_html_sanitized(page):
    connect(page)
    run(page, "html")
    page.wait_for_selector(".out b#x")
    assert page.evaluate("window.__pwn") is None and page.locator(".out script").count() == 0


def test_a_failing_cell_shows_its_error(page):
    connect(page)
    run(page, "error")
    page.wait_for_selector(".out pre.error")
    assert "ValueError" in page.inner_text(".out pre.error")
    page.wait_for_selector(".cell[data-status=error]")


def test_run_cell_clear_and_update(page):
    connect(page)
    run(page, "clear")
    page.wait_for_selector(".cell[data-status=ok]")
    assert page.inner_text(".out").strip() == "second"
    run(page, "update")
    page.wait_for_function("document.querySelector('.out')?.innerText.trim() == 'two'")


def test_run_cell_shift_enter_moves_on(page):
    connect(page)
    run(page, "stream", "Shift+Enter")
    page.wait_for_selector(".cell[data-status=ok]")
    assert page.locator(".cell").count() == 1 and [o["op"] for o in page.ops()][-1] == "execute"
    assert (
        page.evaluate("document.activeElement.closest('.cm-editor')") is None
    )  # last cell: focus leaves the editor


def test_the_interrupt_button_stops_the_running_cell(page):
    # USER 2026-11-24: all findings fixed. The host's silent setup is queued ahead of the first
    # cell; an interrupt right after Run must still reach the cell, not the setup.
    connect(page)
    run(page, "sleep")
    page.wait_for_selector(".cell[data-status=running]")
    tab(page, "code")
    page.click("#interrupt")
    page.wait_for_selector(".cell[data-status=error]")
    assert until(
        lambda: {"op": "interrupt"} in page.ops()
    ) and "KeyboardInterrupt" in page.inner_text(".out")


def test_connect_hint_for_empty_python_on_ssh_host(page):
    sheet(page)
    page.select_option("#host", "alpha")
    page.click("#connect")
    assert page.is_visible("#hint") and not [o for o in page.ops() if o["op"] == "connect"]


def test_the_toolbar_buttons_send_restart_and_shutdown(page):
    connect(page)
    tab(page, "code")
    page.click("#restart")
    page.wait_for_selector("dialog.ptrust", state="detached")  # the question is answered
    sheet(page)
    page.click("#shutdown")
    page.wait_for_selector("dialog.ptrust", state="detached")
    sheet(page)
    page.click("#disconnect")
    until(
        lambda: (
            [o["op"] for o in page.ops() if o["op"] != "list_pythons"][-3:]
            == ["restart", "shutdown", "disconnect"]
        )
    )


def test_metrics_events_fill_the_cpu_ram_and_gpu_gauges(page):
    m = {
        "ev": "metrics",
        "t": 0,
        "cpu": {"pct": 42.4, "n": 8},
        "ram": {"used": 2 * 2**30, "total": 8 * 2**30},
        "gpus": [
            {"i": 0, "name": "P2000", "util": 10, "vram_used": 2**30, "vram_total": 5 * 2**30}
        ],
    }
    page.keyboard.press("g")  # gauges live in the overlay, off by default
    assert page.inner_text(".gauges .gauge[data-key=cpu]").count("n/a") == 1
    page.host_event(m)
    page.wait_for_selector(".gauge[data-key=cpu]:not(.na)")
    assert "42%" in page.inner_text(".gauge[data-key=cpu]") and "8 cores" in page.inner_text(
        ".gauge[data-key=cpu]"
    )
    assert "2.0 of 8 GB" in page.inner_text(".gauge[data-key=ram]")
    assert "1.0 of 5 GB" in page.inner_text(".gauge[data-key=vram0]") and "10%" in page.inner_text(
        ".gauge[data-key=gpu0]"
    )
    page.wait_for_selector(".gauge[data-key=cpu].na", timeout=8000)  # no data for 5 s -> n/a


def test_a_lost_connection_shows_a_reconnecting_banner(page, rig):
    connect(page)
    page.host_event(
        {
            "ev": "state",
            "conn": "reconnecting",
            "kernel": "busy",
            "target": None,
            "detail": "ssh lost",
        }
    )
    page.wait_for_selector("#banner:not([hidden])")
    page.host_event(
        {"ev": "state", "conn": "connected", "kernel": "idle", "target": None, "detail": ""}
    )
    page.wait_for_selector("#banner", state="hidden")
    # socket drop: banner appears, then the page re-opens the socket and the banner clears
    rig.drop()
    page.wait_for_selector("#banner:not([hidden])")
    page.wait_for_selector("#banner", state="hidden", timeout=6000)


def test_connect_before_the_socket_is_open_says_so_and_sends_nothing(page, rig):
    page.context.set_offline(True)  # the page cannot reopen its socket until we go back online
    rig.drop()
    page.wait_for_selector("body[data-conn=reconnecting]")
    sheet(page)
    page.click("#connect")
    assert page.is_visible("#sheet") and "not connected to the host" in page.inner_text("#hint")
    assert not page.sent("connect")
    page.context.set_offline(False)
    page.wait_for_selector(
        "body[data-conn=disconnected]"
    )  # the socket reopened and the host said hello
    connect(page)


def test_a_full_session_raises_no_page_errors(page):
    connect(page)
    run(page, "png")
    page.wait_for_selector(".out img")
    assert page.errors == []


def test_cmd_enter_runs_and_clear_button(page):
    connect(page)
    run(page, "stream", key="Meta+Enter")  # Cmd+Enter on macOS (Mod-Enter)
    page.wait_for_selector(".cell[data-status=ok] .out pre.stdout")
    assert [o for o in page.ops() if o["op"] == "execute"][0]["code"] == "stream"
    assert page.is_disabled(".cell .stop") and page.is_enabled(".cell .clear")
    page.click(".cell .clear")
    assert page.locator(".cell .out > *").count() == 0 and page.is_disabled(".cell .clear")


def test_escape_leaves_the_editor_for_command_mode_keys(page):
    connect(page)
    page.click(".cell .cm-content")
    page.keyboard.press("Escape")
    assert page.evaluate("!document.activeElement.closest('.cm-editor')") and page.is_visible(
        ".cell.selected"
    )
    page.keyboard.press("i")
    page.keyboard.press("i")
    until(lambda: {"op": "interrupt"} in page.ops())
    page.keyboard.press("0")
    page.keyboard.press("0")
    until(lambda: {"op": "restart"} in page.ops())
    page.keyboard.press("Enter")
    assert page.evaluate("!!document.activeElement.closest('.cm-editor')")


def test_run_without_kernel_asks_to_connect(page):
    page.click(".cell .cm-content")
    page.keyboard.type("1+1")
    page.keyboard.press("Control+Enter")
    page.wait_for_selector("#toast:has-text('Connect to a Python kernel first')")
    assert not [o for o in page.ops() if o["op"] == "execute"]
    assert page.get_attribute(".cell", "data-status") != "running" and page.is_visible("#connect")


def test_the_first_view_is_chosen_once_the_plugins_added_their_panels(open_deck):
    """A plugin that claims the default view is still loading: nothing shows or lists meanwhile.

    The Explorer, the markup's default, must not open (and ask for its folder) before it.
    """

    def slow_plugin_list(pg):
        def hold(route):
            time.sleep(2)  # the socket opens and its first state arrives meanwhile
            route.continue_()

        pg.route("**/api/plugins", hold)

    p = open_deck("# One\n", before=slow_plugin_list)
    p.wait_for_selector("#ibar [aria-selected=true]")
    assert p.get_attribute("#ibar [aria-selected=true]", "data-view") != "explorer"
    assert p.is_hidden("#files")
    assert not [o for o in p.ops() if o["op"] == "list_dir"]
