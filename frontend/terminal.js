// The terminal: ONE live xterm per session, docked at the bottom of Edit mode (button or `t`) or
// placed in a {terminal} slot of a slide. The host runs a PTY attached to the session's tmux
// `shell` window; detaching leaves it alive. Called from main.js (init, host events), runtime.js
// (hello/hint/output/exit), plugin pages through the host API (place) and keys.js (toggle).
// Module state only; no S state.
import { Terminal, FitAddon } from "./vendor/xterm.js";
import { send } from "./net.js";
import { tokens } from "./tokens.js";
import { $ } from "./state.js";

const SCROLLBACK_LINES = 5000,
  FONT_SIZE_PX = 15,
  MIN_DOCK_PX = 80, // smallest dock height
  RESERVED_PX = 160; // space the dock always leaves for the slide above it
// term: the xterm; fit: its FitAddon; host: the element holding it (moved between dock and slot);
// opened: term_open sent; docked: panel shown; slot: the {terminal} slide slot currently showing
// it, which takes precedence over the dock
let term,
  fit,
  host,
  opened = false,
  blocked = false,
  docked = false,
  slot = null; // blocked: term_open failed, wait for the user or a reconnect

/** The xterm colours from the host's token set (tokens.js); the font is its `--font-code`. */
function colours() {
  const t = tokens();
  return {
    background: t["--bg"],
    foreground: t["--text"],
    cursor: t["--accent"],
    selectionBackground: t["--border"],
  };
}
document.addEventListener("skyde-tokens", () => {
  if (!term) return;
  term.options.theme = colours();
  term.options.fontFamily = tokens()["--font-code"];
});

// build the xterm (colours from the host's token set) and wire its I/O to the
// host; runs once, on first show
function create() {
  host = Object.assign(document.createElement("div"), { className: "term-host" });
  host.style.viewTransitionName = "terminal";
  term = new Terminal({
    cursorBlink: true,
    scrollback: SCROLLBACK_LINES,
    fontSize: FONT_SIZE_PX,
    fontFamily: tokens()["--font-code"],
    theme: colours(),
  });
  fit = new FitAddon();
  term.loadAddon(fit);
  term.open(host);
  document.fonts.ready.then(() => {
    term.options.fontFamily = term.options.fontFamily + " ";
    fit.fit();
    // the cell size depends on the font: re-measure once web fonts are there (re-setting the option
    // forces xterm to re-measure)
  });
  term.onData((data) => send({ op: "term_input", data }));
  term.onResize(({ cols, rows }) => send({ op: "term_resize", cols, rows }));
  new ResizeObserver(() => {
    if (host.isConnected && host.clientWidth) fit.fit();
  }).observe(host);
}

// reconcile the host element with the wanted parent (slot > dock > none), then fit and, once, ask
// the host to attach the PTY. The fit waits a frame so the parent has its final size.
function refresh() {
  const parent = slot || (docked ? $("dock-body") : null);
  $("dock").hidden = !docked || !!slot;
  document.body.classList.toggle("dock-on", docked && !slot);
  $("term-btn").setAttribute("aria-pressed", String(docked));
  if (!parent) return host?.remove();
  if (!term) create();
  if (host.parentNode !== parent) parent.append(host);
  requestAnimationFrame(() => {
    fit.fit();
    if (!opened && !blocked) opened = send({ op: "term_open", cols: term.cols, rows: term.rows });
  });
}

/** Show or hide the docked panel. */
export function toggle(on = !docked) {
  docked = on;
  blocked = false;
  refresh();
  if (on && !slot) term?.focus();
}
/**
 * Show the terminal in `el` (a slide's terminal slot), or with nothing in the dock; answers
 * `{release()}`, which gives the slot up when it still holds the terminal.
 */
export function place(el) {
  slot = el || null;
  if (slot || docked || host?.isConnected) refresh();
  return {
    release() {
      if (slot === el) place(null);
      return null;
    },
  };
}
/** Host events. */
export const output = (data) => term?.write(data);
/**
 * The terminal ended (shell exited, detached, or its reader failed): print a notice with the
 * host's `reason` when it gave one; the next open attaches a new one.
 */
export function exit(reason) {
  opened = false;
  term?.write(`\r\n[terminal closed${reason ? `: ${reason}` : ""}]\r\n`);
}
/**
 * `term_open` failed (the session's tmux is gone until reconnect or restart): say so in the
 * panel; the next open retries.
 */
export function hint(msg) {
  opened = false;
  blocked = true;
  term?.write(
    `\r\n[terminal: ${msg}. Reconnect or restart the kernel, then reopen the panel.]\r\n`,
  );
}
/**
 * The host said hello: after a reconnect (`again`) the PTY has to be attached anew; the first
 * hello only opens a pending one.
 */
export function hello(again) {
  if (again) opened = blocked = false;
  if (host?.isConnected) refresh();
}
/** Drag the panel's top edge to resize it. */
export function init() {
  const grip = $("dock-grip");
  grip.onpointerdown = (e) => {
    grip.setPointerCapture(e.pointerId);
    grip.onpointermove = (m) => {
      $("dock").style.height =
        Math.max(MIN_DOCK_PX, Math.min(innerHeight - RESERVED_PX, innerHeight - m.clientY)) + "px";
    };
    grip.onpointerup = () => {
      grip.onpointermove = grip.onpointerup = null;
    };
  };
  $("term-btn").onclick = () => toggle();
}
