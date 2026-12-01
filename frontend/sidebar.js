// The left side of the editor: an icon bar with one tab per view, the side panel that shows the
// open view, and the grip that sets the panel's width. Clicking the open view's icon collapses the
// panel, clicking another icon switches. The open view, the collapsed state and the width are kept
// per device. The host's views are in index.html and a plugin adds its own (addPanel); this module
// only decides which one shows and tells its owner (`skyde-view`, detail: {name, ...extra}) when it
// appears, so the owner fills it.
// Wired by main.js (main window only).
import { gripKey, wireGrip } from "./grip.js";
import { iconNode } from "./icons.js";
import { $, store } from "./state.js";

const VIEW_KEY = "view",
  OFF_KEY = "panel-off",
  WIDTH_KEY = "panel-w",
  NARROW_WINDOW = 1280, // the window width at which the default panel is MIN_DEFAULT wide
  MIN_DEFAULT = 180,
  DEFAULT_GROWTH = 0.2, // panel px added per window px beyond NARROW_WINDOW
  MIN_WIDTH = 160,
  MAX_DEFAULT = 280,
  MAX_WIDTH = 520;

const bar = $("ibar"),
  tabs = [...bar.querySelectorAll('[role="tab"]')],
  views = [...$("panel").querySelectorAll(".pview")],
  // the view the panel opens on when none is remembered: the tab the markup marks `data-default`
  defaultView = /** @type {HTMLElement} */ (bar.querySelector("[data-default]")).dataset.view;
let current = defaultView; // the view the panel shows, or would show when expanded
// the first view is chosen: at once for a remembered built-in view, else once the plugins have
// added their panels (panelsAdded), since one of them may be remembered or claim the default
let settled = false;

/** True when view `name` is showing: it is the chosen view and the panel is not collapsed. */
export const viewOpen = (name) =>
  settled && current === name && !document.body.classList.contains("panel-off");

/** Tell the view's owner that it is showing, so it fills itself. */
const announce = (extra) =>
  document.dispatchEvent(new CustomEvent("skyde-view", { detail: { name: current, ...extra } }));

/** Bring the icons, the title and the visible view in line with `current` and the collapse. */
function sync() {
  const open = !document.body.classList.contains("panel-off");
  for (const t of tabs) {
    const on = t.dataset.view === current;
    t.setAttribute("aria-selected", String(on && open));
    t.tabIndex = on ? 0 : -1; // one tab stop for the whole bar; arrows move inside it
  }
  for (const v of views) v.hidden = !settled || v.dataset.view !== current;
  $("pview-title").textContent = tabs.find((t) => t.dataset.view === current).title;
}

/**
 * Add a side panel of a plugin: an icon in the bar and a box in the panel, drawn by its owner when
 * `skyde-view` names `name`. The panel shows at once when it is the one this device remembers, or,
 * with none remembered, when it is the plugin's default. Returns the box.
 */
export function addPanel({ name, label, icon, isDefault = false }) {
  const tab = Object.assign(document.createElement("button"), {
      type: "button",
      title: label,
    }),
    box = Object.assign(document.createElement("div"), { className: "pview plugin-view" });
  box.setAttribute("role", "tabpanel");
  box.setAttribute("aria-label", label);
  tab.setAttribute("role", "tab");
  tab.setAttribute("aria-label", label);
  tab.dataset.view = box.dataset.view = name;
  tab.prepend(iconNode({ name: icon || "puzzle" }));
  box.hidden = true;
  tabs.at(-1).after(tab); // beside the last icon, in whatever box holds them
  $("panel").append(box);
  tabs.push(tab);
  views.push(box);
  wireTab(tab);
  const saved = store.get(VIEW_KEY);
  if (saved === name || (isDefault && !saved)) {
    current = name;
    sync();
  }
  return box;
}

/** A click on a bar icon opens its view, or collapses the panel when it is the open one. */
const wireTab = (t) =>
  (t.onclick = () => (viewOpen(t.dataset.view) ? setPanelOpen(false) : openView(t.dataset.view)));

/** Collapse or expand the panel; expanding announces the view again, which may be out of date. */
export function setPanelOpen(open) {
  document.body.classList.toggle("panel-off", !open);
  store.set(OFF_KEY, open ? "" : "1");
  sync();
  if (open && settled) announce();
}

/** Show view `name` (expanding the panel); `extra` rides on the announcement. */
export function openView(name, extra) {
  current = name;
  settled = true; // a view asked for by name is the choice; a plugin's default no longer applies
  store.set(VIEW_KEY, name);
  document.body.classList.remove("panel-off");
  store.set(OFF_KEY, "");
  sync();
  announce(extra);
}

/** Toggle the panel (the View tab's button): collapsed becomes open and the other way round. */
const togglePanel = () => setPanelOpen(document.body.classList.contains("panel-off"));

// the widths the panel may have: what leaves room for the stage is half the window at most
const limits = () => ({ min: MIN_WIDTH, max: Math.min(MAX_WIDTH, innerWidth / 2) });
// without a width the user chose, the panel grows with the window
const defaultWidth = () =>
  Math.min(
    MAX_DEFAULT,
    Math.max(MIN_DEFAULT, MIN_DEFAULT + (innerWidth - NARROW_WINDOW) * DEFAULT_GROWTH),
  );

/** The panel's width in px, clamped to its limits; `keep` remembers it in this browser. */
function setWidth(px, keep = true) {
  const { min, max } = limits(),
    w = Math.round(Math.min(max, Math.max(min, px)));
  $("work").style.setProperty("--panel-w", `${w}px`);
  $("pgrip").setAttribute("aria-valuenow", String(w));
  if (keep) store.set(WIDTH_KEY, String(w));
  return w;
}
// what the shared grip (grip.js) needs to know about this pane
const gripOf = {
  side: 1, // the grip is on the panel's right edge
  width: () => $("panel").offsetWidth,
  set: setWidth,
  limits,
  reset: () => {
    store.remove(WIDTH_KEY);
    setWidth(defaultWidth(), false);
  },
};

// arrows move focus between the icons (Home and End to the ends); Enter or Space then opens one
function tabKey(e) {
  const shown = tabs.filter((t) => !t.hidden),
    i = shown.indexOf(e.target),
    to = { ArrowDown: i + 1, ArrowUp: i - 1, Home: 0, End: shown.length - 1 }[e.key];
  if (i < 0 || to === undefined) return false;
  shown[(to + shown.length) % shown.length].focus();
  return true;
}

/**
 * The sidebar's keys, offered by keys.js's router: the icon bar's arrows and the grip's arrows.
 * True when the key was ours (its default action is already prevented).
 */
export function sidebarKey(e) {
  const mine = tabKey(e) || (e.target === $("pgrip") && gripKey(e, gripOf));
  if (mine) e.preventDefault();
  return mine;
}

/** Wire the icon bar and the grip, restore the remembered view and width, and open the view. */
export function initSidebar() {
  for (const t of bar.querySelectorAll("[data-icon]"))
    t.prepend(iconNode({ name: t.dataset.icon }));
  const saved = store.get(VIEW_KEY);
  settled = tabs.some((t) => t.dataset.view === saved);
  if (settled) current = saved;
  setWidth(Number(store.get(WIDTH_KEY)) || defaultWidth(), false);
  document.body.classList.toggle("panel-off", store.get(OFF_KEY) === "1");
  tabs.forEach(wireTab);
  $("ptoggle").onclick = togglePanel;
  const grip = $("pgrip");
  grip.setAttribute("aria-valuemin", String(MIN_WIDTH));
  grip.setAttribute("aria-valuemax", String(MAX_WIDTH));
  wireGrip(grip, gripOf);
  // a deck that is not a workspace has no Versions icon: its view gives way to the default one
  document.addEventListener("skyde-workspace", () => {
    if (!tabs.find((t) => t.dataset.view === current).hidden) return;
    current = defaultView;
    sync();
    if (viewOpen(current)) announce();
  });
  sync();
  if (viewOpen(current)) announce();
}

/** The plugins have added their panels (or failed to): choose and open the first view now. */
export function panelsAdded() {
  if (settled) return;
  settled = true;
  sync();
  if (viewOpen(current)) announce();
}
