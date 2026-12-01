// Pen, highlighter, eraser, and "keep ink as an item". Strokes are SVG paths in stage coordinates
// (1920x1080 by default), kept per slide for the duration of the show only (inks Map) and mirrored
// to the presenter window over the laser channel. Created by present.js (initInk), also used by
// presenter.js (mirror). Kept ink becomes `shape` blocks via edit.js insertBlock, one undo step. No
// S state.
import { insertBlock } from "./edit.js";
import { host } from "./host.js";
import { root } from "./deckstate.js";
const TOOLS = {
  pen: { stroke: "#ff3b3b", width: 6, opacity: 100 },
  hl: { stroke: "#ffe14d", width: 30, opacity: 35 },
};
const inks = new Map(); // slide index -> [{k: tool name, d: SVG path data}]
let tool = null, // the active tool name (pen, hl, eraser) or null
  svg,
  app,
  chan,
  cur = null;
// the stroke list of the current slide (created on first use)
const strokes = () => inks.get(app.index) || inks.set(app.index, []).get(app.index);
// the stage's layout size in px [w, h]; stroke coordinates and the viewBox use it, whatever the
// on-screen scale
const size = () => {
  const s = document.getElementById("stage");
  return [s.offsetWidth, s.offsetHeight];
};
// create or update (when `el` is given) the SVG <path> for a stroke `st`, styled by its tool
const mk = (st, el = host.ui.svgEl("path")) => {
  const t = TOOLS[st.k];
  for (const [k, v] of [
    ["d", st.d],
    ["stroke", t.stroke],
    ["stroke-width", t.width],
    ["stroke-opacity", t.opacity / 100],
  ])
    el.setAttribute(k, v);
  return el;
};
/**
 * Draw a stroke list into an svg whose viewBox is the stage's [w, h].
 * @param {Element} el
 * @param {unknown[]} list
 * @param {number[]} viewBox
 */
function draw(el, list, [w, h]) {
  el.setAttribute("viewBox", `0 0 ${w} ${h}`);
  el.replaceChildren(...list.map((s) => mk(s)));
}
/**
 * The presenter window: show the ink the main window sent over the laser's channel, on top of
 * the current slide frame.
 */
export function mirror(list, vb) {
  const f = document.getElementById("pv-cur").getBoundingClientRect(),
    el =
      document.getElementById("pink") ||
      document.getElementById("presenter").appendChild(host.ui.svgEl("svg", { id: "pink" }));
  Object.assign(el.style, {
    left: f.left + "px",
    top: f.top + "px",
    width: f.width + "px",
    height: f.height + "px",
  });
  draw(el, list, vb);
}
// repaint the current slide's ink and mirror it to the presenter window
const redraw = () => {
  draw(svg, strokes(), size());
  chan.postMessage({ ink: strokes(), vb: size() });
};
/** Create the ink layer; `a` is the presenting app, `c` the mirror channel. */
export function initInk(a, c) {
  app = a;
  chan = c;
  svg = host.ui.svgEl("svg", { id: "ink" });
  document.getElementById("viewport").append(svg);
  // pointer event -> stage coordinates as fixed-precision strings (clamped to the stage)
  const pt = (e) => {
    const r = svg.getBoundingClientRect(),
      [w, h] = size();
    return [
      Math.max(0, Math.min(w, ((e.clientX - r.left) / r.width) * w)).toFixed(1),
      Math.max(0, Math.min(h, ((e.clientY - r.top) / r.height) * h)).toFixed(1),
    ];
  };
  // delete the topmost stroke under the pointer; the svg child index equals the stroke index
  const erase = (e) => {
    const i = [...svg.children].indexOf(
      document.elementsFromPoint(e.clientX, e.clientY).find((n) => n.parentNode === svg),
    );
    if (i >= 0) {
      strokes().splice(i, 1);
      redraw();
    }
  };
  svg.onpointerdown = (e) => {
    svg.setPointerCapture(e.pointerId);
    if (tool === "eraser") return erase(e);
    const [x, y] = pt(e);
    cur = { k: tool, d: `M${x} ${y} L${x} ${y}` };
    strokes().push(cur);
    redraw();
  };
  svg.onpointermove = (e) => {
    if (!(e.buttons & 1)) return;
    if (tool === "eraser") return erase(e);
    if (cur) {
      cur.d += ` L${pt(e).join(" ")}`;
      mk(cur, svg.lastChild);
      chan.postMessage({ ink: strokes(), vb: size() });
    }
  };
  svg.onpointerup = () => {
    cur = null;
  };
}
/** P / H / E: switch the tool on, or off when it is already the one in use. */
export function inkTool(t) {
  tool = tool === t ? null : t;
  root.toggleAttribute("data-tool", !!tool);
  if (tool) root.dataset.tool = tool;
}
/** Esc: put the tool down. Returns true when one was in use. */
export const inkDown = () => {
  const had = !!tool;
  if (had) inkTool(tool);
  return had;
};
/** The slide changed: show its ink. */
export const inkSlide = () => svg && redraw();
/** C: clear this slide's ink. */
export const inkClear = () => {
  inks.delete(app.index);
  redraw();
};
/** End show: all ink goes. */
export function inkEnd() {
  inks.clear();
  tool = null;
  document.body.removeAttribute("data-tool");
  if (svg) redraw();
}
/**
 * Save this slide's ink as shape items (one per tool, each in its own bounding box), one undo
 * step.
 */
export function inkKeep() {
  const i = app.index,
    [stageW, stageH] = size(),
    kinds = Object.keys(TOOLS).filter((k) => strokes().some((s) => s.k === k));
  if (!kinds.length) return app.toast("No ink on this slide");
  app.edit((t) =>
    kinds.reduce((x, k) => {
      const toolStyle = TOOLS[k],
        d = strokes()
          .filter((s) => s.k === k)
          .map((s) => s.d)
          .join(" "),
        n = d.match(/-?[\d.]+/g).map(Number),
        xs = n.filter((_, j) => j % 2 === 0),
        ys = n.filter((_, j) => j % 2),
        pad = toolStyle.width / 2 + 1;
      const x0 = Math.max(0, Math.min(...xs) - pad),
        y0 = Math.max(0, Math.min(...ys) - pad),
        x1 = Math.min(stageW, Math.max(...xs) + pad),
        y1 = Math.min(stageH, Math.max(...ys) + pad);
      const rel = d.replace(
        /(-?[\d.]+) (-?[\d.]+)/g,
        (_, a, b) => `${(a - x0).toFixed(1)} ${(b - y0).toFixed(1)}`,
      );
      return insertBlock(x, i, {
        kind: "shape",
        rect: {
          x: (x0 / stageW) * 100,
          y: (y0 / stageH) * 100,
          w: ((x1 - x0) / stageW) * 100,
          h: ((y1 - y0) / stageH) * 100,
        },
        attrs:
          `kind=ink d="${rel}" stroke=${toolStyle.stroke} width=${toolStyle.width} ` +
          `opacity=${toolStyle.opacity}`,
      });
    }, t),
  );
  app.toast("Ink kept as items on this slide");
}
