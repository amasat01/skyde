// The deck page-side: the deck is a document of the shared store (host.documents), read and saved
// through the slides service (the codec's transport), and this module builds the slides from its
// text. The document owns the undo history, the save with its version, the conflict with the file
// on disk and the autosave timer; this module owns what is specific to a deck: include expansion,
// the slides and cells built from the text (deckstate.js), the theme, the outputs sidecar and the
// "changed on disk" bar. The deck TEXT is the single source of truth: every change is a text ->
// text function (edit.js) run through edit(), and the slides and cells are rebuilt from the
// document's text by apply(). Imported by index.js, deckkeys.js, nav.js, editor.js and
// deckrun.js. Reads/writes D.deck, D.readOnly, D.stageSize, D.themeError/themeGen, D.cockpit.
// Import cycles: deckdoc <-> nav (nav calls undo()/redo(), deckdoc calls show()/fit()) and
// deckdoc <-> deckrun (deckdoc calls run(), deckrun calls setControl()). Safe at load time: every
// cross-use is inside a function body, never at top level, so live bindings are filled before any
// call. The cycle stays because no fact is shared between them, only calls: navigation runs cells
// (nav -> deckrun) and a kernel or remote event navigates (deckrun -> nav), and loading or editing
// the deck re-renders the slides (deckdoc -> nav) which in turn rewrite the deck text
// (nav -> deckdoc).
import { host } from "./host.js";
import { carryTemplate, ensureIds } from "./edit.js";
import { parse, parseAttrs, sectionsOf, serialise } from "./deck.js";
import { collapse, expand, fetchAll } from "./include.js";
import { setDeckMermaid } from "./rich.js";
import { qrFromDeck, slideTitle, buildSlide } from "./slides.js";
import { reportTemplate } from "./templateedit.js";
import { applyTheme, restyle, templateMode, themeCheck, themeFor, trustedTheme } from "./theme.js";
import { initPresenter } from "./presenter.js";
import { ambient } from "./qrstyle.js";
import { fit, show, slideFromHash } from "./nav.js";
import { run, runWait } from "./deckrun.js";
import { $, BLANK, blocks, cells, D, slides, stage, presenter, root } from "./deckstate.js";
import { askText } from "./insert.js";

// The deck's kernel media: each media slot is the host's media item; the outputs sidecar keeps the
// file each glob showed under `media:<glob>`, so that a deck opened offline still shows it.
const MEDIA_KEY = "media:";
// The sidecar key of the media cut-off Clear all keeps: the newest media mtime (seconds, the
// host's clock) it emptied, or "pending" until the host has listed its files. Files at or below it
// stay hidden when the deck is opened again.
const CLEARED_KEY = "media-cleared-through";
/** glob -> the host's media item showing it (its `file()` is what the sidecar keeps). */
const mediaShown = new Map();
/** glob -> the files the sidecar kept for it, read when the deck is built. */
let savedMedia = {};

/** Show the newest kernel media file matching `glob` in `slot`, else the file the sidecar kept. */
export function mountMedia(slot, glob) {
  const saved = savedMedia[glob] ?? [];
  mediaShown.set(glob, host.outputs.mount(slot, { kind: "media", glob, saved }));
}

/** The file a media slot of `glob` shows, `{kind, name, url}` or null, for exports to draw. */
export const mediaFor = (glob) => host.outputs.mediaShown(glob, savedMedia[glob] ?? []);

/** Empty every media slot and keep the cut-off for the next save (Clear all outputs). */
export function clearMedia() {
  host.outputs.clearMedia();
}

/**
 * The sidecar entries of the deck's media: `media:<glob>` -> [the file that glob shows], and the
 * Clear all cut-off when there is one.
 */
const persistMedia = () => {
  const through = host.outputs.mediaClearedThrough();
  return Object.fromEntries([
    ...[...mediaShown]
      .map(([glob, item]) => [glob, item.file()])
      .filter(([, file]) => file)
      .map(([glob, file]) => [MEDIA_KEY + glob, [file]]),
    ...(through === null ? [] : [[CLEARED_KEY, through]]),
  ]);
};

/** The URL of the media file `path` (relative to the open deck's folder, not encoded). */
export const mediaUrl = (path) =>
  host.files.url(D.deckDir && D.deckDir !== "." ? `${D.deckDir}/${path}` : path);

const LOADING_DELAY_MS = 300,
  AUTOSAVE_MS = 2000;
// fetch an included file's text through the host (restricted there to the deck's folder)
const getInclude = async (f) => {
  return (await host.api("include", { path: D.deckPath, file: f })).text;
};

// --- the deck as a document

/** The open deck's document; null with no deck, after a failed load and in the presenter window. */
let doc = null;
let offDoc = []; // the listeners on `doc`
let appliedText = null; // the text the slides were last built from
let pushing = false; // a live text is being handed to the document: not a change to build from
let showAt; // the slide to show after the edit in progress (undefined: the current one)

/**
 * The open deck's document once the slides are built from it, else null: between opening the
 * document and building (a theme can take seconds) a reader of the slides would find none.
 */
export const deckDocument = () => (appliedText === null ? null : doc);

/**
 * How the slides service reads and saves a deck: the text with its outputs, theme answer and
 * warnings (kept as `doc.read`), and the text with the cells' last outputs. Included files are
 * fetched before the text is handed in, so building the slides never waits for them. The version
 * is the file's SHA-256, the hash the document keeps for its saves.
 */
const transport = {
  async read(path) {
    const answer = await host.api("deck", { path });
    await fetchAll(answer.text ?? "", incFiles, getInclude);
    return { ...answer, hash: answer.version };
  },
  async write(path, text) {
    const outputs = {
      ...Object.fromEntries(
        [...cells].filter(([, c]) => c.log.length).map(([id, c]) => [id, c.log]),
      ),
      ...persistMedia(),
    };
    try {
      const body = await host.api("save", { path, text, outputs, version: doc?.hash });
      return { hash: body.version };
    } catch (e) {
      if (e.status === 409) throw Object.assign(new Error("changed on disk"), { conflict: true });
      throw e;
    }
  },
};

// the document's text is the real deck text: no parsing beyond keeping it in `value.text`
const codec = { parse: (text) => ({ text }), serialise: (value) => value.text, transport };

// --- slides from the deck text

/**
 * Files pulled in by {include} slides, name -> text (fetched at load); read by include.js
 * expand.
 */
export const incFiles = {}; // included files by name (fetched at load)
/**
 * Parse deck text as the page shows it: include placeholders are replaced by the included slides
 * (flagged `.inc`), `regions` maps back. An empty deck becomes one blank slide.
 */
export const parseDeck = (text) => {
  // the deck as shown: include placeholders replaced by their slides (flagged .inc); d.regions maps
  // back
  const x = expand(text, incFiles, $("file").textContent),
    d = parse(x.text);
  if (!d.slides.length) return Object.assign(parse(BLANK), { regions: [] });
  d.regions = x.regions;
  d.slides.forEach((sl) => {
    sl.inc = x.regions.find((r) => sl.span.h >= r.s && sl.span.e <= r.e)?.file;
  });
  return d;
};

/**
 * Slide titles with `.sections` and `.slides` attached (the summary slide's tiles and the docs
 * layout read them).
 */
export const titlesOf = (ss) =>
  // the summary slide's tiles read the sections and slides from here
  Object.assign(ss.map(slideTitle), { sections: sectionsOf(ss), slides: ss });
// The key that says whether a slide must be rebuilt: its own source plus everything else that
// changes how it renders (all slide titles for the docs layout, section tiles for the summary
// slide, theme generation, mermaid defaults).
function slideSignature(next, titles, s) {
  const parts = [
    next.text.slice(s.span.h, s.span.e),
    titles.join("\0"),
    JSON.stringify(titles.sections),
  ];
  if (s.meta.summary)
    parts.push(
      titles.sections
        .map((x) => next.text.slice(next.slides[x.i].span.h, next.slides[x.i].span.e))
        .join("\0"),
    );
  else parts.push("");
  // the deck-level keys a slide draws from: its masters (footer, logo, ...) and its layout's
  // template edit
  parts.push(
    String(D.themeGen),
    next.meta.mermaid || "",
    JSON.stringify([s.master, s.template, s.style]),
    String(editingTemplate()),
  );
  return parts.join("\0");
}
// whether Edit template is on: the slides are then built showing the template layer
const editingTemplate = () => root.classList.contains("tpl-editing");
/** Build the slides again (Edit template entered or left changes how they are drawn). */
export const redraw = () => apply(bake());
/** The deck's `panel: opacity=95 radius=22 soft=28` key as an object of numbers. */
export const panelOf = (deck) =>
  Object.fromEntries(
    Object.entries(parseAttrs(deck?.meta.panel))
      .map(([k, v]) => [k, Number(v)])
      .filter(([, v]) => Number.isFinite(v)),
  );
// a deck with a `gauges` rectangle opens with the gauges on; the G key still toggles them
let overlayDefaulted = false;
const PANEL_KEYS = ["opacity", "radius", "soft"];
let panelSeen = "";
/**
 * Put the deck's panel numbers on the root as `--deck-panel-*` (they win over the template's
 * `--panel-*` in the CSS and here) and tell the kernel when they changed.
 */
function applyPanel(deck) {
  const own = panelOf(deck);
  for (const k of PANEL_KEYS)
    if (own[k] === undefined) root.style.removeProperty(`--deck-panel-${k}`);
    else root.style.setProperty(`--deck-panel-${k}`, String(own[k]));
  if (JSON.stringify(own) !== panelSeen) {
    panelSeen = JSON.stringify(own);
    host.kernel.refreshPlots(); // the kernel draws its pictures with these numbers
  }
}
/** The panel numbers in force on the stage: the deck's, else the template's, else missing. */
export function panelNow() {
  const style = getComputedStyle(stage);
  const num = (k) =>
    Number.parseFloat(
      style.getPropertyValue(`--deck-panel-${k}`) || style.getPropertyValue(`--panel-${k}`),
    );
  return Object.fromEntries(
    PANEL_KEYS.map((k) => [k, num(k)]).filter(([, v]) => Number.isFinite(v)),
  );
}
// Adopt a parsed deck: create the cells it adds, drop the ones it lost, rebuild only the slides
// whose signature changed (slides with blocks always, since blocks share nodes by id).
function sync(next) {
  const old = slides.slice(),
    n = next.slides.length,
    titles = titlesOf(next.slides),
    ids = new Set(next.cells.map((c) => c.id));
  D.deck = next;
  blocks.clear();
  setDeckMermaid(next.meta.mermaid);
  applyPanel(next);
  if (next.meta.gauges && !overlayDefaulted) D.overlay = overlayDefaulted = true;
  D.cellStyle = D.deck.meta.cells === "editor" ? "editor" : "exhibit";
  for (const c of next.cells)
    if (!cells.has(c.id)) {
      const k = host.outputs.cell({
        id: c.id,
        lang: c.lang,
        onRun: run,
        onStop: () => host.kernel.interrupt(D.deck.cells.find((x) => x.id === c.id)?.lang),
      });
      k.code = c.code;
      cells.set(c.id, k);
    }
  for (const id of [...cells.keys()]) if (!ids.has(id)) cells.delete(id);
  for (const c of next.cells) cells.get(c.id)?.setLang(c.lang);
  slides.splice(
    0,
    old.length,
    ...next.slides.map((s, i) => {
      const src = slideSignature(next, titles, s);
      return old.length === n && old[i].src === src && !old[i].blocks
        ? old[i]
        : { ...buildSlide(s, i, n, { blocks, titles, template: editingTemplate() }), src };
    }),
  ); // titles: the docs layout lists them
}

// first build after a load: the presenter window gets a static cockpit, the main window real slides
// plus the restored cell outputs
function buildDeck(text, outputs) {
  D.deck = parseDeck(text);
  appliedText = text;
  if (presenter) {
    const codes = new Map();
    for (const c of D.deck.cells) if (!codes.has(c.id)) codes.set(c.id, c.code);
    D.cockpit = initPresenter(codes);
    // the presenter window draws its QR in the same resolved style
    Object.assign(ambient, qrFromDeck(D.deck));
    D.cockpit.state(...host.kernel.look(host.kernel.state()));
    // a state or metrics event can arrive before the deck: replay it
    if (D.metrics) D.cockpit.metrics(D.metrics);
    slides.push(...D.deck.slides);
    return;
  }
  savedMedia = Object.fromEntries(
    Object.entries(outputs || {})
      .filter(([key]) => key.startsWith(MEDIA_KEY))
      .map(([key, files]) => [key.slice(MEDIA_KEY.length), files]),
  );
  host.outputs.clearMedia(outputs?.[CLEARED_KEY] ?? null);
  sync(D.deck);
  for (const [id, events] of Object.entries(outputs || {}))
    if (cells.has(id) && events.length) cells.get(id).restore(events);
}

/**
 * The real deck text: live code of the deck's own cells written back into the source, included
 * regions folded back to their fences.
 */
export const bake = () => {
  // the real deck text: live code of the deck's own cells, included regions back to their fences
  const own = new Set(D.deck.slides.filter((s) => !s.inc).flatMap((s) => s.cells.map((c) => c.id)));
  return (
    collapse(
      serialise(
        D.deck,
        Object.fromEntries([...cells].filter(([id]) => own.has(id)).map(([id, c]) => [id, c.code])),
      ),
      D.deck.regions,
    ).text ?? D.deck.text
  );
};
// what decides which theme is built (the deck's theme keys and the mode it is built in, the app's
// when the deck sets none); a change means the theme must be reloaded
const themeKey = (m) => [m.template, templateMode(m), m.template_python].join("\0");
// the theme key the theme on the stage was built for
let builtKey = null;
// the app's mode changed: a deck that leaves the mode to the app gets its template in the new one
document.addEventListener("skyde-appearance", () => {
  if (D.deck?.meta.template && builtKey !== null && builtKey !== themeKey(D.deck.meta))
    retheme(D.deck.meta);
});

/**
 * Record theme reply `r`'s error for the Prepare check and name it. A template that could not be
 * built leaves the slides in the default look, so the message stays until closed and offers to
 * build it again; a template the user did not trust is said in passing (trustedTheme asked).
 */
function reportThemeError(r) {
  D.themeError = r.theme_error || null;
  if (!r.theme_error) return;
  if (r.theme_untrusted) return host.toast(`theme: ${r.theme_error}`);
  host.toast(`The template could not be applied: ${r.theme_error}`, {
    level: "error",
    label: "Try again",
    run: () => {
      host.toast("Trying the template again…");
      retheme(D.deck.meta);
    },
  });
}
/** Build and apply the deck's template again: what choosing the template it already has asks. */
export const reapplyTemplate = () => retheme(D.deck.meta);
/**
 * Design > Rebuild template: build the deck's web theme afresh from its site or folder, ignoring
 * the cached copy. A build that fails leaves the theme on the stage as it is and says why.
 */
export const rebuildTemplate = () =>
  D.deck.meta.template
    ? retheme(D.deck.meta, true)
    : host.toast("The deck has no template to rebuild");
/**
 * A web template that was just applied from the cache (the theme reply's `cached`) may be out of
 * date: in the background, ask whether its site changed, and apply the rebuilt theme when it did.
 * It never holds up the deck's first draw; a site that cannot be reached, or a deck whose theme
 * keys changed meanwhile, leaves the theme as it is.
 */
async function checkFresh(m) {
  const key = themeKey(m);
  try {
    const r = await themeCheck(m, D.deckPath);
    if (r.offline) console.info(`template check: ${r.offline}`);
    if (!r.changed || builtKey !== key) return;
    D.stageSize = applyTheme(r.theme, D.deck.meta.theme).stage;
    fit();
    D.themeGen++;
    apply(bake());
    host.toast(`Template updated from ${new URL(m.template).host}`);
  } catch (err) {
    console.warn(`template check: ${err.message}`);
  }
}
// an in-place reload, undo or redo changed the theme keys: load and apply the theme as load() does
async function retheme(m, rebuild = false) {
  builtKey = themeKey(m);
  try {
    const r = await trustedTheme(await themeFor(m, D.deckPath, rebuild), m, D.deckPath, rebuild);
    if (rebuild && r.theme_error) {
      return host.toast(
        `The template could not be rebuilt, the current one stays: ${r.theme_error}`,
        {
          level: "error",
        },
      );
    }
    D.stageSize = applyTheme(r.theme || null, m.theme).stage;
    fit();
    reportThemeError(r);
    D.themeGen++;
    apply(bake());
    if (r.cached) checkFresh(m);
  } catch (err) {
    host.toast(`theme: ${err.message}`, { level: "error" });
  }
}
// make `text` the deck: re-sync, reload the theme if its keys changed (only apply the deck's
// `theme:` overrides again if just those did, the service has nothing to rebuild then), push cell
// code the text changed, show slide `go` (no animation)
function apply(text, go = D.cur) {
  appliedText = text;
  const was = D.deck && themeKey(D.deck.meta),
    next = parseDeck(text),
    rebuild = was != null && was !== themeKey(next.meta);
  if (D.deck && !rebuild && D.deck.meta.theme !== next.meta.theme) {
    restyle(next.meta.theme);
    D.themeGen++; // the slides are built with the overrides: rebuild them
  }
  sync(next);
  if (rebuild) retheme(D.deck.meta);
  for (const c of D.deck.cells) {
    const k = cells.get(c.id);
    if (k && k.code !== c.code) k.code = c.code;
  } // undo/redo and reloads bring cell code back too
  show(go, false, true);
}

// the document changed (an edit, undo, a save, a change of the file on disk): show its state, and
// build the slides when its text is not the one they were built from
function onChange() {
  $("dirty").hidden = !doc.dirty;
  $("chg").hidden = !doc.conflict;
  if (!pushing && doc.text !== appliedText) apply(doc.text, showAt ?? D.cur);
}

/**
 * Hand the document the deck text as it is now, with the live code of the cells written into it
 * (typing in a cell changes the cell, not the document). Call after anything that may change the
 * deck; it updates the unsaved indicator and the autosave timer through the document.
 */
export function markDirty() {
  // `appliedText` is null from `release` until the slides are built from the new document: in
  // that gap `D.deck` is still the previous deck, and its text must not reach the new document
  if (!doc || D.readOnly || appliedText === null) return;
  const text = bake();
  if (text === doc.text) return;
  pushing = true;
  try {
    doc.setText(text);
  } finally {
    pushing = false;
  }
}

// why an edit or a save is refused: the deck failed to load, or this window does not edit (the
// presenter's)
const LOAD_FAILED = "Read-only: the deck couldn't be loaded. Reload to try again.";
const NOT_HERE = "This window shows the deck; edit it in the editor.";

/**
 * Apply a text -> text edit (from edit.js) to the deck: the one entry point for every change, so
 * undo/redo and autosave see it. @param {(text: string) => string} fn receives the shown text
 * (include placeholders expanded, so slide numbers match the screen) @param {boolean|null} [ids]
 * name anonymous cells/blocks first (slide moves and deletions would renumber them) @param {number}
 * [go] slide to show afterwards (default: the current one) @param {string} [merge] edits with the
 * same key in a row share one undo step (typing, dragging); a different key or null starts a new
 * step @param {boolean} [raw] fn works on the real text, not the shown one (reload of the file
 * itself) A refused edit (read-only deck, `fn` throwing, an edit inside an included file) shows its
 * reason as a toast and returns it as a string; otherwise returns undefined. An unchanged text is a
 * no-op. Clears the redo history.
 */
export function edit(fn, ids, go, merge, raw) {
  // one reason, two readers: the toast and the caller's return value
  function refuse(reason) {
    host.toast(reason);
    return reason;
  }
  if (D.readOnly) return refuse(LOAD_FAILED);
  if (!doc) return refuse(NOT_HERE);
  markDirty();
  const base = doc.text;
  let next,
    // fn sees the shown text (slide numbers as on screen)
    shown = raw ? base : expand(base, incFiles, $("file").textContent).text;
  try {
    next = fn(ids ? ensureIds(shown) : shown);
  } catch (err) {
    return refuse(err.message);
  }
  if (!raw && D.deck.regions.length) {
    const c = collapse(next, expand(base, incFiles, $("file").textContent).regions);
    if (c.bad) return refuse(`edit this slide in ${c.bad}`);
    next = c.text;
  }
  if (next === base) return;
  showAt = go;
  try {
    doc.edit((draft) => void (draft.text = next), "", merge);
  } finally {
    showAt = undefined;
  }
}

// Edit template's own undo history: while the mode is on, `floor` is the document's mark at its
// start, and undo reaches back no further than it.
let floor = null;
/** Start Edit template's undo history: undo reaches back no further than now. */
export function beginTemplateHistory() {
  floor = doc?.mark() ?? null;
}
/**
 * Close Edit template's undo history, so that undo outside the mode never takes back what the mode
 * wrote. The older steps are snapshots from before it; they get the mode's keys, so that undoing
 * them keeps those too.
 */
export function endTemplateHistory() {
  if (floor) doc?.forgetSince(floor, carryTemplate);
  floor = null;
}

/** Take back the last edit; the slides are rebuilt from the text it brings back. */
export function undo() {
  markDirty();
  doc?.undo(floor ?? undefined);
}

/** Redo the last undone edit. */
export function redo() {
  markDirty();
  doc?.redo();
}

// The socket opens while the first deck request is still out; the editor waits for the first deck.
let deckBuilt;
/** Resolves once the first deck (or its placeholder) is built and `D.deckPath` is known. */
export const firstDeck = new Promise((resolve) => (deckBuilt = resolve));

/** Close the open deck's document and stop listening to it. */
function release() {
  offDoc.forEach((stop) => stop());
  offDoc = [];
  doc?.close();
  doc = null;
  appliedText = null;
}

/**
 * Load the deck: open its document, then build the theme (maybe after a trust question), the
 * slides and the saved outputs. On failure shows a read-only placeholder deck.
 */
export async function load() {
  $("autosave").setAttribute("aria-pressed", String(autoOn())); // the choice this browser keeps
  let r;
  const wait = setTimeout(() => {
    $("loading").textContent = "Loading deck…"; // the theme build writes its own line there
    $("loading").hidden = false;
    // a web theme's first import can take seconds: show the spinner only if it is slow
  }, LOADING_DELAY_MS);
  try {
    release();
    const open = await host.workspace();
    // the deck is the first open document of the slides plugin's kind, whatever opens before it
    D.deckPath = open.open.find((path) => host.documents.kindOf(path) === "deck") ?? null;
    D.workspace = open.workspace;
    // no deck open: an untitled one, editable, whose first save asks where it goes
    if (!D.deckPath && !presenter) {
      doc = host.documents.untitled("deck", BLANK, codec);
      r = { path: null, text: BLANK, outputs: {} };
    } else if (!D.deckPath) r = { path: null, text: null, outputs: {} };
    else if (presenter)
      r = await transport.read(D.deckPath); // the presenter never edits or saves
    else {
      doc = await host.documents.open(D.deckPath, codec, {
        autosave: autoOn() ? AUTOSAVE_MS : 0,
        postpone: typingNow,
      });
      r = { ...doc.read };
    }
    // the slides service builds the theme from the deck's theme keys; an untrusted one asks below
    if (r.frontmatter?.template) Object.assign(r, await themeFor(r.frontmatter, D.deckPath));
    builtKey = themeKey(r.frontmatter ?? {});
  } catch (err) {
    clearTimeout(wait);
    release();
    $("loading").hidden = true;
    D.readOnly = true;
    host.toast(`Couldn't load the deck: ${err.message}`, { level: "error" });
    buildDeck("# Couldn't load the deck\n\nReload the page to try again.\n", {});
    deckBuilt();
    return show(0, false);
  }
  clearTimeout(wait);
  $("loading").hidden = true;
  D.stageSize = applyTheme(r.theme || null, r.frontmatter?.theme).stage;
  fit();
  if (r.cached && !presenter) checkFresh(r.frontmatter);
  $("file").textContent = r.path || "";
  D.deckDir = r.dir || ".";
  if (r.warning) host.toast(r.warning);
  reportTemplate(r.frontmatter || {}, parseDeck(r.text ?? BLANK).slides);
  reportThemeError(r); // after the warning: one message shows at a time, and this one stays
  // the deck is shown with the default theme; ask whether to trust its template
  if (r.theme_untrusted) setTimeout(() => retheme(parseDeck(r.text ?? "").meta), 0);
  buildDeck(r.text ?? BLANK, r.outputs);
  if (doc) {
    offDoc = [
      doc.on("change", onChange),
      doc.on("conflict", onChange),
      doc.on("failure", () => host.toast(`Couldn't save: ${doc.failure}`)),
    ];
    onChange();
  }
  deckBuilt();
  show(slideFromHash(), false);
  host.kernel.refreshPlots();
  if (host.kernel.ready())
    host.outputs.applyControls(stage, (name, value) => setControl({ name, value, runs: [] }));
}

let controlRun = 0; // a newer control change ends the run chain of an older one

/**
 * A {control}'s change: set its kernel variable, then run its dependent cells one after another,
 * stopping at the first failure. The presenter window leaves the kernel to the main window.
 */
export function setControl({ name, value, runs }) {
  if (presenter) return;
  const chain = ++controlRun;
  host.kernel.setVar(name, value);
  (async () => {
    for (const id of runs)
      if (chain === controlRun && cells.has(id) && (await runWait(id)) !== "ok") break;
  })();
}

/**
 * The first save of an untitled deck: ask where it goes (Finder's save panel in the app window, a
 * typed path in a browser tab), write it there and open it; the host's change of the open folder
 * then reloads the page on that file. Resolves true when saved.
 */
async function saveFirst() {
  markDirty();
  const chosen = host.files.pick
    ? await host.files.pick({
        kind: "save",
        title: "Save the deck",
        name: "Untitled.md",
        extensions: ["md"],
      })
    : await askText(
        "Save the deck as: a file path (a name alone saves in the open folder)",
        "Untitled.md",
      );
  if (!chosen) return false;
  const path = chosen.endsWith(".md") ? chosen : `${chosen}.md`;
  try {
    await host.workspace.open(path, { text: doc.text });
  } catch (err) {
    host.toast(`Couldn't save: ${err.message}`, { level: "error" });
    return false;
  }
  host.toast("Saved");
  return true;
}

/**
 * Save the deck text and the cells' last outputs; an untitled deck asks where first. Saves run
 * one after another (manual and autosave alike). Resolves true on success; `quiet` suppresses
 * the toast (autosave).
 */
export async function save(quiet) {
  if (D.readOnly) return host.toast(LOAD_FAILED);
  if (!doc) return host.toast(NOT_HERE);
  if (doc.untitled) return saveFirst();
  markDirty();
  try {
    await doc.save(true); // outputs are saved even when the text did not change
  } catch (err) {
    if (err.conflict)
      return host.toast("The deck changed on disk. Reload to get the latest version.");
    return host.toast(`Couldn't save: ${err.message}`, { level: "error" });
  }
  if (!quiet) host.toast("Saved");
  return true;
}

// --- co-working: the deck file changed under us (a script, an assistant, another editor). A clean
// document takes the new text silently (the document makes it one undo step); with unsaved edits
// the bar offers the choice.

$("chg-take").onclick = () =>
  doc.reload().catch((err) => host.toast(`Couldn't reload: ${err.message}`, { level: "error" }));
$("chg-keep").onclick = () => {
  $("chg").hidden = true; // a refused overwrite shows the bar again through the document
  doc.overwrite();
};

// Autosave: the document saves itself 2 s after the last edit, unless the toggle is off.
const autoOn = () => host.store.get("autosave") !== "off";
// never mid-typing in an editor
const typingNow = () =>
  document.activeElement?.matches?.("textarea, input, [contenteditable]") &&
  Date.now() - D.typedAt < AUTOSAVE_MS;
$("autosave").onclick = () => {
  host.store.set("autosave", autoOn() ? "off" : "on");
  $("autosave").setAttribute("aria-pressed", String(autoOn()));
  doc?.setAutosave(autoOn() ? AUTOSAVE_MS : 0);
};
