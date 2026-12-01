// The Deck view's keys, offered by the key router (keys.js) while the Deck is the active view:
// Save, the slide editor, menus, zoom and the Format pane's grip, presenting and navigation, and
// the command mode of a selected code cell (Esc leaves the editor but keeps the cell selected;
// Enter edits it again; I,I interrupts; 0,0 restarts). Also opens the presenter window and toggles
// the gauges overlay. Wired by index.js. Reads/writes D.selected, D.lastKey/lastKeyAt
// (double-tap detection), D.overlay; D.cur and D.beat for the overlay redraw.
import { save } from "./deckdoc.js";
import { host } from "./host.js";
import * as editor from "./editor.js";
import { zoomKey, zoomKeyUp } from "./editzoom.js";
import { paneKey } from "./format.js";
import { nav, presentingNow, show } from "./nav.js";
import { menuKey, presentKey, showKeyDown, showKeyUp } from "./present.js";
import { magnified, zoomOff } from "./zoom.js";
import { cells, chan, D, slides, presenter } from "./deckstate.js";

const DOUBLE_TAP_MS = 800;
// true on the second press of `k` within DOUBLE_TAP_MS (so I,I and 0,0 are deliberate, not
// accidental)
function twice(k) {
  const now = performance.now(),
    doubleTap = D.lastKey === k && now - D.lastKeyAt < DOUBLE_TAP_MS;
  D.lastKey = doubleTap ? "" : k;
  D.lastKeyAt = now;
  return doubleTap;
}

// keys of command mode (a cell selected, no editor focused). True when the key was used.
function commandKey(k) {
  const el =
    D.selected && slides[D.cur].el.querySelector(`.cell[data-cell="${CSS.escape(D.selected)}"]`);
  if (!el) return false;
  if (k === "Enter") cells.get(D.selected).focus();
  else if (k === "i" || k === "I") {
    if (twice("i")) host.kernel.interrupt();
  } else if (k === "0") {
    if (twice("0")) host.kernel.restart();
  } else return false;
  return true;
}

/** Open the presenter window, the plugin window slides.presenter, on the current slide. */
export const openPresenter = () => host.windows.open("presenter", { slide: D.cur });
/**
 * Toggle the metrics gauges overlay (shown over every slide that has no {gauges} item of its
 * own) and redraw the current slide.
 */
export const toggleOverlay = () => {
  D.overlay = !D.overlay;
  show(D.cur, true, true, D.beat);
};

// while the editing stage is magnified (View > Magnify) editing input is suspended: Z or Esc
// returns, every other key does nothing
function magnifyKey(e) {
  if (!magnified()) return false;
  if (e.key === "Escape" || e.key.toLowerCase() === "z") zoomOff(null);
  e.preventDefault();
  return true;
}

// the Deck's keys; false hands the key on to the host's defaults (keys.js)
/** The Deck view's keys (see `Tab.keys` in views.js): true when the Deck took the key. */
export function deckKey(e) {
  if (!presenter) {
    showKeyDown(e);
    if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "s") {
      if (e.shiftKey) return false; // Save version is the host's
      e.preventDefault();
      save();
      return true;
    }
    if (!presentingNow() && magnifyKey(e)) return true;
    if (editor.editorKey(e) || menuKey(e) || zoomKey(e) || paneKey(e)) return true;
  }
  // the slide-search field and Ctrl+G
  if (!presenter && (e.target.id === "pj-in" || e.metaKey || e.ctrlKey) && presentKey(e))
    return true;
  if (host.ui.inField(e) || e.metaKey || e.ctrlKey || e.altKey) return false;
  if (!presenter && presentKey(e)) return true;
  const k = e.key;
  const dir = { ArrowRight: 1, " ": 1, PageDown: 1, ArrowLeft: -1, PageUp: -1 }[k];
  if (dir) {
    e.preventDefault();
    presenter ? chan.postMessage({ nav: dir }) : nav(dir); // the presenter window asks the main one
    return true;
  }
  const go = { Home: 0, End: slides.length - 1 }[k];
  if (go !== undefined) {
    e.preventDefault();
    show(go);
    return true;
  }
  if (presenter) return false;
  if (commandKey(k)) e.preventDefault();
  else if (k === "g") toggleOverlay();
  else if (k === "p") openPresenter();
  else return false;
  return true;
}

/** Wire the cell selection of command mode and the Deck's one keyup: a held Space, a show's Esc. */
export function initDeckKeys() {
  addEventListener("focusin", (e) => {
    const cell = /** @type {Element} */ (e.target).closest?.(".cell");
    if (!cell) return;
    document.querySelector(".cell.selected")?.classList.remove("selected");
    cell.classList.add("selected");
    D.selected = cell.dataset.cell;
  });
  addEventListener("keyup", (e) => {
    if (presenter) return;
    zoomKeyUp(e);
    showKeyUp(e);
  });
}
