// Draft recovery: while the deck has unsaved changes its text is kept in localStorage (key
// skyde.draft.<path>); on load a differing draft is offered back in a small bar. Started by
// index.js (initDraft) with accessors onto the deck; reads no S state itself.
const EVERY = 3000, // ms between draft snapshots
  key = (path) => `draft.${path}`;
// the stored draft {text, version, ts}, or null when absent or unreadable
const readDraft = (k) => {
  try {
    return JSON.parse(host.store.get(k));
  } catch {
    return null; // an empty or corrupt entry is no draft
  }
};

/**
 * Start draft keeping. `a`: text() current deck text, saved() last saved text ("" until loaded),
 * path(), version(), restore(text) applies a draft as an edit.
 */
export function initDraft(a) {
  const tick = () => {
    const k = key(a.path()),
      dirty = a.text() !== a.saved();
    if (dirty)
      host.store.set(k, JSON.stringify({ text: a.text(), version: a.version(), ts: Date.now() }));
    else host.store.remove(k);
  };
  const ready = setInterval(() => {
    // wait for the deck to load, then offer a draft that differs from the file
    if (!a.saved()) return;
    clearInterval(ready);
    const k = key(a.path()),
      d = readDraft(k);
    if (d && d.text !== a.saved())
      prompt(
        d,
        () => {
          host.store.remove(k);
          a.restore(d.text);
        },
        () => host.store.remove(k),
      );
    setInterval(tick, EVERY);
  }, 100);
}

// the Restore / Discard bar; `d` is the stored draft {text, version, ts}
function prompt(d, restore, discard) {
  const bar = document.createElement("div"),
    t = new Date(d.ts);
  bar.id = "draft";
  bar.setAttribute("role", "alertdialog");
  bar.innerHTML =
    `<span></span><button type="button" data-a="restore">Restore</button>` +
    `<button type="button" data-a="discard">Discard</button>`;
  const two = (n) => String(n).padStart(2, "0");
  const clock = `${two(t.getHours())}:${two(t.getMinutes())}`;
  bar.firstChild.textContent = `Restore unsaved changes from ${clock}?`;
  bar.onclick = (e) => {
    const a = /** @type {HTMLElement} */ (e.target).dataset?.a;
    if (!a) return;
    (a === "restore" ? restore : discard)();
    bar.remove();
  };
  document.body.append(bar);
  bar.querySelector("button").focus();
}
import { host } from "./host.js";
