// Zoom and pan of the slide in Edit mode: Cmd/Ctrl + = / - / 0; a pinch, a mouse notch or
// Cmd/Ctrl + scroll around the pointer; the View > Zoom control; trackpad scrolling, the
// scrollbars and Space + drag to pan. The state is D.view (see deckstate.js); nav.js `fit` applies
// it to the stage, and this module only changes it and asks for a refit with `skyde-zoom`. The zoom
// is remembered per deck in this browser.
// Presenting never uses it (zoom.js is the show's own zoom).
import { host } from "./host.js";
import { $, D, presenter, root } from "./deckstate.js";

/** The zoom steps of Cmd/Ctrl + and -, and of the View > Zoom buttons, in percent. */
export const STEPS = [25, 50, 75, 100, 150, 200, 300, 400];
const MIN_SCALE = 0.1,
  MAX_SCALE = 4;
const WHEEL_ZOOM = 0.005; // zoom factor per wheel pixel: a pinch sends many small deltas
const view = D.view;
let deckName = null, // the deck the remembered zoom was read for
  bars; // the scrollbars: {h, v} proxies whose scroll position is the pan

const inEdit = () => !presenter && !root.classList.contains("presenting");
const refit = () => document.dispatchEvent(new Event("skyde-zoom"));
// the centre of the space the stage fits in (the viewport without the ruler strips), in client px
function centre() {
  const r = $("viewport").getBoundingClientRect(),
    ruler = $("ruler-left")?.offsetWidth ?? 0;
  return { x: r.left + (r.width + ruler) / 2, y: r.top + (r.height + ruler) / 2 };
}

/**
 * Zoom to `scale` (clamped to 10 %..400 %), keeping the stage point under the client position
 * (cx, cy) where it is; `scale` null is Fit.
 */
export function zoomTo(scale, cx, cy) {
  if (scale == null) {
    Object.assign(view, { zoom: null, x: 0, y: 0 });
  } else {
    const next = Math.max(MIN_SCALE, Math.min(MAX_SCALE, scale)),
      o = centre(),
      k = next / view.scale,
      at = { x: cx ?? o.x, y: cy ?? o.y };
    view.x = at.x - o.x - (at.x - o.x - view.x) * k;
    view.y = at.y - o.y - (at.y - o.y - view.y) * k;
    view.zoom = next;
  }
  host.store.set(`zoom:${deckName}`, view.zoom ? String(view.zoom) : "");
  refit();
}
/**
 * The next step up (dir 1) or down (dir -1) from the scale in use, around the client position
 * (cx, cy), by default the space's centre.
 */
export function zoomStep(dir, cx, cy) {
  const pct = view.scale * 100,
    next = dir > 0 ? STEPS.find((s) => s > pct + 0.5) : STEPS.findLast((s) => s < pct - 0.5);
  if (next) zoomTo(next / 100, cx, cy);
}
/** Back to Fit. */
export const zoomFit = () => zoomTo(null);

// true when the stage sticks out of the space, so there is something to pan
const pannable = () => !!bars && (!bars.h.hidden || !bars.v.hidden);

/**
 * Edit-mode zoom keys of the key router: Cmd/Ctrl + = / + / - / 0 (the browser's own page zoom is
 * not triggered), and Space arming a pan while the stage is larger than the space. True when used.
 */
export function zoomKey(e) {
  if (!inEdit()) return false;
  if (e.metaKey || e.ctrlKey) {
    const step = { "=": 1, "+": 1, "-": -1 }[e.key];
    if (!step && e.key !== "0") return false;
    e.preventDefault();
    if (step) zoomStep(step);
    else zoomFit();
    return true;
  }
  // Space pans only where there is something to pan; otherwise it keeps its other use
  const typing = e.target.closest?.(".cm-editor, input, select, textarea, button, dialog");
  if (e.key !== " " || e.altKey || typing || !pannable()) return false;
  e.preventDefault();
  view.armed = true;
  root.classList.add("pan-ready");
  return true;
}
/** Space released: a drag no longer pans. */
export function zoomKeyUp(e) {
  if (e.key !== " ") return;
  view.armed = false;
  root.classList.remove("pan-ready");
}

// the zoom control of View > Zoom, and the scrollbars' sizes and positions after every refit
function sync() {
  const name = $("file").textContent;
  if (name !== deckName) {
    deckName = name;
    view.zoom = parseFloat(host.store.get(`zoom:${name}`)) || null;
    view.x = view.y = 0;
    return refit();
  }
  $("rb-zoom-val").textContent = Math.round(view.scale * 100) + "%";
  const v = $("viewport"),
    ruler = $("ruler-left")?.offsetWidth ?? 0,
    room = { h: v.clientWidth - ruler, v: v.clientHeight - ruler },
    extent = { h: D.stageSize.w * view.scale, v: D.stageSize.h * view.scale };
  for (const [axis, key, pan] of /** @type {[string, string, number][]} */ ([
    ["h", "scrollLeft", view.x],
    ["v", "scrollTop", view.y],
  ])) {
    const bar = bars[axis],
      sticks = inEdit() && extent[axis] > room[axis];
    bar.hidden = !sticks;
    if (!sticks) continue;
    // the scroll range is the stage's extent; scrolling right moves the stage left
    bar.firstChild.style[axis === "h" ? "width" : "height"] = extent[axis] + "px";
    bar[key] = (extent[axis] - room[axis]) / 2 - pan;
  }
}

// a scrollbar moved by the user: pan the stage to match
function scrolled(axis) {
  const v = $("viewport"),
    ruler = $("ruler-left")?.offsetWidth ?? 0,
    horizontal = axis === "h",
    extent = (horizontal ? D.stageSize.w : D.stageSize.h) * view.scale,
    room = (horizontal ? v.clientWidth : v.clientHeight) - ruler,
    pan = (extent - room) / 2 - bars[axis][horizontal ? "scrollLeft" : "scrollTop"];
  if (Math.abs(pan - view[horizontal ? "x" : "y"]) < 0.5) return;
  view[horizontal ? "x" : "y"] = pan;
  refit();
}

const LINE_PX = 16; // a wheel "line" in px, for mice that report lines or pages
const NOTCH = 120; // the legacy wheelDelta of one notch of a mouse wheel

/**
 * True when wheel event `e` is a notch of a mouse wheel, false when it is a trackpad scroll.
 * Browsers do not report which device sent a wheel event, so the shape of the event decides. A
 * mouse reports lines or pages (Firefox), or a vertical pixel delta with a legacy `wheelDeltaY`
 * that is a whole number of notches (a multiple of 120) and no horizontal part. A trackpad pixel
 * delta carries the legacy relation `wheelDeltaY === -3 * deltaY` (Chromium, WebKit), which can
 * also land on a multiple of 120 (deltaY 40, 80, ...), so an event that keeps the relation is a
 * trackpad. The known edge: a high-resolution mouse wheel reports like a trackpad, so it pans;
 * Cmd/Ctrl + scroll zooms for any device.
 */
function isMouseNotch(e) {
  if (e.deltaMode !== 0) return true;
  const whole = e.wheelDeltaY !== 0 && e.wheelDeltaY % NOTCH === 0;
  return e.deltaX === 0 && whole && e.wheelDeltaY !== -3 * e.deltaY;
}

// the wheel over the slide area: Cmd/Ctrl or a pinch zooms around the pointer, a mouse notch zooms
// one step (Shift: pans across), a trackpad scroll pans a stage that sticks out
function wheel(e) {
  if (!inEdit()) return;
  const px = (v) => (e.deltaMode === 0 ? v : v * LINE_PX),
    notch = isMouseNotch(e);
  if (e.ctrlKey || e.metaKey || (notch && !e.shiftKey)) {
    e.preventDefault();
    if (notch) zoomStep(e.deltaY < 0 ? 1 : -1, e.clientX, e.clientY);
    else zoomTo(view.scale * Math.exp(-px(e.deltaY) * WHEEL_ZOOM), e.clientX, e.clientY);
  } else if (pannable()) {
    e.preventDefault();
    // a Shift + notch pans across, by the vertical delta when the browser did not swap the axes
    view.x -= px(e.shiftKey && notch ? e.deltaY : e.deltaX);
    view.y -= e.shiftKey && notch ? 0 : px(e.deltaY);
    refit();
  }
}

// Safari reports a trackpad pinch as gesture events instead of a ctrlKey wheel: zoom by the
// gesture's scale from the scale it started at
let gestureFrom = 1;
function gesture(e) {
  if (!inEdit()) return;
  e.preventDefault(); // the page itself must not zoom
  if (e.type === "gesturestart") gestureFrom = view.scale;
  else if (e.type === "gesturechange") zoomTo(gestureFrom * e.scale, e.clientX, e.clientY);
}

// Space + drag: the stage follows the pointer
function startPan(e) {
  if (!view.armed || e.button !== 0) return;
  e.preventDefault();
  const from = { x: e.clientX - view.x, y: e.clientY - view.y },
    move = (m) => {
      view.x = m.clientX - from.x;
      view.y = m.clientY - from.y;
      refit();
    },
    up = () => {
      document.removeEventListener("pointermove", move);
      document.removeEventListener("pointerup", up);
    };
  document.addEventListener("pointermove", move);
  document.addEventListener("pointerup", up);
}

/** Create the scrollbars in #viewport, wire View > Zoom, the wheel and the Space drag. */
export function initZoom() {
  const viewport = $("viewport");
  bars = {};
  for (const axis of ["h", "v"]) {
    const bar = document.createElement("div");
    bar.id = `zoom-${axis}`;
    bar.className = "zoom-bar";
    bar.hidden = true;
    bar.append(document.createElement("div"));
    bar.onscroll = () => scrolled(axis);
    viewport.append(bar);
    bars[axis] = bar;
  }
  $("rb-zoom-in").onclick = () => zoomStep(1);
  $("rb-zoom-out").onclick = () => zoomStep(-1);
  $("rb-zoom-fit").onclick = zoomFit;
  viewport.addEventListener("wheel", wheel, { passive: false });
  for (const type of ["gesturestart", "gesturechange", "gestureend"])
    viewport.addEventListener(type, gesture);
  viewport.addEventListener("pointerdown", startPan);
  addEventListener("blur", () => zoomKeyUp({ key: " " }));
  // a deck loads and renders (which announces the selection) after the first fit: only then is
  // its name known
  for (const type of ["skyde-fit", "skyde-selection"]) document.addEventListener(type, sync);
}
