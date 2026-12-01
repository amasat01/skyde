// Zoom: Z, then drag a rectangle on the stage (or click for 2x) to magnify that region; Z or Esc
// returns. Used by present.js (key handling), deckribbon.js and deckkeys.js (View > Magnify on the
// editing stage) and presenter.js (applies the mirrored zoom). The zoom is a CSS transform on
// #viewport, never a layout change; while it holds in the editor the deck root carries `magnified`
// (deck.css takes the stage's pointer input away). Module state is the current region and the
// pick overlay. Reads no S state.
import { root } from "./deckstate.js";

const MIN_DRAG_PX = 8; // a smaller drag counts as a click: zoom 2x around the pointer
const reduced = () => matchMedia("(prefers-reduced-motion: reduce)").matches;
// region: the active zoom as fractions of the viewport, or null; layer: the transparent pick
// overlay while armed
let region = null,
  layer = null;
/** Magnify `el` so the fractions r = {x, y, w, h} of its box fill it; r = null restores it. */
export function applyZoom(el, r) {
  const k = r ? Math.min(1 / r.w, 1 / r.h) : 1,
    width = el.offsetWidth,
    height = el.offsetHeight;
  el.style.transformOrigin = "0 0";
  el.style.transition = reduced() ? "none" : "transform .35s ease";
  el.style.transform = r
    ? `translate(${width / 2 - (r.x + r.w / 2) * width * k}px,` +
      `${height / 2 - (r.y + r.h / 2) * height * k}px) scale(${k})`
    : "";
}
// convert a pixel box `a` {x, y, w, h} to fractions (0..1, clamped) of the DOM rect `b`, so it is
// resolution independent
const frac = (b, a) => {
  const c = (v) => Math.max(0, Math.min(1, v));
  return {
    x: c((a.x - b.left) / b.width),
    y: c((a.y - b.top) / b.height),
    w: c(a.w / b.width),
    h: c(a.h / b.height),
  };
};
/** True while the pick is armed or a region is magnified. */
export const magnified = () => !!(region || layer);
/**
 * Leave zoom (or cancel the pick). Returns true when there was something to leave. `chan` is the
 * presenter window's channel, null when none mirrors the zoom (the editing stage).
 */
export function zoomOff(chan) {
  const had = magnified();
  layer?.remove();
  layer = null;
  if (region) {
    region = null;
    applyZoom(document.getElementById("viewport"), null);
    chan?.postMessage({ zoom: null });
  }
  root.classList.remove("magnified");
  return had;
}
/** Z: leave zoom, or arm the pick. */
export function zoomToggle(chan) {
  if (zoomOff(chan)) return;
  const vp = document.getElementById("viewport"),
    st = document.getElementById("stage");
  let dragStart, band;
  layer = Object.assign(document.createElement("div"), { className: "zsel" });
  band = layer.appendChild(
    Object.assign(document.createElement("div"), { className: "zband", hidden: true }),
  );
  const box = (e) => ({
    x: Math.min(dragStart[0], e.clientX),
    y: Math.min(dragStart[1], e.clientY),
    w: Math.abs(e.clientX - dragStart[0]),
    h: Math.abs(e.clientY - dragStart[1]),
  });
  layer.onpointerdown = (e) => {
    dragStart = [e.clientX, e.clientY];
    layer.setPointerCapture(e.pointerId);
  };
  layer.onpointermove = (e) => {
    if (!dragStart) return;
    const b = box(e);
    Object.assign(band.style, {
      left: b.x + "px",
      top: b.y + "px",
      width: b.w + "px",
      height: b.h + "px",
    });
    band.hidden = false;
  };
  layer.onpointerup = (e) => {
    if (!dragStart) return;
    const vr = vp.getBoundingClientRect();
    let b = box(e);
    if (b.w < MIN_DRAG_PX || b.h < MIN_DRAG_PX)
      b = {
        x: Math.max(vr.left, Math.min(vr.right - vr.width / 2, e.clientX - vr.width / 4)),
        y: Math.max(vr.top, Math.min(vr.bottom - vr.height / 2, e.clientY - vr.height / 4)),
        w: vr.width / 2,
        h: vr.height / 2,
      };
    layer.remove();
    layer = null;
    region = frac(vr, b);
    const mirror = frac(st.getBoundingClientRect(), b);
    applyZoom(vp, region);
    // the presenter window needs the region relative to the stage, so it is measured before the
    // transform moves the stage
    chan?.postMessage({ zoom: mirror });
    root.classList.add("magnified");
  };
  /** @type {HTMLElement} */ (document.activeElement)?.blur?.(); // no typing behind the pick
  document.body.append(layer);
}
