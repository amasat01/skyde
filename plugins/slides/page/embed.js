// {embed} items: a plugin's presented view on a slide (docs/PLUGINS.md, docs/FORMATS.md). The live
// slot mounts the view when it is first shown on the stage, pauses it while the slot is off screen
// and opens the view's own tab on a double-click. Static copies (thumbnails, the presenter window,
// share, export pages) hold the view's still picture instead, drawn off screen; `stillsReady()`
// waits for those pictures, and `still(item)` answers one for the .pptx export. Generic over the
// plugin contract: it names no plugin. Called from slides.js (fill, fillStatic) and export.js.
import { itemId, place } from "./deck.js";
import { setAttrs } from "./edit.js";
import { host } from "./host.js";
import { D } from "./deckstate.js";

let app; // hooks from index.js: {edit(fn)}
/** Receive the app hooks from main.js: `edit(fn)` applies a deck text edit as one undo step. */
export const init = (a) => {
  app = a;
};

const FRAMES_BEFORE_STILL = 2; // paints a freshly mounted view gets before it is asked for a still
const last = new Map(); // item spec -> its newest still (data URL), shown while a new one is drawn
const pending = new Set(); // stills being drawn

/** The view item `it` shows: {plugin, view, target, params, state}; throws naming a bad option. */
function specOf(it) {
  const json = (name) => {
    try {
      return it.opts[name] ? JSON.parse(it.opts[name]) : undefined;
    } catch (e) {
      throw new Error(`{embed}: :${name}: is not JSON (${e.message})`, { cause: e });
    }
  };
  for (const name of ["plugin", "view"])
    if (!it.opts[name]) throw new Error(`{embed}: the item needs :${name}:`);
  return {
    plugin: it.opts.plugin,
    view: it.opts.view,
    target: it.for,
    params: json("params"),
    state: json("state"),
  };
}

/** Show `error` in place of the view. */
const showError = (box, error) => {
  box.textContent = error.message;
  box.classList.add("embed-error");
};

/**
 * The live views on the page by what they show (item id, plugin, view, target, params), each as
 * `{box, slot, mounted, item, shown}`: `shown` is the `:state:` text the view has (mounted with
 * it or written back by it), `slot` the slot that holds `box` now.
 */
const live = new Map();

/** The key of the live view of item `it` with spec `spec`: everything it shows but its state. */
const liveKey = (it, { plugin, view, target, params }) =>
  JSON.stringify([itemId(it), plugin, view, target, params]);

/**
 * Fill the live `slot` of item `it`: the view is mounted the first time the slot is shown on the
 * stage, paused while it is not, resumed when it is again, and closed when the slot leaves the
 * page. A rebuilt slide whose item asks for what the live view already shows (its own `:state:`
 * write-back, or an edit elsewhere on the slide) gets the live box moved in: no second mount.
 */
export function fill(slot, it) {
  let spec;
  try {
    spec = specOf(it);
  } catch (e) {
    return showError(host.ui.el("div", "embed", "", slot), e);
  }
  const key = liveKey(it, spec),
    kept = live.get(key),
    // the stage drops the replaced slide before it fills the new one, so a live box whose slot
    // has left the page is taken over; a second copy of the item on the page mounts its own
    entry =
      kept && !kept.slot.isConnected && kept.shown === (it.opts.state ?? null)
        ? kept
        : { box: host.ui.el("div", "embed"), mounted: null, shown: it.opts.state ?? null };
  Object.assign(entry, { slot, item: it });
  live.set(key, entry);
  slot.append(entry.box);
  slot.addEventListener("dblclick", () => {
    if (host.documents.claimedBy(spec.target))
      host.views.open(spec.target).catch((e) => showError(entry.box, e));
  });
  // a declared interaction changed the view's state: write it into the item's `:state:`
  const saveState = (state) => {
    const text = state === undefined ? null : JSON.stringify(state);
    if (text === null || text === entry.item.opts.state) return;
    entry.shown = text;
    app.edit((deck) => setAttrs(deck, D.cur, itemId(entry.item), { state: text }));
  };
  const watcher = new IntersectionObserver((records) => {
    const shown = records.at(-1).isIntersecting && slot.closest("#stage") !== null;
    if (!slot.isConnected) {
      watcher.disconnect();
      if (entry.slot !== slot) return; // a rebuilt slide took the live view over
      if (live.get(key) === entry) live.delete(key);
      entry.mounted?.then((view) => view?.close());
    } else if (!entry.mounted) {
      if (shown)
        entry.mounted = host.views
          .embed(spec, entry.box, saveState)
          .catch((e) => showError(entry.box, e));
    } else entry.mounted.then((view) => (shown ? view?.resume() : view?.pause()));
  });
  watcher.observe(slot);
}

/** The pixel size of the slot of `it` on the stage (the stage's own size when it is not placed). */
function sizeOf(it) {
  const { w, h } = D.stageSize,
    r = place(it);
  return { w: Math.round(r?.w ? (w * r.w) / 100 : w), h: Math.round(r?.h ? (h * r.h) / 100 : h) };
}

const frames = (n) =>
  new Promise((done) => requestAnimationFrame(n > 1 ? () => frames(n - 1).then(done) : done));

const dataUrl = (blob) =>
  new Promise((done, fail) => {
    const reader = Object.assign(new FileReader(), {
      onload: () => done(reader.result),
      onerror: () => fail(reader.error),
    });
    reader.readAsDataURL(blob);
  });

/**
 * The still picture of the view item `it` shows, as a PNG data URL: the view is mounted in an off
 * screen box of the slot's size, asked for `still()` and closed again. Rejects when the view
 * cannot be mounted or has no `still`.
 */
export async function still(it) {
  const spec = specOf(it),
    { w, h } = sizeOf(it),
    box = host.ui.el("div", "embed-offscreen", "", document.body);
  Object.assign(box.style, { width: `${w}px`, height: `${h}px` });
  try {
    const view = await host.views.embed(spec, box);
    try {
      await frames(FRAMES_BEFORE_STILL);
      await view.settled();
      const blob = await view.still();
      if (!blob) throw new Error(`plugin ${spec.plugin}: view ${spec.view} has no still picture`);
      return await dataUrl(blob);
    } finally {
      view.close();
    }
  } finally {
    box.remove();
  }
}

/**
 * Fill a static copy of a slide: an <img> that shows the newest known still at once and the fresh
 * one when it is drawn. Nothing is drawn for an item that cannot be (the <img> is removed).
 */
export function fillStatic(slot, it) {
  const img = host.ui.el("img", "embed-still", "", slot);
  img.alt = "Embedded view";
  let key;
  try {
    key = JSON.stringify(specOf(it));
  } catch {
    return img.remove();
  }
  if (last.has(key)) img.src = last.get(key);
  const job = still(it).then(
    (url) => {
      last.set(key, url);
      img.src = url;
    },
    (e) => {
      console.error(e);
      if (!last.has(key)) img.remove();
    },
  );
  pending.add(job);
  job.finally(() => pending.delete(job));
}

/** Resolves when every still being drawn for a static copy is in place. */
export const stillsReady = () => Promise.all([...pending]);
