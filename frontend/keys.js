// The one key router: every keydown in the page lands in route(), which offers it, in order, to the
// shown message (Esc), the popover, the connection sheet and the backstage (Esc), the sidebar's
// focused icon bar or grip, then to the active view's own keys (views.js: a plugin view's
// `ctx.keys`, the Deck's from deckkeys.js), and last to the host's defaults: Save and Save
// version, the active tab's undo and redo, form fields and the single-letter host shortcuts (t:
// terminal, c: chrome). Imported by main.js for its listener.
import { closeBackstage } from "./backstage.js";
import { popKey } from "./popover.js";
import { hideToast, setSheet, sheet } from "./runtime.js";
import { sidebarKey } from "./sidebar.js";
import { toggle as switchText } from "./textswitch.js";
import { inField } from "./dom.js";
import { $, windowName } from "./state.js";
import * as term from "./terminal.js";
import { active, viewKey } from "./views.js";

// the host's defaults after the view had its turn: Save (Shift: a version), the active tab's undo
// and redo, the text switch. True when the key was used.
function hostKey(e) {
  if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "s") {
    e.preventDefault();
    if (e.shiftKey) document.dispatchEvent(new Event("skyde-save-version"));
    else active()?.save?.();
    return true;
  }
  // Option+Cmd+U: the view and the text of the same file (`code`: Option turns the letter into a
  // dead key on a Mac)
  if (e.altKey && (e.metaKey || e.ctrlKey) && e.code === "KeyU") {
    e.preventDefault();
    switchText();
    return true;
  }
  // a tab with its own undo takes Cmd/Ctrl+Z; a text field keeps the browser's, and a key the
  // focused code editor already handled (defaultPrevented) is not undone a second time
  const own = active();
  if (own?.undo && (e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "z") {
    if (e.defaultPrevented || inField(e)) return true;
    e.preventDefault();
    if (e.shiftKey) own.redo();
    else own.undo();
    return true;
  }
  return false;
}

// the single keydown handler; the order of the early returns is the priority of the layers (see
// the header)
function route(e) {
  // Esc inside a shown message (its close button has the focus) closes it, before any layer
  if (e.key === "Escape" && $("toast").contains(/** @type {Node} */ (e.target))) return hideToast();
  if (!windowName && popKey(e)) return;
  if (e.key === "Escape" && !sheet.hidden) {
    setSheet(false);
    $("pill").focus();
    return;
  }
  if (e.key === "Escape" && !windowName && closeBackstage()) return;
  // the sidebar takes keys only while its icon bar or grip has the focus, so it goes before the
  // view, whose arrows and Home/End would otherwise step the view instead
  if (!windowName && sidebarKey(e)) return;
  if (viewKey(e)) return;
  if (!windowName && hostKey(e)) return;
  if (inField(e)) {
    if (e.key === "Escape" && !(/** @type {Element} */ (e.target).closest(".xterm")))
      e.target.blur();
    return;
  }
  if (windowName || e.metaKey || e.ctrlKey || e.altKey) return;
  if (e.key === "t") term.toggle();
  // the host's focus mode: its chrome hidden (the ribbon shows on hover), the home view alone
  else if (e.key === "c") document.body.classList.toggle("chrome-off");
}
addEventListener("keydown", route);
