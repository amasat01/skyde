// The File backstage: a full-page overlay over the editor with a list of pages (New, Workspace,
// Save version, Versions, Share, Settings, then the plugins' pages). This module shows the pages
// and returns focus on the way out (to the File tab; in the app window, whose menu bar holds File
// and which has no File tab, to where the user was); what a page does belongs to the module that
// owns it, which listens for `skyde-backstage-page` (detail: the page name) to fill the page when
// it opens and for `skyde-backstage-closed`.
// Wired by main.js (main window only).
import { $ } from "./state.js";
import { context } from "./views.js";

/** True in the app window (its injected script sets `window.skydeAppWindow`): File is its menu. */
export const fileInMenuBar = window.skydeAppWindow === true;

const backstage = $("backstage"),
  pages = [...backstage.querySelectorAll('[role="tabpanel"]')],
  entries = [...backstage.querySelectorAll('[role="tab"]')];
let returnFocusTo = null; // where focus was when the backstage opened

/** Show page `name`: its entry is selected, its section visible, and its owner told to fill it. */
function showPage(name) {
  for (const e of entries) e.setAttribute("aria-selected", String(e.dataset.page === name));
  for (const p of pages) p.hidden = p.dataset.page !== name;
  document.dispatchEvent(new CustomEvent("skyde-backstage-page", { detail: name }));
}

/**
 * Add a plugin's page `name` to the list; returns the box its owner draws into. `plugin` is the
 * plugin's id; with `isDefault` File opens on this page while that plugin's view is active.
 */
export function addPage({ name, label, plugin, isDefault = false }) {
  const entry = Object.assign(document.createElement("button"), { type: "button" }),
    page = Object.assign(document.createElement("section"), { className: "plugin-view" });
  entry.setAttribute("role", "tab");
  entry.textContent = label;
  entry.dataset.page = page.dataset.page = name;
  page.dataset.plugin = plugin;
  page.toggleAttribute("data-default", isDefault);
  page.setAttribute("role", "tabpanel");
  page.setAttribute("aria-label", label);
  page.hidden = true;
  entry.onclick = () => showPage(name);
  $("bs-nav").append(entry);
  $("bs-body").append(page);
  entries.push(entry);
  pages.push(page);
  return page;
}

/** Open the backstage on page `name`; the editor behind it takes no input meanwhile. */
export function openBackstage(name) {
  returnFocusTo = document.activeElement;
  $("top").inert = $("work").inert = true;
  backstage.hidden = false;
  showPage(name);
  backstage.querySelector('[aria-selected="true"]').focus();
}

/**
 * Open the backstage as File does: on the active view's plugin's default page, else on the first
 * page of the list.
 */
export function openFile() {
  const plugin = String(context.get("view") ?? "").split(".")[0],
    page = pages.find((p) => p.dataset.plugin === plugin && p.hasAttribute("data-default"));
  openBackstage((page ?? pages[0]).dataset.page);
}

/** Close the backstage and give focus back (see above); false when it was not open. */
export function closeBackstage() {
  if (backstage.hidden) return false;
  backstage.hidden = true;
  document.dispatchEvent(new Event("skyde-backstage-closed"));
  $("top").inert = $("work").inert = false;
  (fileInMenuBar ? returnFocusTo : $("tab-file"))?.focus();
  return true;
}

/** Wire the page list and the back arrow. The ribbon wires the File tab. */
export function initBackstage() {
  for (const e of entries) e.onclick = () => showPage(e.dataset.page);
  $("bs-back").onclick = closeBackstage;
}
