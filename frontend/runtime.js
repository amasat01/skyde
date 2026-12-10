// Kernel runtime: toasts, connection state, host events (the one onEvent switch), running code
// on the kernel, plot theming, the connection sheet, Python and folder pickers. Called from main.js
// (wiring; net.connect delivers events here) and keys.js; plugins hear each adopted state and the
// kernel events through onKernel (the plugin host's host.kernel.on). Reads/writes S.state,
// S.lastTarget, S.retryT/retryN (silent reconnect while presenting), S.plotSent (once per ready
// kernel), S.hellos, S.lastMetrics, S.toastTimer.
import { setMacAppearance } from "./appearance.js";
import * as term from "./terminal.js";
import * as files from "./files.js";
import * as codeedit from "./codeedit.js";
import * as docstore from "./docstore.js";
import * as restore from "./restore.js";
import * as plugins from "./plugins.js";
import { context } from "./views.js";
import * as kernelview from "./kernelview.js";
import { ask } from "./trust.js";
import * as scmview from "./scmview.js";
import * as search from "./search.js";
import * as sites from "./sites.js";
import * as web from "./web.js";
import * as media from "./media.js";
import { panelLook, plotSetup, plotTokens } from "./plots.js";
import { tokens } from "./tokens.js";
import { metricsError, updateGauges } from "./gauges.js";
import { isOpen, send } from "./net.js";
import { el } from "./dom.js";
import { $, KERNEL_DEAD, S, store, windowName } from "./state.js";

const TOAST_MS = 2500,
  // a message with an action stays long enough to reach its button
  ACTION_TOAST_MS = 8000,
  RETRY_MIN_MS = 1000,
  RETRY_MAX_MS = 30000;

// --- messages

/** Hide the toast bar; it leaves the tab order and the pointer's reach with its buttons. */
export function hideToast() {
  const el = $("toast");
  if (el.contains(document.activeElement))
    /** @type {HTMLElement} */ (document.activeElement).blur();
  el.classList.remove("on");
  el.inert = true;
}

// counts the messages shown, so that a busy message's end() leaves a newer message alone
let messages = 0;

/**
 * Show a message in the toast bar (one at a time; a new one replaces the old). An `info` message
 * (the default) fades after a short time. An `error` message (a failure or a refusal) stays until
 * the user closes it with its x button or Esc, like a system notification. `{label, run}` adds
 * that one button to the message.
 * @param {string} text
 * @param {{label?: string, run?: () => void, level?: "info" | "error"}} [options]
 */
export function toast(text, options = {}) {
  show(text, options);
}

/**
 * Show work under way in the toast bar: `text` with a moving bar, until a newer message replaces
 * it or the answered end() takes it down (end() leaves a newer message alone).
 * @param {string} text
 * @returns {() => void}
 */
export function busy(text) {
  const shown = show(text, { level: "busy" });
  return () => {
    if (shown === messages) hideToast();
  };
}

/**
 * Put a message in the toast bar (toast, busy); answers its number in `messages`.
 * @param {string} text
 * @param {{label?: string, run?: () => void, level?: "info" | "error" | "busy"}} options
 */
function show(text, { label, run, level = "info" }) {
  const el = $("toast"),
    sticky = level === "error",
    working = level === "busy";
  el.textContent = text;
  if (label) {
    const button = Object.assign(document.createElement("button"), {
      type: "button",
      textContent: label,
    });
    button.onclick = run ?? null;
    el.append(" ", button);
  }
  if (sticky) {
    const close = Object.assign(document.createElement("button"), {
      type: "button",
      textContent: "×",
      className: "toast-close",
      title: "Close (Esc)",
    });
    close.setAttribute("aria-label", "Close message");
    close.onclick = hideToast;
    el.append(" ", close);
  }
  el.setAttribute("role", sticky ? "alert" : "status");
  el.classList.toggle("act", Boolean(label) || sticky);
  el.classList.toggle("err", sticky);
  el.classList.toggle("busy", working);
  el.classList.add("on");
  el.inert = false;
  clearTimeout(S.toastTimer);
  if (!sticky && !working) S.toastTimer = setTimeout(hideToast, label ? ACTION_TOAST_MS : TOAST_MS);
  return ++messages;
}

/**
 * The one confirmation for destructive actions (menu, sheet, 0,0 key): `fn` runs on yes, and the
 * promise says whether the user agreed. It is a dialog of the page: the app's webview shows no
 * browser `confirm`, which would answer no.
 */
export const confirmAction = (text, fn) => {
  return ask(text).then((yes) => {
    if (yes) fn();
    return yes;
  });
};

// --- connection state

/**
 * [status word, dot colour key] for a state {conn, kernel}: the kernel state while connected,
 * else the connection state. Used by the pill and the presenter cockpit.
 */
export const stateLook = (s) => {
  const connected = s.conn === "connected";
  const word = connected ? s.kernel : s.conn;
  // a disconnected host has no kernel colour
  const dot = !connected && s.conn === "disconnected" ? "none" : word;
  return [word, dot];
};
/**
 * Adopt a connection/kernel state from the host: update the pill and banner, send plot theming
 * once per ready kernel, tell the state listeners, and while presenting schedule a quiet
 * reconnect.
 */
export function setState(s) {
  S.state = s;
  context.set("kernel.state", s.kernel);
  files.state(s);
  codeedit.state(s);
  const [word, dot] = stateLook(s);
  $("status").textContent = word;
  showFolder();
  $("pill").title = s.detail || (s.cwd ? `${s.target?.host || "local"} \u00b7 ${s.cwd}` : "");
  $("pill-host").textContent = s.target?.host || $("host").value || "local";
  for (const d of document.querySelectorAll("#light, #pv-dot, .pstate")) d.dataset.s = dot;
  $("banner").hidden = s.conn !== "reconnecting";
  document.body.dataset.conn = s.conn;
  if (kernelReady()) sendPlots();
  else S.plotSent = false;
  for (const fn of [...kernelListeners]) fn({ ...s, ev: "state" });
  if (s.conn === "connected") {
    S.lastTarget = s.target || S.lastTarget;
    S.retryN = 0;
    clearTimeout(S.retryT);
    S.retryT = null;
  } else if (s.conn === "disconnected" && context.get("presenting") && S.lastTarget && !S.retryT)
    // on stage: reconnect quietly in the background, with backoff
    S.retryT = setTimeout(
      () => {
        S.retryT = null;
        send({ op: "connect", target: S.lastTarget });
      },
      Math.min(RETRY_MAX_MS, RETRY_MIN_MS * 2 ** S.retryN++), // exponential backoff, capped
    );
}

/** The last two parts of a path, `proj/sub` for `/home/me/proj/sub`: what the pill shows. */
const shortFolder = (path) => path.split("/").filter(Boolean).slice(-2).join("/");
/**
 * True when the kernel's folder `cwd` is the one the deck's `folder` asks for. The page knows the
 * absolute `cwd` but not the host's home, and the host resolves the folder with `cd <folder> &&
 * pwd -P` from home (symlinks resolved), so the deck's folder without a leading `~/` is compared as
 * a path suffix of `cwd`.
 */
function folderMatches(cwd, folder) {
  const tail = folder
    .replace(/^~?\/?/, "")
    .replace(/^(\.\/)+/, "")
    .replace(/\/$/, "");
  return !tail || cwd === folder || cwd.endsWith(`/${tail}`) || (folder === "~" && !!cwd);
}
/**
 * Show the kernel's folder in the pill and, when the deck states another folder than the one the
 * connected kernel runs in, the pill's warning and the sheet's button that reconnects in the
 * deck's folder.
 */
function showFolder() {
  const { cwd } = S.state,
    { folder } = documentKernel.kernelKey(),
    differs = !!(S.state.conn === "connected" && cwd && folder && !folderMatches(cwd, folder));
  $("pill-cwd").textContent = cwd ? shortFolder(cwd) : "";
  $("pill").toggleAttribute("data-warn", differs);
  $("cwd-warn").hidden = !differs;
  $("cwd-warn-text").textContent = differs
    ? `The kernel runs in ${cwd}, the deck asks for ${folder}`
    : "";
}

/** True when connected and the kernel can take work (idle or busy). */
export const kernelReady = () =>
  S.state.conn === "connected" && ["idle", "busy"].includes(S.state.kernel);
/**
 * What the view in front asks of the kernel: `envFile()` the env file a connect loads,
 * `kernelKey()` the {host, python, folder} it states for the connection (any may be missing), and
 * `plotRatio()` the pixel ratio of its figures, or null when it takes no plot theming, and
 * `panel()` its panel numbers (opacity, radius, soft; any may be missing).
 */
const NO_DOCUMENT = {
  envFile: () => undefined,
  kernelKey: () => ({}),
  plotRatio: () => null,
  panel: () => ({}),
};
let documentKernel = NO_DOCUMENT;

/** Set what the view in front asks of the kernel (the hooks of `documentKernel`; null: none). */
export function setDocumentKernel(hooks) {
  documentKernel = hooks ?? NO_DOCUMENT;
}

/**
 * Plot theming: send a silent setup cell with matplotlib rcParams from the host's token set to a
 * ready kernel, again whenever the set in force or the document's pixel ratio changes.
 * S.plotSent holds the code the kernel has.
 */
export function sendPlots() {
  const ratio = kernelReady() ? documentKernel.plotRatio() : null;
  if (ratio === null) return;
  const panel = panelLook(documentKernel.panel?.());
  const code = plotSetup({ ...plotTokens(tokens()), ratio, panel });
  if (code !== S.plotSent && send({ op: "setup", code })) S.plotSent = code;
}
// the token set in force changed (mode, look, template or view)
document.addEventListener("skyde-tokens", sendPlots);

// after a reconnect the host lists the cells it still runs; any plugin cell shown as running
// that is not listed lost its run
function reconcile(pending) {
  const live = new Set(pending || []);
  for (const c of plugins.mounted.values())
    if (c.el.dataset.status === "running" && !live.has(c.id))
      c.done({ status: "lost", count: null, ms: null });
}

/** cell id -> resolve(status): runCode's callers wait for the cell's `done` event. */
const waiters = new Map();

const kernelListeners = new Set();
const KERNEL_EVENTS = ["output", "done", "metrics"]; // the host events `onKernel` listeners get

/**
 * Call `fn(ev)` for each adopted state (`ev: "state"`), the `pending` cells after a connect and
 * each kernel output, done and metrics event; answers the way to stop.
 */
export function onKernel(fn) {
  kernelListeners.add(fn);
  return () => kernelListeners.delete(fn);
}

/**
 * Dispatch one event of the host (`ev.ev` names it) to the page module that owns it: plugin cells,
 * terminal, media, files, web, gauges; an event addressed to a plugin (`to`) goes to the plugins.
 */
export function onEvent(ev) {
  if (ev.to) return plugins.event(ev);
  if (KERNEL_EVENTS.includes(ev.ev)) for (const fn of [...kernelListeners]) fn(ev);
  switch (ev.ev) {
    case "hello":
      // a new socket: the host knows nothing this page asked on an earlier one, or before any;
      // told first, so that the views see the state that follows as a new socket's
      plugins.hello();
      scmview.hello();
      kernelview.hello();
      setState(ev.state);
      reconcile(ev.pending);
      for (const fn of [...kernelListeners]) fn({ ev: "pending", cells: ev.pending || [] });
      for (const addressed of ev.plugin_events ?? []) plugins.event(addressed);
      media.hello(ev.media);
      term.hello(S.hellos++ > 0);
      break;
    case "state":
      setState(ev);
      break;
    case "auth_prompt":
      if (!windowName) authPrompt(ev);
      break;
    case "auth_cancel":
      if (!windowName) authCancel(ev.id);
      break;
    case "output":
      plugins.mounted.get(ev.cell)?.output(ev);
      break;
    case "done":
      plugins.mounted.get(ev.cell)?.done(ev);
      waiters.get(ev.cell)?.(ev.status);
      waiters.delete(ev.cell);
      break;
    case "term_output":
      term.output(ev.data);
      break;
    case "term_exit":
      term.exit(ev.reason);
      break;
    case "media":
      media.add(ev);
      break;
    case "appearance":
      setMacAppearance(ev);
      break;
    case "pythons":
      showPythons(ev);
      break;
    case "dir":
      if (!files.event(ev)) showDir(ev);
      break;
    case "web":
      web.event(ev);
      break;
    case "mirror":
      toast(`Replaced on the host by the Mac's version: ${ev.replaced.join(", ")}`);
      break;
    case "kernel_cwd":
      if (S.workspace) {
        S.workspace.kernel_cwd = ev.cwd;
        $("kcwd").value = ev.cwd;
      }
      kernelview.event(ev);
      break;
    case "kernel_inspect":
    case "bus_overview":
    case "bus_topic":
      kernelview.event(ev);
      break;
    case "git_status":
    case "git_diff":
      scmview.event(ev);
      break;
    case "lint":
    case "formatted":
      codeedit.event(ev);
      break;
    case "file":
    case "file_saved":
    case "file_changed":
      scmview.event(ev);
      codeedit.event(ev);
      docstore.event(ev);
      break;
    case "versions":
    case "version":
      restore.event(ev);
      break;
    case "bus":
    case "agent_request":
    case "page_request":
    case "service_result":
      plugins.event(ev);
      break;
    case "upload":
      files.event(ev);
      break;
    case "search":
      search.event(ev);
      break;
    case "metrics_error":
      // the metrics stream broke: the gauges say n/a and why, until the next good metrics event
      metricsError(ev.reason);
      break;
    case "metrics":
      S.lastMetrics = ev;
      updateGauges(ev);
      break;
    case "error":
      // a refused choice is undone
      if (ev.op === "set_kernel_cwd" && S.workspace) $("kcwd").value = S.workspace.kernel_cwd;
      if (ev.op === "kernel_inspect") {
        kernelview.event(ev);
        break;
      }
      if (ev.op === "term_open") {
        term.hint(ev.msg);
        break;
      }
      // a site a plugin page asked for: that page says so, not a toast
      if (ev.op === "web_open" && sites.failed(ev)) break;
      if (
        codeedit.event(ev) ||
        docstore.event(ev) ||
        /^(setup|list_pythons|list_dir|term_)/.test(ev.op || "")
      )
        break;
      toast(ev.op === "connect" ? `Connection failed: ${ev.msg}` : ev.msg, { level: "error" });
      break;
  }
}

// SSH keyboard-interactive prompts: asked one at a time in a modal, in the order they came (two
// logins can prompt at once); each is answered exactly once, by OK, Cancel or Escape (empty
// answers), or withdrawn by the host (`auth_cancel`), and the answers never go anywhere else
const prompts = [];
function authPrompt(ev) {
  prompts.push(ev);
  if (prompts.length === 1) showPrompt();
}

// the host no longer waits for prompt `id`: drop it unanswered; when it was the one on screen,
// the next one takes its place or the modal closes
function authCancel(id) {
  const at = prompts.findIndex((p) => p.id === id);
  if (at < 0) return;
  prompts.splice(at, 1);
  if (at > 0) return;
  if (prompts.length) showPrompt();
  else /** @type {HTMLDialogElement} */ ($("auth")).close();
}

// show the oldest waiting prompt in the modal
function showPrompt() {
  const ev = prompts[0],
    dialog = /** @type {HTMLDialogElement} */ ($("auth")),
    fields = $("auth-fields");
  $("auth-title").textContent = ev.title;
  fields.replaceChildren();
  for (const p of ev.prompts) {
    const label = document.createElement("label"),
      input = document.createElement("input");
    label.textContent = p.text;
    input.type = p.echo ? "text" : "password";
    label.append(input);
    fields.append(label);
  }
  const reply = (answers) => {
    send({ op: "auth_reply", id: ev.id, answers });
    prompts.shift();
    if (prompts.length) showPrompt();
    else dialog.close();
  };
  $("auth-form").onsubmit = (e) => {
    e.preventDefault();
    reply(
      [.../** @type {NodeListOf<HTMLInputElement>} */ (fields.querySelectorAll("input"))].map(
        (i) => i.value,
      ),
    );
  };
  $("auth-cancel").onclick = () => reply([]);
  dialog.oncancel = (e) => {
    e.preventDefault(); // Escape: the dialog stays for the next prompt, if any
    reply([]);
  };
  if (!dialog.open) dialog.showModal();
}

// --- running cells

/**
 * Run `code` on the kernel as cell `id` and resolve with the done status. The outputs reach the
 * cell of that id (`cells`), if one is mounted. Rejects, naming why, when the host or the kernel
 * cannot take it.
 */
export function runCode(
  id,
  code,
  { timeout, lang } = /** @type {{timeout?: number, lang?: string}} */ ({}),
) {
  if (!isOpen()) return Promise.reject(new Error("not connected to the host"));
  if (S.state.kernel === "dead") return Promise.reject(new Error(KERNEL_DEAD));
  if (!kernelReady()) return Promise.reject(new Error("the kernel is not connected"));
  return new Promise((resolve, reject) => {
    waiters.set(id, resolve);
    const sent = send({
      op: "execute",
      cell: id,
      code,
      ...(timeout > 0 ? { timeout } : {}),
      ...(lang && lang !== "python" ? { lang } : {}),
    });
    if (!sent) reject(new Error("not connected to the host"));
  });
}

// --- connection sheet

/** The connection sheet element (host, Python, session, folder) and its open/close. */
export const sheet = $("sheet");
/** Open or close the connection sheet; opening probes the host's Pythons. */
export function setSheet(open) {
  sheet.hidden = !open;
  $("pill").setAttribute("aria-expanded", String(open));
  if (open) {
    fillFromDeck();
    $("python").focus();
    listPythons();
  }
}

// The sheet fields the user changed since the deck's key last changed: they win over the deck.
const edited = new Set();
let askedKey = "";
const markEdited =
  (...fields) =>
  () =>
    fields.forEach((f) => edited.add(f));
// another host brings its own remembered folder
$("host").addEventListener("change", markEdited("host", "cwd"));
$("python").addEventListener("change", markEdited("python"));
$("cwd").addEventListener("change", markEdited("cwd"));
/**
 * Fill the sheet's host, Python and folder from the deck's `kernel` key, over the remembered
 * values, except fields the user changed since the key last changed; notes it in the sheet.
 */
function fillFromDeck() {
  const ask = documentKernel.kernelKey(),
    key = JSON.stringify(ask);
  if (key !== askedKey) edited.clear();
  askedKey = key;
  const fields = { host: ask.host, python: ask.python, cwd: ask.folder };
  for (const [id, value] of Object.entries(fields)) {
    if (value === undefined || edited.has(id)) continue;
    if (id === "host" && ![...$("host").options].some((o) => o.value === value))
      $("host").add(new Option(value, value)); // a host the SSH config does not list
    /** @type {HTMLInputElement} */ ($(id)).value = value;
  }
  $("from-deck").hidden = !Object.keys(ask).length;
  showFolder();
}

/** Connect again with the folder the deck asks for, so the running kernel follows it. */
export function reconnectInDeckFolder() {
  $("cwd").value = documentKernel.kernelKey().folder;
  edited.add("cwd"); // the folder is set: the fill must not put another one back
  connectFromSheet();
}

/**
 * Remember the sheet's choices and send `connect`. Returns true when sent. Refused, with the reason
 * in the sheet's hint: a remote host without a Python path, or a page whose host socket is not
 * open (it reopens by itself).
 */
export function connectFromSheet() {
  fillFromDeck();
  const host = $("host").value,
    python = $("python").value,
    session = $("session").value || "default",
    hint = (text) => Object.assign($("hint"), { textContent: text, hidden: !text });
  hint(host && !python ? "Enter the Python path on the host." : "");
  if (host && !python) return false;
  store.set("host", host);
  store.set("python", python);
  store.set("session", session);
  const cwd = $("cwd").value.trim(),
    envFile = documentKernel.envFile();
  store.set("cwd:" + host, cwd);
  const sent = send({
    op: "connect",
    target: {
      kind: host ? "ssh" : "local",
      host,
      python: python || "python3",
      session,
      ...(cwd ? { cwd } : {}),
      ...(envFile ? { env_file: envFile } : {}),
    },
  });
  if (!sent)
    return (hint("The page is not connected to the host yet. Try again in a moment."), false);
  setSheet(false);
  return true;
}

// Python picker: the target's Pythons (the host probes them in one round trip); the manual path
// stays.
/**
 * Ask the host which Pythons the chosen host has (one round trip; the manual path stays
 * possible).
 */
export function listPythons() {
  const host = $("host").value;
  send({ op: "list_pythons", target: { kind: host ? "ssh" : "local", host } });
}
// fill the picker with the probed Pythons; ones without ipykernel are marked and cannot host a
// kernel until `pip install ipykernel`
function showPythons(ev) {
  if ((ev.host || "") !== $("host").value && !(ev.host === "local" && !$("host").value)) return;
  const box = $("pys");
  box.replaceChildren();
  box.hidden = !ev.items?.length;
  for (const it of ev.items || []) {
    const b = Object.assign(document.createElement("button"), {
      type: "button",
      className: "py" + (it.ipykernel ? "" : " no-ik"),
    });
    b.textContent =
      `${it.label || it.path} \u00b7 ${it.version || "?"} ` + `${it.ipykernel ? "\u2713" : ""}`;
    b.title = it.path + (it.ipykernel ? "" : "\nno ipykernel: pip install ipykernel");
    b.onclick = () => {
      $("python").value = it.path;
    };
    if (!it.ipykernel)
      b.append(
        Object.assign(document.createElement("small"), { textContent: "pip install ipykernel" }),
      );
    box.append(b);
  }
}

// Folder browser: one `list_dir` round trip per folder; .py files stand out (they are importable
// from the folder).
/** The folder browser element of the sheet. */
export const dirs = $("dirs");
/** List one folder of the chosen host (the host answers with a `dir` event). */
export function listDir(path) {
  const host = $("host").value;
  send({ op: "list_dir", target: { kind: host ? "ssh" : "local", host }, path });
}
// render a `dir` event in the folder browser; .py files stand out (importable from that folder)
function showDir(ev) {
  if ((ev.host || "") !== $("host").value && !(ev.host === "local" && !$("host").value)) return;
  const btn = (txt, fn) => Object.assign(el("button", "", txt), { type: "button", onclick: fn });
  dirs.replaceChildren(
    el("div", "dpath", ev.path),
    btn("Use this folder", () => {
      $("cwd").value = ev.path;
      dirs.hidden = true;
    }),
    btn("\u2b06 ..", () => listDir(ev.parent)),
  );
  for (const e of ev.entries)
    dirs.append(
      e.dir
        ? btn("\ud83d\udcc1 " + e.name, () => listDir(`${ev.path.replace(/\/$/, "")}/${e.name}`))
        : el("div", "f" + (e.name.endsWith(".py") ? " py" : ""), e.name),
    );
  if (ev.truncated) dirs.append(el("div", "f", "\u2026 more entries not shown"));
  dirs.hidden = false;
}

/** Confirm, then restart the kernel (memory is lost); resolves true when the user agreed. */
export const restartKernel = () =>
  confirmAction("Restart the kernel? Variables in memory will be lost.", () =>
    send({ op: "restart" }),
  );
