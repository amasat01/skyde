// The ribbon: the quick-access strip's Save, Undo and Redo, the tabs that each show their own
// groups of controls, and the collapse to the tab names (kept per device). A tab or a group with
// a `data-when` condition (a plugin's, drawn by plugins.js) is shown only while the condition
// holds over the view context (views.js), checked again on every change of a context key: the
// tabs change with the active view, and a tab that appears while the view stays (one that follows
// the selection) is shown until it goes. The controls keep their own wiring in the modules that
// own them; this module only decides what is shown. Wired by main.js (main window only); each
// button named by `data-icon` in index.html gets that Lucide icon before its label.
import { fileInMenuBar, openFile } from "./backstage.js";
import { iconNode } from "./icons.js";
import { $, store } from "./state.js";
import { context } from "./views.js";
import { compile } from "./when.js";

const COLLAPSED_KEY = "ribbon-collapsed";

const bar = $("top"),
  conditions = new Map(), // source of a `data-when` -> its compiled condition
  chosen = new Map(), // view -> the tab last shown in it
  shownBefore = new Map(); // a tab that appeared while the view stayed -> the tab shown then
let active = ""; // the tab whose groups show

/** The ribbon's tabs, read each time: plugins.js adds tabs after the ribbon is wired. */
const tabsOf = () => [...bar.querySelectorAll('[role="tab"]')];

/** The tab panels (one per tab). */
const panelsOf = () => [...bar.querySelectorAll('[role="tabpanel"]')];

/** Show the tab named `name` (its groups, and the tab marked selected). */
function showTab(name) {
  active = name;
  chosen.set(context.get("view"), name);
  for (const t of tabsOf()) t.setAttribute("aria-selected", String(t.dataset.tab === name));
  for (const p of panelsOf()) p.hidden = p.dataset.panel !== name;
  fitGroups();
}

/**
 * A button's words: the text beside its icon, wrapped in a `.rb-word` span (once) so that a compact
 * group can hide it. The words become the button's accessible name and tooltip unless it has its
 * own, so nothing a compact group hides is lost. Answers false for a button with no icon or no
 * words (a field, a readout), which a compact group leaves as it is.
 */
function wordsOf(button) {
  if (!button.querySelector("svg")) return false;
  for (const node of [...button.childNodes])
    if (node.nodeType === Node.TEXT_NODE && node.textContent.trim()) {
      const word = Object.assign(document.createElement("span"), {
        className: "rb-word",
        textContent: node.textContent,
      });
      node.replaceWith(word);
    }
  const word = button.querySelector(".rb-word");
  if (!word) return false;
  const text = word.textContent.trim();
  if (!button.hasAttribute("aria-label")) button.setAttribute("aria-label", text);
  if (!button.title) button.title = text;
  return true;
}

/**
 * Compact when narrow: when the shown tab's groups do not fit the bar, they drop their button
 * words (`.rb-compact`: the icon stays, the words are the tooltip and the accessible name), the
 * rightmost group first and one group at a time, until the tab fits or no group has words left.
 * Every group is reset first, so a wider bar, another tab or a change in a group's controls (a
 * button that shows or hides) is judged afresh; nothing changes where the tab fits. The rule is
 * the ribbon's for every tab, the host's and the plugins' alike.
 */
function fitGroups() {
  const groups = [...bar.querySelectorAll(".rb-group")];
  for (const g of groups) g.classList.remove("rb-compact");
  const shown = groups.filter((g) => g.getClientRects().length);
  const overflows = () => {
    const last = shown.at(-1);
    return !!last && last.getBoundingClientRect().right > bar.getBoundingClientRect().right + 0.5;
  };
  for (const g of shown.toReversed()) {
    if (!overflows()) return;
    const buttons = [...g.querySelectorAll("button")].filter(wordsOf);
    if (buttons.length) g.classList.add("rb-compact");
  }
}

/** The compiled `data-when` condition of a tab or group, or null for one that is always there. */
function conditionOf(node) {
  const source = node.dataset.when;
  if (!source) return null;
  if (!conditions.has(source)) conditions.set(source, compile(source));
  return conditions.get(source);
}

/** Show the tabs and groups whose condition holds, hide the rest; answer the tabs that appeared. */
function applyConditions() {
  const appeared = [];
  for (const node of bar.querySelectorAll("[data-when]")) {
    const hidden = !conditionOf(node)(context.get);
    if (node.getAttribute("role") === "tab" && node.hidden && !hidden) appeared.push(node);
    node.hidden = hidden;
  }
  return appeared;
}

/**
 * Show the tab last used in this view, else the first tab that belongs to this view alone; a view
 * with none keeps the tab shown while it is still there.
 */
function followView() {
  const visible = tabsOf().filter((t) => !t.hidden),
    shown = visible.find((t) => t.dataset.tab === active),
    wanted =
      visible.find((t) => t.dataset.tab === chosen.get(context.get("view"))) ??
      visible.find((t) => t.dataset.when);
  if (wanted ? wanted !== shown : !shown) showTab((wanted ?? visible[0]).dataset.tab);
}

/**
 * After a change of context key `key`: apply the conditions; on a new view, follow it; else show a
 * tab that has just appeared, and when the shown tab goes, show again the tab it replaced.
 */
function followContext(key) {
  const appeared = applyConditions(),
    shown = tabsOf().find((t) => t.dataset.tab === active);
  if (key === "view") return followView();
  // a tab that goes hands on the tab it replaced, so a chain of contextual tabs returns home
  const back = shown?.hidden ? (shownBefore.get(active) ?? "") : active;
  if (appeared.length) {
    const tab = appeared[0].dataset.tab;
    shownBefore.set(tab, back);
    showTab(tab);
  } else if (shown?.hidden) {
    const previous = tabsOf().find((t) => t.dataset.tab === back && !t.hidden);
    if (previous) showTab(back);
    else followView();
  }
}

/** Collapse the ribbon to its tab names, or open it again; the choice is kept per device. */
function setCollapsed(collapsed) {
  bar.classList.toggle("rb-collapsed", collapsed);
  const toggle = $("rb-collapse"),
    label = collapsed ? "Expand the ribbon" : "Collapse the ribbon";
  toggle.setAttribute("aria-expanded", String(!collapsed));
  toggle.setAttribute("aria-label", label);
  toggle.title = label;
  store.set(COLLAPSED_KEY, collapsed ? "1" : "");
}

/**
 * Wire the ribbon. `save`, `undo` and `redo` are the commands of the quick-access strip (they act
 * on the active view's document).
 */
export function initRibbon({ save, undo, redo }) {
  for (const button of bar.querySelectorAll("[data-icon]"))
    button.prepend(iconNode({ name: button.dataset.icon }));
  $("save-btn").onclick = () => save();
  $("undo-btn").onclick = undo;
  $("redo-btn").onclick = redo;
  $("tab-file").hidden = fileInMenuBar;
  $("tab-file").onclick = openFile;
  const tablist = bar.querySelector('#rtabs [role="tablist"]'),
    tabOf = (e) => /** @type {Element} */ (e.target).closest('[role="tab"]');
  tablist.addEventListener("click", (e) => {
    const t = tabOf(e),
      collapsed = bar.classList.contains("rb-collapsed");
    if (!t) return;
    // a click on the tab already shown is half of a double-click: it must not open the ribbon
    if (collapsed && t.dataset.tab === active) return;
    showTab(t.dataset.tab);
    if (collapsed) setCollapsed(false);
  });
  tablist.addEventListener("dblclick", (e) => {
    const t = tabOf(e);
    if (t?.dataset.tab === active) setCollapsed(!bar.classList.contains("rb-collapsed"));
  });
  $("rb-collapse").onclick = () => setCollapsed(!bar.classList.contains("rb-collapsed"));
  context.on(followContext);
  // a width change, or a group gaining or losing a control, is judged again; wrapping a button's
  // words is not observed (class changes), so the fit settles
  addEventListener("resize", fitGroups);
  new MutationObserver(fitGroups).observe($("rgroups"), {
    attributeFilter: ["hidden"],
    childList: true,
    subtree: true,
  });
  setCollapsed(store.get(COLLAPSED_KEY) === "1");
  applyConditions();
  followView();
}
