// The view tabs: the one strip (`#ed-tabs`) of the open views. Each tab is registered by its owner
// (codeedit.js for a code file, plugins.js for a plugin's view); the window's home view (the Deck
// in the main window) is first and cannot be closed. The active tab sets the context key `view`,
// and the ribbon and the panes follow the context (ribbon.js, plugins.js). Also holds the context
// itself: the keys that conditions (when.js) are evaluated over.
import { el } from "./dom.js";
import { iconNode } from "./icons.js";
import { api } from "./net.js";
import { $ } from "./state.js";

/**
 * A tab: `label`, `title` (hover text), `viewId` (the `view` key while it is active: `code` or
 * `<plugin>.<view>`), `dirty()`, `show()` and `hide()` (the owner shows or hides its content),
 * `close()` (the owner confirms, cleans up and calls `removeTab`), and optionally `home` (the
 * window's home view: first in the strip, no close button, shown when the active tab closes),
 * `undo()`, `redo()` and `save(quiet)` for the quick-access strip and the keyboard (`quiet`: a
 * save the user did not ask for, announced by nobody), and `keys(event)`, the view's own keys,
 * offered each key press before the host's defaults (true: the view took it). `source`: the
 * `{root, path, target?}` of the file a view shows (a getter when it can change), for the switch to
 * its text (textswitch.js; a code tab is its own source). `outside`: a file
 * outside the workspace (a target host's file), which Save version leaves alone.
 * @typedef {{label: string, title: string, viewId: string, dirty: () => boolean,
 *   show: () => void, hide: () => void, close: () => void, home?: boolean, undo?: () => void,
 *   redo?: () => void, save?: (quiet?: boolean) => unknown,
 *   source?: {root: string, path: string, target?: object} | null,
 *   keys?: (e: KeyboardEvent) => boolean, outside?: boolean}} Tab
 */

/**
 * The strip place of a tab whose content is still being read (see `reserve`); not drawn. `asked`
 * is the count of views asked for when the user last opened it.
 * @typedef {{reserved: true, asked: number}} Slot
 */

/** The strip in order: tabs, and slots of tabs still being read. @type {(Tab | Slot)[]} */
const tabs = [];
/** The tabs of the strip, without the slots. */
const shown = () => /** @type {Tab[]} */ (tabs.filter((t) => !("reserved" in t)));
/** @type {Tab | null} */
let current = null; // null only until the first tab is shown
/** @type {Tab | null} */
let home = null;
/** How many views the user has asked for so far (opened or shown), for `activateIfLatest`. */
let asked = 0;
const values = new Map();
const listeners = new Set();

/** The context keys: `get(key)`, `set(key, value)` and `on(fn(key)) -> off` for changes. */
export const context = {
  get: (key) => values.get(key),
  set(key, value) {
    if (values.get(key) === value) return;
    values.set(key, value);
    for (const fn of [...listeners]) fn(key);
  },
  on(fn) {
    listeners.add(fn);
    return () => listeners.delete(fn);
  },
};

/** The tabs of the strip in order, without the slots of tabs still being read. */
export const list = shown;

/**
 * The offer drawn in the quick-access strip and the View tab for the active tab: `offer(tab)`
 * answers `{label, title, icon, go}` (the button's word, tooltip and icon name, and what a press
 * does), or null for none. Set once by textswitch.js.
 * @typedef {{label: string, title: string, icon: string, go: () => void}} Offer
 * @type {((tab: Tab) => Offer | null) | null}
 */
let offer = null;
/** Install the quick-access offer (see `offer`) and draw it. */
export function setOffer(fn) {
  offer = fn;
  render();
}

/** The active tab (null only before the first tab is shown). */
export const active = () => current;

/** Offer a key press to the active view's own keys; true when the view took it. */
export const viewKey = (e) => !!current?.keys?.(e);

/** True when a tab's document has unsaved changes. */
export const dirty = () => shown().some((tab) => tab.dirty());

/** Save every tab's document that has unsaved changes and is in the workspace, quietly. */
export async function saveAll() {
  for (const tab of shown()) if (!tab.outside && tab.dirty()) await tab.save?.(true);
}

/** Save the active view's document when it has unsaved changes, quietly; resolves when written. */
export async function saveActive() {
  if (current?.dirty()) await current.save?.(true);
}

/** The `view` and `doc.dirty` keys follow the active tab. */
function syncContext() {
  context.set("view", current?.viewId ?? "");
  context.set("doc.dirty", !!current?.dirty());
}

/** Draw the strip (shown with two tabs or more): each tab with its dirty dot and close button. */
function render() {
  const strip = $("ed-tabs");
  strip.hidden = shown().length < 2;
  strip.replaceChildren();
  for (const tab of shown()) {
    const name = tab.label,
      label = Object.assign(el("button", "ed-tab", name), { type: "button", title: tab.title });
    label.setAttribute("role", "tab");
    label.setAttribute("aria-selected", String(tab === current));
    label.dataset.view = tab.viewId;
    label.classList.toggle("dirty", !tab.home && tab.dirty());
    label.onclick = () => activate(tab);
    const item = el("span", "ed-item");
    item.append(label);
    if (!tab.home) {
      const close = Object.assign(el("button", "ed-x", "×"), { type: "button" });
      close.setAttribute("aria-label", `Close ${name}`);
      close.onclick = () => tab.close();
      item.append(close);
    }
    strip.append(item);
  }
  drawOffer(current && offer?.(current));
}

/** The two buttons of the offer: the quick-access strip's and the View tab's. */
const OFFER_BUTTONS = ["ed-switch", "vw-switch"];

/** Draw the offer in its buttons (icon and label); none: they hide. */
function drawOffer(end) {
  for (const id of OFFER_BUTTONS) {
    const button = $(id);
    button.hidden = !end;
    if (!end) continue;
    button.title = end.title;
    button.setAttribute("aria-label", end.title);
    button.onclick = end.go;
    const face = `${end.icon}|${end.label}`;
    if (button.dataset.face === face) continue;
    button.dataset.face = face;
    button.dataset.icon = end.icon;
    button.replaceChildren(iconNode({ name: end.icon }), end.label);
  }
}

syncContext();

/** Redraw the strip and the context after a tab's label or dirty state changed. */
export function refresh() {
  syncContext();
  render();
}

/** Show a tab; the selection belongs to a view, so it is cleared. */
export function activate(tab) {
  asked++;
  if (tab !== current) {
    current?.hide();
    current = tab;
    context.set("selection.kind", "");
    context.set("selection.ids", []);
    tab?.show();
  }
  refresh();
}

/**
 * Reserve the strip place of a tab the user just opened whose content is still being read, so
 * that tabs join the strip in the order they were opened: `addTab(tab, slot)` fills it and
 * `removeTab(slot)` gives it up. Passing the `slot` of a read still running records a second
 * open of the same view: it keeps its place and counts as asked for again.
 * @param {Slot} [slot]
 * @returns {Slot}
 */
export function reserve(slot) {
  const reserved = slot ?? { reserved: true, asked: 0 };
  reserved.asked = ++asked;
  if (!slot) tabs.push(reserved);
  return reserved;
}

/**
 * Show the tab that filled its reserved `slot` unless the user has opened or shown another view
 * since the slot was reserved: reads end in any order, and the view asked for last stays in front.
 * @param {Tab} tab
 * @param {Slot} slot
 */
export function activateIfLatest(tab, slot) {
  if (slot.asked === asked) activate(tab);
}

/**
 * Add a tab in its reserved `slot`, else at the end of the strip, a home view at its start (not
 * shown until `activate`).
 * @param {Tab} tab
 * @param {Slot} [slot]
 */
export function addTab(tab, slot) {
  if (tab.home) {
    home = tab;
    tabs.unshift(tab);
  } else if (slot && tabs.includes(slot)) tabs.splice(tabs.indexOf(slot), 1, tab);
  else tabs.push(tab);
  render();
}

/**
 * Remove a tab, or a slot nothing filled; the home view is shown when it was the active one.
 * @param {Tab | Slot} tab
 */
export function removeTab(tab) {
  tabs.splice(tabs.indexOf(tab), 1);
  if (current === tab) activate(home);
  else render();
}

/** The active view's call for the window leaving full screen by itself, while it fills it. */
let leaveFullscreen = null;
/**
 * Let the active view fill the window (`on`) or give the host's chrome back: the ribbon, the
 * activity bar and side panel, the tab strip, the pane dock and the dock are hidden meanwhile.
 * Keys stay the view's (Esc included), so the view decides when to leave. In the app window the
 * window itself goes in or out of macOS full screen (a full-screen page element would drop when
 * the presenter window opens), and `onLeave` is called if the user takes the window out of full
 * screen while the view fills it. Answers whether the window does the full screen: elsewhere the
 * view may ask the browser for it.
 */
export function fullscreen(on, onLeave) {
  document.body.classList.toggle("view-fullscreen", !!on);
  leaveFullscreen = on ? (onLeave ?? null) : null;
  if (window.skydeAppWindow !== true) return false;
  api("/api/app/window", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ action: "fullscreen", on: !!on }),
  }).catch((e) => console.error(`the window could not change full screen: ${e.message}`));
  return true;
}
// the window announces each change of its full screen (native/crates/app/src/titlebar.rs)
document.addEventListener("skyde-app-window", ({ detail }) => {
  const leave = leaveFullscreen;
  if (detail.fullscreen || !leave) return;
  leaveFullscreen = null;
  leave();
});
