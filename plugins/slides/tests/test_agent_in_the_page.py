"""An MCP client edits the open deck through the page and asks for a slide picture."""

import base64
import json
import pathlib
import struct
import subprocess
import threading
import urllib.request

from helpers import VIEW, at, open_rig_page, until

ROOT = pathlib.Path(__file__).resolve().parents[3]
DECK = "# One\ntext\n\n---\n\n# Two\ntext\n"


def mcp(host, method, params):
    """One authenticated JSON-RPC call to the host's MCP endpoint; the decoded reply."""
    body = json.dumps({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}).encode()
    request = urllib.request.Request(
        f"http://127.0.0.1:{host.port}/mcp",
        data=body,
        headers={"Authorization": f"Bearer {host.token}", "Content-Type": "application/json"},
    )
    with urllib.request.urlopen(request, timeout=30) as reply:
        return json.load(reply)


def tool(host, name, arguments):
    """The JSON a deck tool answers as text."""
    reply = mcp(host, "tools/call", {"name": name, "arguments": arguments})
    return json.loads(reply["result"]["content"][0]["text"])


def open_page(browser, rig, deck):
    """(page, host) of a page opened on the deck path `deck`; the host is started on it."""
    rig.start(str(deck))
    return browser.new_page(**VIEW), rig.host


def test_an_edit_the_page_refuses_is_a_tool_failure_with_the_pages_reason(browser, rig):
    missing = rig.world.path("missing.md")  # no file: a read-only page
    page, host = open_page(browser, rig, missing)
    open_rig_page(page, rig)
    reply = mcp(host, "tools/call", {"name": "slides_edit", "arguments": {"fn": "addSlide"}})
    assert reply["result"]["isError"]
    assert "Read-only" in reply["result"]["content"][0]["text"]
    page.close()


def test_slides_check_reports_what_the_deck_tool_check_reports(browser, rig):
    deck = pathlib.Path(rig.path)
    rig.set_deck(
        "---\nbogus: 1\n---\n# One\n::: block {#a x=10 y=10 w=50 h=20 wobble=3 anim=spin}\n"
        "text\n:::\n\n---\n\n# Two\n::: block {#a x=0 y=0 w=120 h=10 step=3}\ntext\n:::\n"
    )
    page, host = open_page(browser, rig, deck)
    open_rig_page(page, rig)
    found = tool(host, "slides_check", {"order": True})
    cli = subprocess.run(
        ["node", "tools/deck.mjs", "check", str(deck), "--order"],
        cwd=ROOT,
        capture_output=True,
        text=True,
    )
    assert len([f for f in found if "warning" in f]) >= 4  # the deck has several warnings
    assert found == json.loads(cli.stdout)
    page.close()


def test_one_slide_index_addresses_the_same_slide_in_every_tool(browser, rig):
    deck = pathlib.Path(rig.path)
    rig.set_deck(DECK)
    page, host = open_page(browser, rig, deck)
    open_rig_page(page, rig)
    index = next(s["index"] for s in tool(host, "slides_list", {}) if s["title"] == "Two")
    assert "# Two" in tool(host, "slides_read", {"index": index})["markdown"]
    tool(host, "slides_edit", {"fn": "setNotes", "args": [index, "for two"]})
    assert "for two" in tool(host, "slides_read", {"index": index})["markdown"]
    assert "for two" not in tool(host, "slides_read", {"index": 0})["markdown"]
    reply = mcp(host, "tools/call", {"name": "slides_render", "arguments": {"index": index}})
    assert reply["result"]["content"][0]["mimeType"] == "image/png"
    assert "for two" in until(lambda: deck.read_text() if "for two" in deck.read_text() else "")
    page.close()


def test_an_agent_edit_is_live_one_undo_step_and_saved_and_a_slide_renders(browser, rig):
    deck = pathlib.Path(rig.path)
    rig.set_deck(DECK)
    page, host = open_page(browser, rig, deck)
    page.errors = []
    page.on("pageerror", lambda e: page.errors.append(str(e)))
    open_rig_page(page, rig)
    at(page, "1/2")
    reply = mcp(
        host,
        "tools/call",
        {"name": "slides_edit", "arguments": {"fn": "addSlide", "args": [2]}},
    )
    assert json.loads(reply["result"]["content"][0]["text"]) == {"slides": 3}
    at(page, "1/3")
    assert "# New slide" in until(
        lambda: deck.read_text() if "# New slide" in deck.read_text() else ""
    )
    page.keyboard.press("ControlOrMeta+z")  # the whole agent edit is one undo step
    at(page, "1/2")
    until(lambda: deck.read_text() == DECK)
    reply = mcp(host, "tools/call", {"name": "slides_render", "arguments": {"index": 1}})
    image = reply["result"]["content"][0]
    assert image["mimeType"] == "image/png"
    width, height = struct.unpack(">II", base64.b64decode(image["data"])[16:24])
    assert width * 9 == height * 16
    assert page.errors == []
    page.close()


def ask_in_background(host, name, arguments):
    """Start a tool call that nobody waits for: its answer will not get through."""
    thread = threading.Thread(target=lambda: tool_or_nothing(host, name, arguments), daemon=True)
    thread.start()


def tool_or_nothing(host, name, arguments):
    """Call a tool; the call ends with an error when the host stops, which is fine here."""
    try:
        mcp(host, "tools/call", {"name": name, "arguments": arguments})
    except OSError:
        pass


def test_a_page_answer_the_host_does_not_take_is_reported_not_left_unhandled(browser, rig):
    # The host waits its real page timeout (30 s) before it reports an unanswered request.
    deck = pathlib.Path(rig.path)
    rig.set_deck(DECK)
    page, host = open_page(browser, rig, deck)
    page.errors = []
    page.on("pageerror", lambda e: page.errors.append(str(e)))
    page.route("**/api/page-request/**", lambda route: route.abort())  # the answer cannot be sent
    open_rig_page(page, rig)
    ask_in_background(host, "slides_list", {})
    page.wait_for_function(
        "document.querySelector('#toast')?.textContent.includes('answer to an agent request')",
        timeout=60000,
    )
    ask_in_background(host, "slides_render", {"index": 0})
    page.wait_for_function(
        "document.querySelector('#toast')?.textContent.includes('answer to a page request')",
        timeout=60000,
    )
    assert page.errors == []
    page.close()
