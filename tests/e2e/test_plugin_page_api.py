"""Contract 1.1 in the page.

What the manifest draws (quick access, panels, backstage, slot controls), the host API calls
and a second window that mounts one view.
"""

import json
import pathlib
import shutil
import urllib.request
from concurrent.futures import ThreadPoolExecutor

import pytest
from helpers import VIEW, connect, open_rig_page, until
from test_plugin_views import ROOT, STRIP, open_file

from tests.harness.rig import Rig

# the page's host sockets, so that a test can drop one (the page reconnects by itself)
KEEP_SOCKETS = """
const Socket = window.WebSocket;
window.__sockets = [];
window.WebSocket = class extends Socket {
  constructor(...args) {
    super(...args);
    window.__sockets.push(this);
  }
};
"""


@pytest.fixture
def echo(browser, world, tmp_path, request):
    """(page, rig): the host over a workspace with a code file and an echo file.

    `page.session` is the rig, whose `ops` are the ops the page sent the host.

    `request.param`, when given, is the workspace's deck text.
    """
    plugins = tmp_path / "plugins"
    shutil.copytree(ROOT / "tests" / "fixtures" / "plugins" / "echo", plugins / "echo")
    shutil.copytree(ROOT / "plugins" / "slides", plugins / "slides")  # the deck routes ask it
    rig = Rig(world, plugins=plugins)
    try:
        folder = pathlib.Path(rig.workspace())
        (folder / "notes.py").write_text("x = 1\n")
        (folder / "a.echo").write_text("hello\n")
        if hasattr(request, "param"):
            (folder / "talk.md").write_text(request.param)
        page = browser.new_page(**VIEW)
        page.session = rig  # the ops the page sent the host
        page.add_init_script(KEEP_SOCKETS)
        page.errors = []
        page.on("pageerror", lambda e: page.errors.append(str(e)))
        open_rig_page(page, rig)
        page.wait_for_function("window.__echo")
        yield page, rig
        page.close()
        assert page.errors == []
    finally:
        rig.close()


def test_quick_access_panels_backstage_and_slots_are_drawn_from_the_manifest(echo):
    page, _rig = echo
    # quick access: after Redo, the command's button follows its `when`, the slot is drawn once
    until(lambda: page.is_visible("#qat #echo-badge"))
    assert page.is_hidden("#qat button:text-is('Say')")
    assert (
        page.evaluate("document.getElementById('redo-btn').nextElementSibling.textContent") == "Say"
    )
    open_file(page, "notes.py")
    until(lambda: page.is_visible("#qat button:text-is('Say')"))
    page.click("#qat button:text-is('Say')")
    page.wait_for_selector("#toast.on:text-is('echo says hi')")
    # a side panel: an icon in the bar, drawn when shown
    page.click("#ibar [data-view='echo.log']")
    page.wait_for_selector("#echo-panel")
    # a backstage page
    page.click("#tab-file")
    page.click("#bs-nav [data-page='echo.about']")
    page.wait_for_selector("#echo-about")
    page.keyboard.press("Escape")
    # a slot control of a ribbon tab that shows while an echo document is active
    open_file(page, "a.echo")
    page.wait_for_selector("[data-panel=echo-echo] #echo-swatch")


def test_file_opens_on_the_active_views_plugins_default_page_else_on_the_first_page(echo):
    page, _ = echo
    echo_tab = "#rtabs [role=tab][data-tab=echo-echo]"  # shows while an echo view is in front
    open_file(page, "a.echo")
    until(lambda: page.is_visible(echo_tab))  # the file opens when its read answers
    page.click("#tab-file")
    page.wait_for_selector("#bs-nav [data-page='echo.about'][aria-selected='true']")
    page.keyboard.press("Escape")
    open_file(page, "notes.py")
    until(lambda: page.is_hidden(echo_tab))
    page.click("#tab-file")
    page.wait_for_selector("#bs-nav [data-page='workspace'][aria-selected='true']")


def test_host_api_calls_reach_the_service_the_store_and_the_page_request_handler(echo):
    page, rig = echo
    assert page.evaluate("window.__echo.api('ping', {a: 1})") == {"pong": {"a": 1}}
    page.evaluate("window.__echo.store.set('k', 'v')")
    assert page.evaluate("window.__echo.store.get('k')") == "v"
    assert page.evaluate("localStorage.getItem('skyde.plugin.echo.k')") == "v"
    request = urllib.request.Request(
        f"http://127.0.0.1:{rig.port}/plugins/echo/api/ask?token={rig.token}",
        data=json.dumps({"kind": "draw", "params": {"n": 5}}).encode(),
        headers={"Origin": f"http://127.0.0.1:{rig.port}", "Content-Type": "application/json"},
    )
    with ThreadPoolExecutor() as pool:
        answer = pool.submit(urllib.request.urlopen, request, None, 20).result()
    assert json.load(answer) == {"drawn": 5}
    assert page.evaluate("typeof window.__echo.ui.el") == "function"
    assert page.evaluate("window.__echo.theme.tokens()") is not None


def test_the_kernel_runs_code_and_the_outputs_mount_in_a_box(echo):
    page, _rig = echo
    assert page.evaluate("window.__echo.kernel.ready()") is False
    connect(page)
    assert page.evaluate("window.__echo.kernel.ready()") is True
    page.evaluate(
        "document.body.append(Object.assign(document.createElement('div'), {id: 'echo-out'}))"
    )
    page.evaluate("window.__echo.outputs.mount(document.getElementById('echo-out'), {id: 'k'})")
    page.wait_for_selector("#echo-out .cell")
    status = page.evaluate("window.__echo.kernel.run('print(\"stream\")', {id: 'k'})")
    assert status == "ok"
    page.wait_for_selector("#echo-out .out:has-text('hello')")


def test_a_view_takes_its_keys_before_the_host_defaults_while_it_is_active(echo):
    page, _rig = echo
    open_file(page, "a.echo")
    page.wait_for_selector("#echo-side")
    page.click("#echo-side")
    page.keyboard.press("q")
    page.keyboard.press("c")  # the host's chrome shortcut, taken by the view first
    assert page.evaluate("window.__echoKeys") == "qc"
    assert page.evaluate("document.body.classList.contains('chrome-off')") is False
    open_file(page, "notes.py")
    page.wait_for_selector("#ed-tabs [aria-selected=true]:text-is('notes.py')")
    page.evaluate("document.activeElement.blur()")
    page.keyboard.press("q")
    assert page.evaluate("window.__echoKeys") == "qc"


def test_a_plugins_token_set_is_in_force_while_its_view_is_active(echo):
    page, _rig = echo
    open_file(page, "notes.py")
    page.wait_for_selector("#ed-tabs [aria-selected=true]:text-is('notes.py')")
    defaults = page.evaluate("window.__echo.theme.tokens()")
    assert defaults["--bg"].startswith("#") and defaults["--text"].startswith("#")
    assert "monospace" in defaults["--font-code"]  # the terminal's font is a host token
    page.evaluate("window.__echo.theme.set({'--bg': '#123456', '--text': '#fedcba'})")
    assert page.evaluate("window.__echo.theme.tokens()") == defaults  # a code tab is shown
    open_file(page, "a.echo")
    page.wait_for_selector("#echo-side")
    assert page.evaluate("window.__echo.theme.tokens()") == {"--bg": "#123456", "--text": "#fedcba"}
    page.click("#ed-tabs .ed-tab:text-is('notes.py')")
    assert page.evaluate("window.__echo.theme.tokens()") == defaults
    page.click("#ed-tabs .ed-tab:text-is('a.echo')")
    assert page.evaluate("window.__echo.theme.tokens()")["--bg"] == "#123456"


def test_a_view_fills_the_window_and_keeps_esc_until_it_gives_the_chrome_back(echo):
    page, _rig = echo
    refused = "window.__echo.views.fullscreen(true)"
    with pytest.raises(Exception, match="none of its views is active"):
        page.evaluate(refused)
    open_file(page, "a.echo")
    page.wait_for_selector("#echo-side")
    page.evaluate("window.__echo.views.fullscreen(true)")
    for chrome in ("#top", "#ibar", "#ed-tabs"):
        assert page.is_hidden(chrome), chrome
    assert page.is_visible("#echo-side")
    page.keyboard.press("Escape")
    assert page.evaluate("window.__echoKeys") == "Escape"
    assert page.is_hidden("#top")
    page.evaluate("window.__echo.views.fullscreen(false)")
    assert page.is_visible("#top") and page.is_visible("#ed-tabs")


def test_files_backstage_outputs_and_interrupt_of_the_host_api(echo):
    page, rig = echo
    host = "window.__echo"
    assert (
        page.evaluate(f"{host}.files.url('pics/a b.png')")
        == f"/files/pics/a%20b.png?token={rig.token}"
    )
    page.evaluate(f"{host}.backstage.open('about')")
    page.wait_for_selector("#echo-about")
    assert page.evaluate(f"{host}.backstage.close()") is True
    assert page.is_hidden("#backstage")
    with pytest.raises(Exception, match="declares no backstage page nope"):
        page.evaluate(f"{host}.backstage.open('nope')")
    page.evaluate(
        "for (const id of ['echo-g', 'echo-c']) document.body.append("
        "Object.assign(document.createElement('div'), {id}))"
    )
    page.evaluate(f"{host}.outputs.mount(document.getElementById('echo-g'), {{kind: 'gauges'}})")
    assert page.evaluate("!!document.querySelector('#echo-g > .gauges')")
    page.evaluate(
        f"{host}.outputs.mount(document.getElementById('echo-c'),"
        " {kind: 'control', opts: {var: 'x', label: 'Speed', kind: 'toggle', runs: 'a b'}},"
        " {onControl: (change) => (window.__echoControl = change)})"
    )
    page.wait_for_selector("#echo-c .control:has-text('Speed')")
    page.click("#echo-c .control input")
    page.wait_for_function("window.__echoControl")
    # the change goes to the plugin that mounted the control, with the cells it names
    assert page.evaluate("window.__echoControl") == {"name": "x", "value": True, "runs": ["a", "b"]}
    with pytest.raises(Exception, match='no renderer for items of kind "nope"'):
        page.evaluate(f"{host}.outputs.mount(document.body, {{kind: 'nope'}})")
    page.evaluate(f"{host}.kernel.interrupt()")  # with no kernel the op is not sent, and no throw


def test_a_second_window_boots_the_host_and_mounts_only_the_named_view(echo):
    page, _rig = echo
    with page.context.expect_page() as info:
        page.evaluate("window.__echo.windows.open('mirror', {n: 2})")
    second = info.value
    second.wait_for_selector("#echo-side")
    assert second.inner_text("#echo-side") == 'side {"n":2}'
    assert second.is_hidden("#top") and second.is_hidden(".slide")
    page.evaluate("window.__echo.channel('talk').postMessage('ping')")
    second.wait_for_selector("#echo-heard:text-is('ping')")
    second.close()


TWO_PROBES = """# Probes
```{embed} echo/a
:plugin: echo
:view: probe
:params: {"name": "waiting", "wait": true}
```
```{embed} echo/b
:plugin: echo
:view: probe
:params: {"name": "idle"}
```
"""


@pytest.mark.parametrize("echo", [TWO_PROBES], indirect=True)
def test_a_still_waits_for_its_own_views_work_not_for_another_view_of_the_plugin(echo):
    page, _rig = echo
    page.wait_for_function("window.__echoStills?.waiting !== undefined")
    stills = page.evaluate("window.__echoStills")
    # the waiting view's still is taken at the bound (2 s); the idle one's at once
    assert stills["waiting"] >= 2000
    assert stills["idle"] < 1000


def test_the_host_api_answers_the_window_the_workspace_and_the_kernel_state(echo):
    page, _rig = echo
    host = "window.__echo"
    assert page.evaluate(f"{host}.windowName") is None  # the main window, not a plugin window
    answer = page.evaluate(f"{host}.workspace()")
    assert answer["workspace"]["id"] and answer["moved"] is None
    assert isinstance(answer["open"], list)
    state = page.evaluate(f"{host}.kernel.state()")
    assert set(state) >= {"conn", "kernel"}
    assert page.evaluate(f"{host}.kernel.deadMessage").startswith("Kernel stopped")


def test_the_host_api_resolves_colours_reads_tokens_and_builds_the_plugins_urls(echo):
    page, rig = echo
    host = "window.__echo"
    assert page.evaluate(f"{host}.theme.resolve('rgb(255, 0, 0)')") == "#ff0000"
    page.evaluate(
        "document.body.append(Object.assign(document.createElement('div'),"
        " {id: 'echo-t', style: '--x: #00ff00; --font-x: Menlo, monospace'}))"
    )
    at = "document.getElementById('echo-t')"
    assert page.evaluate(f"{host}.theme.resolve('var(--x)', {at})") == "#00ff00"
    assert page.evaluate(f"{host}.theme.read({at}, ['--x', '--font-x', '--nope'])") == {
        "--x": "#00ff00",
        "--font-x": "Menlo, monospace",
    }
    assert {"--bg", "--font-code"} <= set(page.evaluate(f"{host}.theme.names"))
    assert {"theme", "dark", "accent", "seed"} <= set(page.evaluate(f"{host}.theme.look()"))
    page.evaluate(f"{host}.theme.accent('#123456')")
    assert page.evaluate(f"{host}.theme.look().seed") == "#123456"  # over the user's default
    page.evaluate(f"{host}.theme.accent(null)")
    assert page.evaluate(f"{host}.theme.look().seed") != "#123456"
    assert (
        page.evaluate(f"{host}.url('/plugins/echo/api/x?a=1')")
        == f"/plugins/echo/api/x?a=1&token={rig.token}"
    )
    with pytest.raises(Exception, match="echo may build URLs only under /plugins/echo/"):
        page.evaluate(f"{host}.url('/api/open')")


def test_a_refused_api_call_rejects_with_the_services_message_and_status(echo):
    page, _rig = echo
    refused = page.evaluate(
        "window.__echo.api('refuse', {message: 'stale', status: 409})"
        ".catch((e) => ({message: e.message, status: e.status}))"
    )
    # the host names the plugin in the message
    assert refused == {"message": "plugin echo: stale", "status": 409}


def test_the_ui_kit_tells_a_key_in_a_text_field_from_a_key_for_the_view(echo):
    page, _rig = echo
    in_field = "(tag) => window.__echo.ui.inField({target: document.createElement(tag)})"
    assert page.evaluate(f"({in_field})('div')") is False
    page.evaluate(
        "document.body.append(Object.assign(document.createElement('input'), {id: 'echo-i'}))"
    )
    assert page.evaluate("window.__echo.ui.inField({target: document.getElementById('echo-i')})")


def test_the_kernel_members_open_the_sheet_connect_set_a_variable_and_restart_on_a_yes(echo):
    page, _rig = echo
    kernel = "window.__echo.kernel"
    assert page.evaluate(f"{kernel}.open()") is True
    assert page.evaluate(f"{kernel}.look({{conn: 'connected', kernel: 'idle'}})")[0] == "idle"
    page.evaluate(f"{kernel}.sheet(true)")
    assert page.is_visible("#sheet")
    page.evaluate(f"{kernel}.sheet(false)")
    assert page.is_hidden("#sheet")
    assert page.evaluate(f"{kernel}.connect()") is True
    page.wait_for_selector("#status:has-text('idle')")
    page.evaluate(f"{kernel}.setVar('speed', 3)")
    until(lambda: {"op": "set_var", "name": "speed", "value": 3} in page.session.ops)
    page.evaluate(f"void {kernel}.restart()")  # settles when the user answers
    page.click("dialog.ptrust [data-ask=no]")
    page.evaluate(f"void {kernel}.restart()")  # settles when the user answers
    page.click("dialog.ptrust [data-ask=yes]")
    until(lambda: {"op": "restart"} in page.session.ops)
    assert page.session.ops.count({"op": "restart"}) == 1  # the dismissed ask sent nothing


def test_confirm_runs_its_action_on_a_yes_only_and_ready_resolves_after_the_plugins(echo):
    page, _rig = echo
    ask = "window.__ran = false; void window.__echo.confirm('Go?', () => (window.__ran = true))"
    page.evaluate(ask)
    page.click("dialog.ptrust [data-ask=no]")
    page.wait_for_selector("dialog.ptrust", state="detached")
    assert page.evaluate("window.__ran") is False
    page.evaluate(ask)
    page.click("dialog.ptrust [data-ask=yes]")
    page.wait_for_function("window.__ran === true")
    assert page.evaluate("window.__echo.ready().then(() => true)") is True


def test_pending_after_a_reconnect_names_this_plugins_running_cells_by_their_bare_ids(echo):
    page, _rig = echo
    connect(page)
    page.evaluate(
        "window.__echo.kernel.on('pending', (ev) => (window.__echoPending = ev.cells));"
        "window.__echo.kernel.run('sleep', {id: 'long'}); null"  # runs until interrupted
    )
    until(lambda: page.session.running)
    page.evaluate("window.__sockets.at(-1).close()")
    page.wait_for_function("window.__echoPending")
    assert page.evaluate("window.__echoPending") == ["long"]
    page.evaluate("window.__echo.kernel.interrupt()")


def test_a_driven_cell_takes_its_run_button_and_controls_hand_over_their_values(echo):
    page, _rig = echo
    host = "window.__echo"
    page.evaluate(
        f"document.body.append({host}.outputs.cell({{id: 'd',"
        " onRun: (cell, advance) => (window.__echoRan = [cell.id, !!advance])}).el)"
    )
    page.click(".cell[data-id='d'] .run, .cell:last-of-type .run")
    page.wait_for_function("window.__echoRan")
    assert page.evaluate("window.__echoRan") == ["d", False]
    assert page.locator("#view-area .cell").count() == 0  # the plugin places it, not the host
    page.evaluate(
        "document.body.append(Object.assign(document.createElement('div'), {id: 'echo-cs'}))"
    )
    for name in ("x", "x"):  # two controls of one variable
        page.evaluate(
            f"{host}.outputs.mount(document.getElementById('echo-cs'),"
            f" {{kind: 'control', opts: {{var: '{name}', kind: 'toggle'}}}})"
        )
    page.wait_for_selector("#echo-cs .control >> nth=1")
    handed = page.evaluate(
        f"(() => {{ const got = []; {host}.outputs.applyControls("
        "document.getElementById('echo-cs'), (n, v) => got.push([n, v])); return got; })()"
    )
    assert handed == [["x", False]]  # once per variable, with its current value


def test_the_kernel_settings_of_the_view_in_front_apply_and_a_tab_switch_reapplies_them(echo):
    page, _rig = echo
    connect(page)
    dpi = '"figure.dpi": 504'  # the echo view's ratio 7 times the inline backend's 72 dpi
    page.evaluate(
        "window.__echo.kernel.document({envFile: () => undefined, plotRatio: () => 7});"
        "window.__echo.kernel.refreshPlots()"
    )

    def sent():
        return [op for op in page.session.ops if op["op"] == "setup" and dpi in op["code"]]

    assert sent() == []  # the Deck is in front: the echo view's settings wait
    open_file(page, "a.echo")
    until(lambda: len(sent()) == 1)  # its tab came to the front: its settings apply
    page.click("#ed-tabs [data-view='slides.edit']")
    later = '"figure.dpi": 576'  # ratio 8, set while the Deck is in front
    page.evaluate(
        "window.__echo.kernel.document({envFile: () => undefined, plotRatio: () => 8});"
        "window.__echo.kernel.refreshPlots()"
    )
    assert not any(later in op.get("code", "") for op in page.session.ops)
    page.click("#ed-tabs [role=tab]:text-is('a.echo')")
    until(lambda: any(later in op.get("code", "") for op in page.session.ops))


def test_events_for_a_plugin_that_has_not_started_are_held_and_the_newest_per_topic_handed_over(
    echo,
):
    page, _rig = echo
    connect(page)
    page.evaluate("window.__echo.kernel.run('sleep', {id: 'long'}); null")
    until(lambda: page.session.running)
    held = []
    # the plugin list waits until the test lets it go
    page.route("**/api/plugins*", lambda route: held.append(route))
    page.reload()
    page.wait_for_function("document.body.dataset.conn === 'connected'")
    until(lambda: held)
    page.evaluate(
        "for (const n of [1, 2]) window.__sockets.at(-1).onmessage("
        "{data: JSON.stringify({ev: 'note', to: 'echo', n})})"
    )
    held[0].continue_()
    page.wait_for_function("window.__echo")
    assert page.evaluate("window.__echoNotes") == [2]
    assert page.evaluate("window.__echoPendingAtStart") == ["long"]
    page.evaluate("window.__echo.kernel.interrupt()")


def test_opening_a_file_changes_the_open_folder_and_every_plugin_hears_it(echo):
    page, _rig = echo
    page.evaluate("window.__echo.documents.create('b.echo', 'bee\\n')")
    assert page.evaluate("window.__echo.documents.claimedBy('b.echo')") == "echo"
    assert page.evaluate("window.__echo.documents.claimedBy('notes.py')") is None
    page.evaluate("window.__echo.workspace.open('b.echo')")
    page.wait_for_function("window.__echoChanges?.length")
    change = page.evaluate("window.__echoChanges[0]")
    assert change["workspace"]["id"] and "b.echo" in change["open"]


def test_an_explicit_file_kind_opens_in_its_view_only_when_opened_as_that_kind(echo):
    page, _rig = echo
    page.evaluate("window.__echo.documents.create('c.memo', 'memo\\n')")
    assert page.evaluate("window.__echo.documents.claimedBy('c.memo')") is None
    open_file(page, "c.memo")  # the Explorer gives it to the code editor
    until(lambda: page.locator(f"{STRIP}[aria-selected=true]").inner_text() == "c.memo")
    assert page.locator(".plugin-tab:not([hidden]) #echo-side").count() == 0
    page.evaluate("window.__echo.views.open('c.memo')")  # the plugin opens it as its own kind
    page.wait_for_selector(".plugin-tab:not([hidden]) #echo-side")
    page.evaluate("window.__echo.workspace.open('c.memo')")  # sent `as: echo.memo`
    page.wait_for_function("window.__echoChanges?.some((c) => c.open.includes('c.memo'))")


def test_save_version_saves_every_dirty_document_of_the_workspace_first(echo):
    page, rig = echo
    page.evaluate(
        "window.__echo.documents.open('a.echo')"
        ".then((doc) => doc.edit((value) => ({...value, text: 'changed\\n'})))"
    )
    page.keyboard.press("Meta+Shift+S")
    until(lambda: (rig.world.path("talk/a.echo")).read_text() == "changed\n")
    request = urllib.request.Request(
        f"http://127.0.0.1:{rig.port}/api/versions",
        headers={"Authorization": f"Bearer {rig.token}"},
    )
    until(lambda: json.load(urllib.request.urlopen(request, timeout=10))["versions"])


def test_media_items_take_their_saved_file_and_say_which_file_they_show(echo):
    page, _rig = echo
    host = "window.__echo"
    assert page.evaluate(f"{host}.outputs.media") is None
    saved = {"name": "fig.png", "kind": "image", "url": "/media/fig.png", "mtime": 1}
    shown = page.evaluate(
        f"(saved) => {host}.outputs.mount(document.body.appendChild("
        "document.createElement('div')), {kind: 'media', glob: '*.png', saved: [saved]}).file()",
        saved,
    )
    assert shown == saved
    assert page.evaluate(f"{host}.kernel.state().media") in (True, False)


def test_a_raw_api_call_answers_the_reply_untouched_and_a_refusal_still_rejects(echo):
    page, _rig = echo
    raw = page.evaluate(
        "window.__echo.api('ping', {a: 1}, {raw: true})"
        ".then(async (r) => [r instanceof Response, await r.json()])"
    )
    assert raw == [True, {"pong": {"a": 1}}]
    refused = page.evaluate(
        "window.__echo.api('refuse', {message: 'stale', status: 409}, {raw: true})"
        ".catch((e) => ({message: e.message, status: e.status}))"
    )
    assert refused == {"message": "plugin echo: stale", "status": 409}


def test_the_trust_dialog_answers_true_for_trust_and_false_for_not_now(echo):
    page, _rig = echo
    ask = "window.__echo.ui.trust({title: 'Trust this?', lead: 'It runs ', command: 'make all'})"
    page.evaluate(f"() => {{ window.__asked = {ask}; }}")
    assert page.inner_text("dialog.ptrust code") == "make all"
    page.click("dialog.ptrust [data-trust=yes]")
    assert page.evaluate("window.__asked") is True
    page.evaluate(f"() => {{ window.__asked = {ask}; }}")
    page.click("dialog.ptrust [data-trust=no]")
    assert page.evaluate("window.__asked") is False


def test_a_plugin_opens_a_document_of_its_kind_with_a_codec_of_its_own(echo):
    page, _rig = echo
    codec = "{parse: (t) => ({up: t.toUpperCase()}), serialise: (v) => v.up.toLowerCase()}"
    opened = f"window.__echo.documents.open('a.echo', {codec}, {{autosave: 0}})"
    assert page.evaluate(f"{opened}.then((doc) => doc.value.up)") == "HELLO\n"
    refused = page.evaluate(
        f"Promise.resolve().then(() => window.__echo.documents.open('notes.py', {codec}))"
        ".catch((e) => e.message)"
    )
    assert refused == "plugin echo has no file kind for notes.py"


def test_a_plugin_sets_its_own_context_keys_and_presenting_and_hears_every_change(echo):
    page, _rig = echo
    heard = page.evaluate(
        """() => {
          const context = window.__echo.context, keys = [];
          context.on((key) => keys.push(key));
          context.set("echo.mode", 1);
          context.set("presenting", true);
          const presenting = context.get("presenting");
          context.set("presenting", false);
          return [keys, presenting];
        }"""
    )
    assert heard == [["echo.mode", "presenting", "presenting"], True]
    refused = page.evaluate(
        "() => { try { window.__echo.context.set('view', 'x'); } catch (e) { return e.message; } }"
    )
    assert refused == 'plugin echo may set only context keys under "echo." and presenting'


def test_a_plugins_search_source_shows_its_groups_and_a_hit_runs_its_show(echo):
    page, _rig = echo
    page.evaluate(
        """() => window.__echo.search.source("Echo", (query) => [{title: `Echo ${query}`,
          hits: [{snippet: "the echo hit", show: () => (window.__echoShown = query)}]}])"""
    )
    page.click("#ibar [data-view=search]")
    page.fill("#sr-q", "ring")
    page.keyboard.press("Enter")
    echo_root = "#sr-results .sr-root:has(> h2:text-is('Echo'))"
    assert page.inner_text(f"{echo_root} h3") == "Echo ring (1)"
    page.click(f"{echo_root} .sr-hit")
    assert page.evaluate("window.__echoShown") == "ring"


def test_the_code_editors_insert_goes_to_the_plugin_whose_view_was_last_in_front(echo):
    page, _rig = echo
    # after every plugin started: the deck takes the action while it starts
    let_go = page.evaluate_handle(
        "window.__echo.ready().then(() =>"
        " window.__echo.editor.onInsert((code) => (window.__echoInserted = code)))"
    )
    # the echo view in front, then a code tab over it: the echo tab must have been shown, since a
    # document whose read ends after a later open never takes the front
    open_file(page, "a.echo")
    page.wait_for_selector("#ed-tabs .ed-tab:text-is('a.echo')[aria-selected=true]")
    open_file(page, "notes.py")
    page.wait_for_selector("#editor-area:not([hidden]) .cm-content")
    page.click("#fins")
    assert page.evaluate("window.__echoInserted") == "x = 1\n"
    page.evaluate("window.__echoInserted = null")
    cells = page.locator("#stage .cell").count()
    page.click("#ed-tabs [data-view='slides.edit']")  # the deck in front: the deck takes it
    page.click("#ed-tabs .ed-tab:text-is('notes.py')")
    page.click("#fins")
    until(lambda: page.locator("#stage .cell").count() == cells + 1)
    assert page.evaluate("window.__echoInserted") is None
    page.evaluate("(off) => off()", let_go)
    open_file(page, "a.echo")  # echo in front again, but it let go
    page.wait_for_selector("#ed-tabs .ed-tab:text-is('a.echo')[aria-selected=true]")
    page.click("#ed-tabs .ed-tab:text-is('notes.py')")
    page.click("#fins")
    assert page.evaluate("window.__echoInserted") is None


def test_a_document_read_that_ends_after_a_later_open_does_not_take_the_front(echo):
    page, _rig = echo
    # the echo file's read request leaves late: its answer arrives after notes.py is shown
    page.evaluate(
        """() => {
          const send = WebSocket.prototype.send;
          window.__release = null;
          WebSocket.prototype.send = function (data) {
            if (typeof data === "string" && data.includes("doc:workspace:a.echo")) {
              window.__release = () => send.call(this, data);
              window.__held = true;
              return;
            }
            return send.call(this, data);
          };
        }"""
    )
    open_file(page, "a.echo")
    page.wait_for_function("window.__held")
    open_file(page, "notes.py")
    page.wait_for_selector("#editor-area:not([hidden]) .cm-content")
    page.evaluate("window.__release()")
    page.wait_for_selector("#ed-tabs [data-view='echo.side']")
    assert page.locator("#ed-tabs .ed-tab").all_text_contents()[-2:] == ["a.echo", "notes.py"]
    assert page.get_attribute("#ed-tabs .ed-tab:text-is('notes.py')", "aria-selected") == "true"
    assert page.is_visible("#editor-area")


def test_a_plugin_opens_its_side_panel_and_asks_whether_it_shows(echo):
    page, _rig = echo
    page.evaluate("window.__echo.ready().then(() => window.__echo.panels.open('log'))")
    page.wait_for_selector("#echo-panel")
    assert page.get_attribute("#ibar [data-view='echo.log']", "aria-selected") == "true"
    assert page.evaluate("window.__echo.panels.shown('log')") is True
    page.click("#ibar [data-view='echo.log']")  # the open view's icon collapses the panel
    assert page.evaluate("window.__echo.panels.shown('log')") is False
    refusal = "() => { try { window.__echo.panels.open('nope'); } catch (e) { return e.message; } }"
    assert page.evaluate(refusal) == "plugin echo declares no panel nope"


def test_ribbon_controls_carry_their_command_and_title_and_follow_every_context_key(echo):
    page, _rig = echo
    open_file(page, "a.echo")
    say = "[data-panel=echo-echo] [data-command='echo.say']"
    until(lambda: page.is_visible(say))
    assert page.get_attribute(say, "title") == "Say hi in a toast"
    page.click(say)
    assert page.evaluate("window.__echoControl") == "echo.say"  # the handler got the control
    # a tab that joins the host's Code tab: its group shows there while an echo view is in front
    joined = "[data-panel=code] [data-command='echo.say']"
    page.click("#tab-code")
    assert page.is_visible(joined)
    # a key other than the view: the contextual tab appears selected and the group shows, then
    # both go and the tab the contextual tab replaced (Code) comes back
    flagged = "[data-panel=echo-echo] [aria-label=Flagged]"
    assert page.is_hidden(flagged)
    page.evaluate("window.__echo.context.set('echo.flag', true)")
    until(lambda: page.get_attribute("#tab-echo-flag", "aria-selected") == "true")
    assert page.is_visible("[data-panel=echo-flag] [data-command='echo.say']")
    page.click("#tab-echo-echo")
    assert page.is_visible(flagged)
    page.click("#tab-echo-flag")
    page.evaluate("window.__echo.context.set('echo.flag', false)")
    until(lambda: page.is_hidden("#tab-echo-flag"))
    assert page.get_attribute("#tab-code", "aria-selected") == "true"
    assert page.is_hidden(flagged)
    open_file(page, "notes.py")
    until(lambda: page.is_hidden(joined))
    assert page.is_visible("#interrupt")  # the host's own controls stay


def test_the_ui_kit_sanitizes_html_with_the_hosts_purifier_and_its_options(echo):
    page, _rig = echo
    ui = "window.__echo.ui"
    # no inline handler in the input: parsing one reports a CSP violation even though it never runs
    dirty = "'<b>ok</b><script>steal()</script><iframe src=\"https://example.com\"></iframe>'"
    assert page.evaluate(f"{ui}.sanitize({dirty})") == "<b>ok</b>"
    picture = "'<svg><circle r=\"1\"></circle></svg>'"
    assert "circle" in page.evaluate(f"{ui}.sanitize({picture})")
    html_only = "{USE_PROFILES: {html: true}}"
    assert "circle" not in page.evaluate(f"{ui}.sanitize({picture}, {html_only})")


def test_a_plugins_manifest_styles_apply_before_its_page_half_starts(echo):
    page, _rig = echo
    assert page.evaluate("window.__echoStyledAtStart") == "1"


def test_print_shows_only_the_node_while_printing_and_removes_it_afterwards(echo):
    page, _rig = echo
    page.evaluate(
        "window.print = () => (window.__printed = document.getElementById('print-root').innerText);"
        " window.__echo.print(window.__echo.ui.h('p', {id: 'echo-sheet'}, 'sheet'))"
    )
    assert page.evaluate("window.__printed") == "sheet"
    page.emulate_media(media="print")
    assert page.is_visible("#echo-sheet")
    assert page.is_hidden("#ibar")
    page.emulate_media(media="screen")
    page.evaluate("dispatchEvent(new Event('afterprint'))")
    assert page.query_selector("#print-root") is None


RUN_DECK = '# T\n```{code-cell} python\nprint("stream")\n```\n'


@pytest.mark.parametrize("echo", [RUN_DECK], indirect=True)
def test_the_kernel_views_run_all_goes_to_the_offering_plugin_that_was_last_in_front(echo):
    page, _rig = echo
    let_go = page.evaluate_handle(
        "window.__echo.ready().then(() =>"
        " window.__echo.kernel.onRunAll(() => (window.__echoRuns = (window.__echoRuns ?? 0) + 1)))"
    )
    executes = lambda: sum(op["op"] == "execute" for op in page.session.ops)  # noqa: E731
    connect(page)
    open_file(page, "a.echo")  # the echo view in front: it takes Run all
    page.wait_for_selector("#ed-tabs .ed-tab:text-is('a.echo')[aria-selected=true]")
    page.click("#ibar [data-view=kernel]")
    page.click("#kv-run-all")
    until(lambda: page.evaluate("window.__echoRuns") == 1)
    assert executes() == 0
    page.click("#ed-tabs [data-view='slides.edit']")  # the deck in front, and it offers too
    page.click("#kv-run-all")
    until(lambda: executes() == 1)
    assert page.evaluate("window.__echoRuns") == 1
    page.evaluate("(off) => off()", let_go)  # echo lets go: the deck is the only one offering
    open_file(page, "a.echo")
    page.wait_for_selector("#ed-tabs .ed-tab:text-is('a.echo')[aria-selected=true]")
    page.click("#ibar [data-view=kernel]")
    page.click("#kv-run-all")
    until(lambda: executes() == 2)
    assert page.evaluate("window.__echoRuns") == 1
