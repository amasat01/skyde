// The deck's shared state: the one mutable object D, the deck's collections and its constants.
// Deck modules read and write D directly, so each field below says who owns it. The host's own
// state (connection, workspace, metrics) is the host's, asked through the host API (host.js).

/**
 * The deck's elements that are something richer than a plain HTMLElement, by id, so that
 * `$("prep").close()` type-checks where the element is looked up.
 * @typedef {{
 *   "ask-in": HTMLInputElement;
 *   "bg-file": HTMLInputElement;
 *   "bg-path": HTMLInputElement;
 *   "bg-size": HTMLSelectElement;
 *   "cm-new": HTMLInputElement;
 *   "file-in": HTMLInputElement;
 *   "find-q": HTMLInputElement;
 *   "find-r": HTMLInputElement;
 *   "fmt-font": HTMLSelectElement;
 *   "fmt-op": HTMLInputElement;
 *   "fmt-op-range": HTMLInputElement;
 *   "fmt-code-size": HTMLSelectElement;
 *   "fmt-gauges-size": HTMLInputElement;
 *   "fmt-gauges-style": HTMLSelectElement;
 *   "fmt-size": HTMLInputElement;
 *   "fmt-size-default": HTMLButtonElement;
 *   "fmt-w": HTMLSelectElement;
 *   "gr-ang": HTMLSelectElement;
 *   "lay": HTMLSelectElement;
 *   "new": HTMLSelectElement;
 *   "rb-zoom-out": HTMLButtonElement;
 *   "rb-zoom-in": HTMLButtonElement;
 *   "rb-zoom-fit": HTMLButtonElement;
 *   "new-go": HTMLButtonElement;
 *   "open-browse": HTMLButtonElement;
 *   "new-name": HTMLInputElement;
 *   "new-template": HTMLSelectElement;
 *   "new-template-other": HTMLInputElement;
 *   "pick": HTMLSelectElement;
 *   "pk-hex": HTMLInputElement;
 *   "prep": HTMLDialogElement;
 *   "prep-start": HTMLButtonElement;
 *   "rb-grid-pt": HTMLInputElement;
 *   "rb-size": HTMLSelectElement;
 *   "ask": HTMLDialogElement;
 *   "ask-x": HTMLButtonElement;
 *   "fmt-pos-x": HTMLInputElement;
 *   "fmt-pos-y": HTMLInputElement;
 *   "fmt-pos-w": HTMLInputElement;
 *   "fmt-pos-h": HTMLInputElement;
 *   "fmt-pos-r": HTMLInputElement;
 *   "notes-ed": HTMLTextAreaElement;
 * } & { [id: `fmt-pos-${string}`]: HTMLInputElement }} DeckElements
 */
/**
 * The deck's element with this id; its type follows DeckElements, HTMLElement otherwise.
 * @template {keyof DeckElements} Id
 * @overload
 * @param {Id} id
 * @returns {DeckElements[Id]}
 */
/**
 * @overload
 * @param {string} id
 * @returns {HTMLElement}
 */
/** @param {string} id */
export function $(id) {
  return document.getElementById(id);
}

/**
 * Move the deck's element `id` into `box`, a box the host gave the deck, unless it is there
 * already, and show it; answers the element.
 */
export function adopt(box, id) {
  const node = $(id);
  if (node.parentElement !== box) box.append(node);
  node.hidden = false;
  return node;
}

/** True in the presenter window (slides.presenter): deck modules skip editor and kernel work. */
export let presenter = false;
/**
 * The deck's root: the element that carries the deck's state classes (presenting, editing,
 * laser, ...; the deck CSS reads `.deck-root.<state>`) and holds what the deck lays over its
 * work area. The work area in the main window, the cockpit in the presenter window.
 * @type {HTMLElement}
 */
export let root = $("deck-root");

/** The stage's design size in px when the theme gives none; the theme's own size is D.stageSize. */
export const STAGE = { w: 1920, h: 1080 };
/** The slide's width in points: the 16:9 slide is PowerPoint's 960 x 540 pt. */
export const SLIDE_PT = 960;
/** Points per percent of the stage on each axis (the stage's own aspect decides the height). */
export const ptPerPct = () => ({
  x: SLIDE_PT / 100,
  y: (SLIDE_PT * D.stageSize.h) / D.stageSize.w / 100,
});
/** The deck shown when none could be loaded: one blank slide in the working-session cell style. */
export const BLANK = "---\ncells: editor\n---\n```{code-cell} python\n```\n";

/**
 * Shared collections. cells: cell id -> live cell (cell.js), kept across slide changes; blocks:
 * block id -> its DOM node (first definition wins); slides: the built slides [{el, gauges, blocks,
 * src}] in order.
 */
export const cells = new Map(),
  blocks = new Map(),
  slides = [];
/** The #stage element. */
export const stage = $("stage");
/** The host channel between the main and presenter windows: {slide, step, steps}; {nav} back. */
export let chan = null;

/** Say which window the page half runs in and open `chan` (the page half's start calls it). */
export function startWindow(host) {
  presenter = host.windowName === "slides.presenter";
  root = $(presenter ? "presenter" : "deck-root");
  root.classList.add("deck-root");
  chan = host.channel("deck");
}

/**
 * Ids of `:run: enter` cells already run in this show (cleared when the kernel restarts or the
 * show ends).
 */
export const enterCellsRun = new Set();

/**
 * The deck's mutable state. Fields (owner in brackets):
 *  deck parsed deck, deckPath the open deck relative to the workspace folder (null: none open),
 *  deckDir its folder, readOnly the deck failed to load, stageSize {w, h} px from the theme
 *  [deckdoc]; view the Edit-mode view of the stage: zoom (a scale, null = fit), x y (pan in px),
 *  scale and fit (the scale in use and the fitting one, written by nav.js fit), armed (Space held,
 *  so a drag pans) [editzoom]; cur current slide index (-1 before the first show), beat current
 *  step within it, stepsHere step count of the presented slide in the presenter window, navQ
 *  promise chain that serialises slide changes [nav]; overlay gauges overlay on [deckkeys];
 *  cellStyle "exhibit" | "editor" from the deck's `cells:` key, cockpit the presenter window's
 *  API (null in the main window), themeError last theme error for the Prepare check, themeGen
 *  bumped on a theme reload so slides rebuild, typedAt time of the last keystroke, workspace
 *  as host.workspace() last answered it [deckdoc]; ctlSent the controls' values went to
 *  this kernel, metrics the newest metrics event [deckrun]; selected id of the selected cell
 *  in command mode, lastKey / lastKeyAt for double-tap detection [deckkeys].
 */
export const D = {
  deck: undefined,
  deckPath: null,
  deckDir: ".",
  readOnly: false,
  stageSize: { ...STAGE },
  view: { zoom: null, x: 0, y: 0, scale: 1, fit: 1, armed: false },
  cur: -1,
  beat: 0,
  stepsHere: 0,
  navQ: Promise.resolve(),
  overlay: false,
  cellStyle: "exhibit",
  cockpit: null,
  themeError: null,
  themeGen: 0,
  typedAt: 0,
  workspace: null,
  ctlSent: false,
  metrics: null,
  selected: null,
  lastKey: "",
  lastKeyAt: 0,
};
