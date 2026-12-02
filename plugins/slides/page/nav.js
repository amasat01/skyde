// Slide navigation: steps (reveal beats), show() with view transitions, code morphs, fit-to-window,
// and autorun of `:run: enter` cells. Called from index.js, keys.js, present.js, deckdoc.js and
// deckrun.js. Owns D.cur (current slide index) and D.beat (current step), D.navQ (the promise queue
// that serialises navigation) and posts every change on deckstate.js `chan` for the presenter
// window. Import cycles: nav <-> deckdoc and nav <-> deckrun (see deckdoc.js header): all uses are
// inside functions. nav also imports editor.js and present.js, which do not import nav back.
import { host } from "./host.js";
import { parseAttrs } from "./deck.js";
import * as editor from "./editor.js";
import { morph } from "./morph.js";
import { applyStep, mount, stepCount } from "./slides.js";
import { syncPos } from "./present.js";
import { run } from "./deckrun.js";
import {
  $,
  blocks,
  cells,
  chan,
  D,
  enterCellsRun,
  slides,
  stage,
  presenter,
  root,
} from "./deckstate.js";

// --- slides

const PASTEBOARD_ZOOM = 1.5,
  // applyStep(el, ALL_STEPS) reveals every step: how a slide looks when not presenting
  ALL_STEPS = 1e9;
/** True while the show is running (body.presenting). */
export const presentingNow = () => root.classList.contains("presenting");
/** The position label: "3/12", plus " · beat/steps" when presenting a slide that has steps. */
export const posText = (n, steps) =>
  `${n + 1}/${slides.length}${presentingNow() && steps ? ` \u00b7 ${D.beat}/${steps}` : ""}`;
/**
 * Run the `:run: enter` cells of the slide on show (and, with `prerun: true`, of the next slide
 * once the kernel is idle).
 */
export function autorun() {
  if (presenter || !presentingNow() || !host.kernel.ready() || !D.deck) return;
  for (const i of D.deck.meta.prerun === "true" && host.kernel.state().kernel === "idle"
    ? [D.cur, D.cur + 1]
    : [D.cur])
    for (const c of D.deck.slides[i]?.cells || [])
      if (c.opts.run === "enter" && !enterCellsRun.has(c.id) && cells.has(c.id)) {
        enterCellsRun.add(c.id);
        run(cells.get(c.id));
      }
}
/**
 * Next/previous: a step of the slide first (presenting), then the slide; going back enters the
 * previous slide at its last step. Presses queue behind the running slide swap (show() sets `cur`
 * inside the view transition), so a fast clicker never reads a stale slide.
 */
export function nav(d) {
  enqueue(() => navNow(d));
}
/** Show slide `i` behind the running navigation (the queue of `nav`). */
export const enqueueShow = (i) => enqueue(() => show(i));
// run `task` after the queued navigations; a failure is shown as a toast and the queue goes on
function enqueue(task) {
  D.navQ = D.navQ
    .then(task)
    .catch((e) => host.toast(`Slide change failed: ${e.message}`, { level: "error" }));
}
// hidden slides (`hide: true`) are skipped by next/previous
// a backup slide: reachable by number, grid and search only
const hiddenAt = (i) => D.deck?.slides[i]?.meta?.hide === "true";
// one navigation press. Editing: plain slide change. Presenting: step first, then slide, skipping
// hidden slides.
function navNow(d) {
  if (!presentingNow()) return show(D.cur + d);
  const max = stepCount(slides[D.cur].el);
  if (d > 0 ? D.beat < max : D.beat > 0) return setStep(D.beat + d);
  let t = D.cur + d;
  while (hiddenAt(t)) t += d;
  if (t >= 0 && t < slides.length) return show(t, true, false, d > 0 ? 0 : stepCount(slides[t].el));
}
// move to step k of the current slide and broadcast it
function setStep(k) {
  D.beat = k;
  const steps = stepCount(slides[D.cur].el);
  applyStep(slides[D.cur].el, k, cells);
  $("pos").textContent = posText(D.cur, steps);
  syncPos();
  chan.postMessage({ slide: D.cur, step: D.beat, steps });
}
/** Presenting starts at step 0 of the current slide; leaving shows every item again. */
export function stepsOn(on) {
  if (presenter) return;
  D.beat = 0;
  enterCellsRun.clear();
  applyStep(slides[D.cur].el, on ? 0 : ALL_STEPS, cells);
  $("pos").textContent = posText(D.cur, stepCount(slides[D.cur].el));
  autorun();
}

/** The styles of the deck's `gauges` key: dials with sub-lines, a strip of dials, or numbers. */
const GAUGE_STYLES = ["full", "strip", "compact"];
/**
 * Where the gauges overlay goes for slide element `el`: inside the slide, at the rectangle of the
 * deck's `gauges: x y w h [style=full|strip|compact] [size=<px>]` key (percent of the slide, so it
 * scales with the stage), else the host's corner overlay.
 */
function overlayBox(el) {
  const [x, y, w, h] = String(D.deck?.meta.gauges ?? "")
    .split(/\s+/)
    .map(Number);
  if (![x, y, w, h].every(Number.isFinite)) return $("overlay");
  const own = parseAttrs(D.deck.meta.gauges);
  $("overlay").querySelector(".gauges")?.remove();
  const box =
    el.querySelector(".gauges-float") ??
    Object.assign(document.createElement("div"), { className: "gauges-float" });
  Object.assign(box.style, { left: `${x}%`, top: `${y}%`, width: `${w}%`, height: `${h}%` });
  box.dataset.style = GAUGE_STYLES.includes(own.style) ? own.style : "strip";
  if (Number.parseFloat(own.size) > 0) box.style.setProperty("--dial", `${own.size}px`);
  el.append(box);
  return box;
}

/**
 * Show slide `n` (clamped). Does nothing when it is already shown unless `force`.
 * @param {boolean} animated use the slide's transition (view transition API); false swaps at once
 * @param {number} to the step (beat) to enter at
 * Resolves when the DOM swap is done (a view transition's updateCallbackDone), else undefined.
 * The swap itself sets D.cur/D.beat, mounts the slide, updates the hash and tells the presenter
 * window.
 */
export function show(n, animated = true, force = false, to = 0) {
  if (!slides.length) return;
  n = Math.max(0, Math.min(slides.length - 1, n));
  if (n === D.cur && !force) return;
  const transition = presenter ? "" : D.deck?.slides[n]?.meta?.transition || "morph",
    root = document.documentElement;
  // transitions are a show effect: editing swaps slides at once, whatever the slide's transition
  if (transition === "none" || !presentingNow()) animated = false;
  if (animated && (transition === "fade" || transition === "push")) {
    // the CSS keys its view-transition animations off these attributes; they are removed when the
    // transition ends
    root.dataset.tr = transition;
    root.dataset.dir = n < D.cur ? "back" : "fwd";
  }
  const swap = () => {
    D.cur = n;
    D.beat = to;
    const steps = presenter ? D.stepsHere : stepCount(slides[n].el);
    if (D.cockpit) D.cockpit.render(slides, n, D.beat, steps);
    else {
      const s = slides[n];
      stage.replaceChildren(s.el);
      mount(s, cells, blocks, D.cellStyle);
      // a slide without a {gauges} item: the host's one gauges row sits in the overlay while it
      // is on, else it leaves the overlay
      if (!s.gauges && D.overlay) host.outputs.mount(overlayBox(s.el), { kind: "gauges" });
      else if (!s.gauges) {
        $("overlay").querySelector(".gauges")?.remove();
        s.el.querySelector(".gauges-float")?.remove();
      }
      applyStep(s.el, presentingNow() ? D.beat : ALL_STEPS, cells);
    }
    $("pos").textContent = $("pv-pos").textContent = posText(n, steps);
    history.replaceState(null, "", `#/${n + 1}`);
    syncPos();
    if (!presenter) editor.restore();
    chan.postMessage({ slide: n, step: D.beat, steps });
    autorun();
  };
  const old = D.cur;
  if (animated && !presenter && document.startViewTransition) {
    const viewTransition = document.startViewTransition(swap);
    // each promise rejects when the transition is skipped (e.g. a newer one starts); we only need
    // the side effects, so swallow it
    for (const p of ["ready", "finished", "updateCallbackDone"]) viewTransition[p].catch(() => {});
    viewTransition.finished.then(
      () => {
        delete root.dataset.tr;
        morphIn(old, n);
      },
      () => delete root.dataset.tr,
    );
    return viewTransition.updateCallbackDone;
  } else {
    swap();
    requestAnimationFrame(() => morphIn(old, n));
  }
}

/**
 * Entering slide n forwards from `old` while presenting, a cell with `:morph-from: <id>` of a
 * cell on `old` animates that cell's code into its own.
 */
function morphIn(old, n) {
  if (presenter || n <= old || !presentingNow() || !D.deck?.slides[old]) return;
  for (const c of D.deck.slides[n]?.cells || []) {
    const k = cells.get(c.id),
      src = cells.get(c.opts["morph-from"]);
    if (k && src && D.deck.slides[old].cells.some((x) => x.id === c.opts["morph-from"]))
      morph(k.el.querySelector(".editor"), src.code, k.code);
  }
}
/** The 0-based slide index in the URL hash (#/N is 1-based); 0 when absent. */
export const slideFromHash = () => (parseInt(location.hash.slice(2)) || 1) - 1;

/**
 * Scale the stage to the viewport (CSS transform; `--s` lets the ink layer follow). Called on
 * every resize, pane change and body class change. In Edit mode the stage fits inside the space
 * left by the ruler strips with its 1 px edge visible, unless the user zoomed (D.view.zoom), in
 * which case it is at that scale, panned by D.view.x and y within the stage's own extent;
 * presenting always fits.
 */
export function fit() {
  const v = $("viewport"),
    editing = !presenter && !presentingNow(),
    // the pasteboard (body.pb, set by the editor) keeps a 25 % margin around the stage: fit a 1.5x
    // larger area
    area = root.classList.contains("pb") && editing ? PASTEBOARD_ZOOM : 1,
    // the rulers (canvas.js) take a strip on the top and the left; the edge line needs 2 px
    ruler = $("ruler-left")?.offsetWidth ?? 0,
    edge = editing ? 2 : 0,
    room = { w: v.clientWidth - ruler - edge, h: v.clientHeight - ruler - edge },
    fitting = Math.min(room.w / (D.stageSize.w * area), room.h / (D.stageSize.h * area)),
    scale = editing && D.view.zoom ? D.view.zoom : fitting,
    // how far the stage may be panned: half of what sticks out of the room
    reach = (size, space) => Math.max(0, (size * scale - space) / 2),
    clamp = (pan, limit) => Math.max(-limit, Math.min(limit, pan));
  Object.assign(D.view, {
    scale,
    fit: fitting,
    x: editing ? clamp(D.view.x, reach(D.stageSize.w, room.w)) : 0,
    y: editing ? clamp(D.view.y, reach(D.stageSize.h, room.h)) : 0,
  });
  const pan = editing ? D.view : { x: 0, y: 0 };
  const shift = (v) => `calc(-50% + ${v}px)`;
  stage.style.transform = `translate(${shift(pan.x)},${shift(pan.y)}) scale(${scale})`;
  v.style.setProperty("--ruler", ruler + "px");
  v.style.setProperty("--s", scale); // on the viewport: the stage and the ink layer both inherit it
  document.dispatchEvent(new Event("skyde-fit")); // the canvas tools and the scrollbars follow
}
