// The Kernel view (left panel): the kernel's state with its Interrupt, Restart, Restart and run
// all, Run all and Clear all outputs, its environment, its live variables and the bus topics. The
// kernel answers one `kernel_inspect` op with the environment and the variables (never
// user-visible code: the host asks silently); the bus topics come from one `bus_overview` taken
// when the view shows, kept live by the `bus_topic` events the host then pushes; no request
// repeats. Ages tick on a display timer. Wired by main.js
// (init) and fed `kernel_inspect`, `bus_overview` and `kernel_cwd` events by runtime.js (event).
import { el, h } from "./dom.js";
import { viewOpen } from "./sidebar.js";
import { $ } from "./state.js";
import { context } from "./views.js";

const VIEW = "kernel",
  AGE_MS = 500, // how often the topics' ages are redrawn while the view shows
  FOLDERS = { target: "target folder", workspace: "workspace" };

let app; // hooks from main.js: {send, on, look, ready, state, workspace, restart, runAll, clearAll}
let asking = false, // a `kernel_inspect` is on its way: one at a time
  again = false; // an execution ended meanwhile, so the answer is already out of date
const topics = new Map(); // topic -> its newest overview entry
let following = false; // the host is told this page shows the topics (its socket's own flag)
let clockOffset = 0; // the host's clock minus the page's, as of the newest overview
// Restart and run all in progress: "asked" once the restart went out, "down" once the kernel
// left its ready state.
let restarting = null;
let report = null; // the newest `kernel_inspect` answer, kept to redraw the page on a state change

/** A labelled value row of a definition list: `<dt>label</dt><dd data-field=key>value</dd>`. */
const row = (key, label, value = "") => [
  el("dt", "", label),
  h("dd", { textContent: value, dataset: { field: key } }),
];

const field = (key) => $("kernel-view").querySelector(`[data-field="${key}"]`);

/** A titled section of the view, `data-section` naming it for tests and styling. */
const section = (name, title, ...content) =>
  h(
    "section",
    { className: "kv-section", dataset: { section: name } },
    el("h3", "", title),
    ...content,
  );

/** A button of the state section; `id` is its stable id. */
const control = (id, label, onclick) =>
  h("button", { id, type: "button", textContent: label, onclick });

/** Restart (the user may refuse); Run all follows when the kernel is ready again. */
function restartAndRunAll() {
  app.restart().then((agreed) => {
    restarting = agreed ? "asked" : null;
  });
}

/**
 * Follow a Restart and run all to its end: the kernel leaves its ready state, and the next time
 * it is ready again every cell runs. The host announces both changes as `state` events.
 */
function continueRestart() {
  if (!restarting) return;
  if (!app.ready()) restarting = "down";
  else if (restarting === "down") {
    restarting = null;
    app.runAll();
  }
}

/** Build the view's sections once; their values are filled by `redraw`. */
function build() {
  const folder = h("select", { ariaLabel: "Kernel working folder", id: "kv-cwd" });
  folder.onchange = () => app.send({ op: "set_kernel_cwd", cwd: folder.value });
  for (const [value, label] of Object.entries(FOLDERS)) folder.add(new Option(label, value));
  $("kernel-view").replaceChildren(
    section(
      "state",
      "State",
      h(
        "dl",
        {},
        ...row("state", "State"),
        ...row("language", "Language", "python"),
        ...row("host", "Host"),
        ...row("connection", "Connection"),
      ),
      h(
        "div",
        { className: "kv-buttons" },
        control("kv-interrupt", "Interrupt", () => app.send({ op: "interrupt" })),
        control("kv-restart", "Restart", () => app.restart()),
        control("kv-restart-run-all", "Restart and run all", restartAndRunAll),
        control("kv-run-all", "Run all", () => app.runAll()),
        control("kv-clear-all", "Clear all outputs", () => app.clearAll()),
      ),
    ),
    section(
      "environment",
      "Environment",
      h(
        "dl",
        {},
        ...row("python", "Python"),
        ...row("executable", "Executable"),
        el("dt", "", "Working folder"),
        h("dd", { dataset: { field: "cwd-choice" } }, folder, el("code", "kv-path")),
        ...row("workspace", "SKYDE_WORKSPACE"),
        ...row("target", "SKYDE_TARGET"),
      ),
      el("h4", "", "Import path"),
      h("ol", { dataset: { field: "path" } }),
    ),
    section("variables", "Variables", el("div", "kv-note"), h("table", {}, h("tbody"))),
    section("topics", "Topics", el("div", "kv-note"), h("table", {}, h("tbody"))),
  );
}

/** Replace a table's rows with `rows` (arrays of cell texts), the first row of each a `th`. */
function fill(name, head, rows) {
  const table = $("kernel-view").querySelector(`[data-section="${name}"] table`);
  table.replaceChildren(
    h("thead", {}, h("tr", {}, ...head.map((t) => el("th", "", t)))),
    h("tbody", {}, ...rows.map((cells) => h("tr", {}, ...cells.map((t) => el("td", "", t))))),
  );
}

/** Set a section's note line (empty text hides it). */
function note(name, text) {
  const line = $("kernel-view").querySelector(`[data-section="${name}"] .kv-note`);
  line.textContent = text;
  line.hidden = !text;
}

/** Draw the state section and the buttons from the adopted state. */
function drawState() {
  const s = app.state(),
    [word] = app.look(s),
    ready = app.ready();
  field("state").textContent = word;
  field("host").textContent = s.target?.host || "local";
  field("connection").textContent = s.conn;
  /** @type {HTMLButtonElement} */ ($("kv-interrupt")).disabled = !ready;
  /** @type {HTMLButtonElement} */ ($("kv-restart")).disabled = s.conn !== "connected";
  /** @type {HTMLButtonElement} */ ($("kv-restart-run-all")).disabled =
    s.conn !== "connected" || !context.get("kernel.runAll");
  /** @type {HTMLButtonElement} */ ($("kv-run-all")).disabled =
    !ready || !context.get("kernel.runAll");
  /** @type {HTMLButtonElement} */ ($("kv-clear-all")).disabled = !context.get("kernel.runAll");
}

/** Put `text` in `node` (blank for none) and, for a path too long for the panel, in its tooltip. */
function show(node, text) {
  node.textContent = node.title = text ?? "";
  return node;
}

/** Draw the environment and the variables from the newest answer (blank without a kernel). */
function drawReport() {
  const r = app.ready() ? report : null,
    choice = /** @type {HTMLSelectElement} */ ($("kv-cwd")),
    workspace = app.workspace();
  for (const key of ["python", "executable", "workspace", "target"]) show(field(key), r?.[key]);
  choice.hidden = !workspace;
  if (workspace) choice.value = workspace.kernel_cwd;
  show(field("cwd-choice").querySelector(".kv-path"), r?.cwd);
  field("path").replaceChildren(...(r?.path ?? []).map((p) => show(el("li"), p)));
  fill(
    "variables",
    ["Name", "Type", "Value"],
    (r?.variables ?? []).map((v) => [v.name, v.type, v.repr]),
  );
  note("variables", variablesNote(r));
}

/** The line under the variables table: why it is empty or how many variables it leaves out. */
function variablesNote(r) {
  if (!app.ready()) return "No kernel running.";
  if (!r) return "";
  if (r.error) return r.error;
  if (r.count > r.variables.length) return `${r.count - r.variables.length} more not shown`;
  return r.count ? "" : "No variables yet.";
}

/** Ask the kernel for its listing; one request at a time, and again when it went stale. */
function inspect() {
  if (!viewOpen(VIEW) || !app.ready()) return;
  if (asking) {
    again = true;
    return;
  }
  asking = app.send({ op: "kernel_inspect" });
}

/** Follow the bus overview (or stop): the answer is the topics now, then changes arrive. */
function followTopics(follow) {
  const sent = app.send({ op: "bus_overview", follow });
  following = follow && sent;
}

/** A new socket: follow the topics again while the view shows (the host forgot the old follow). */
export function hello() {
  if (viewOpen(VIEW)) followTopics(true);
}

/** The kernel's answer: draw it, and ask again when an execution ended while it was on its way. */
function answered(ev) {
  asking = false;
  report = ev;
  drawReport();
  if (again) {
    again = false;
    inspect();
  }
}

/** Take the topics of a `bus_overview` answer and read the host's clock from it. */
function overview({ now, topics: list }) {
  clockOffset = now - performance.now();
  topics.clear();
  for (const entry of list) topics.set(entry.topic, entry);
  drawTopics();
}

/** Draw the topics by name; an age is read on the host's own clock. */
function drawTopics() {
  const now = performance.now() + clockOffset;
  note("topics", topics.size ? "" : "No topics yet.");
  fill(
    "topics",
    ["Topic", "Writer", "Value", "Age"],
    [...topics.values()]
      .sort((a, b) => (a.topic < b.topic ? -1 : 1))
      .map((t) => [t.topic, t.writer, t.preview ?? "", t.t === null ? "" : age(now - t.t)]),
  );
}

/** An age in ms as a short text: `0.4 s`, `12 s`, `3 min`. */
function age(ms) {
  const s = Math.max(0, ms) / 1000;
  return s < 10 ? `${s.toFixed(1)} s` : s < 90 ? `${Math.round(s)} s` : `${Math.round(s / 60)} min`;
}

/**
 * Route a host event of this view: the kernel's answer (or the refusal of the ask), the topics,
 * a changed folder.
 */
export function event(ev) {
  if (ev.ev === "kernel_inspect") answered(ev);
  else if (ev.ev === "error")
    answered({ ev: "kernel_inspect", error: ev.msg }); // op kernel_inspect
  else if (ev.ev === "bus_overview") overview(ev);
  else if (ev.ev === "bus_topic") {
    if (!viewOpen(VIEW)) return followTopics(false); // the view went away: stop being told
    topics.set(ev.topic, ev);
    drawTopics();
  } else if (ev.ev === "kernel_cwd") inspect();
}

/**
 * Wire the view. `a` = {send, on (kernel listener), look, ready, state, workspace, restart,
 * runAll(), clearAll()}: both hand their button to the plugin that offers Run all (`kernel.runAll`
 * in the context says whether one does).
 */
export function init(a) {
  app = a;
  build();
  drawState();
  drawReport();
  // the state and each ended execution; a state change also says whether the kernel can answer
  app.on((ev) => {
    if (ev.ev === "state") {
      // a new socket starts without the follow flag
      if (ev.conn !== "connected") following = false;
      else if (!following && viewOpen(VIEW)) followTopics(true);
      if (!app.ready()) asking = again = false; // a restarted kernel never answers the old ask
      continueRestart();
      drawState();
      drawReport();
      inspect();
    } else if (ev.ev === "done") inspect();
  });
  document.addEventListener("skyde-view", (e) => {
    if (e.detail.name !== VIEW) return following && followTopics(false);
    drawState();
    inspect();
    followTopics(true);
  });
  context.on(drawState); // the deck's Run all comes and goes with the view in front
  setInterval(() => viewOpen(VIEW) && drawTopics(), AGE_MS);
}
