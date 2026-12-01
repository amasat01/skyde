// The canvas tools of Edit mode: rulers in points around the slide (zero at its centre), rays from
// the selection to the rulers, guides dragged out of the rulers (kept in the deck's front matter),
// a visible grid, and the snap switch. The tools draw in elements of their own beside the stage
// (the rulers in #viewport and the `#tools` layer in #canvas), never inside it, so presenting,
// thumbnails, renders and exports cannot show them. Snapping itself is editcore.js's one snapper:
// this module only hands it the extra targets through `ui.targets`. The settings are kept per
// browser.
import { host } from "./host.js";
import { guidesOf, guidesText, items, place, sizeOf } from "./deck.js";
import * as E from "./edit.js";
import { themeLayout } from "./slides.js";
import { app, rectOf, sel, stage, ui, union } from "./editcore.js";
import { $, D, ptPerPct, root, SLIDE_PT } from "./deckstate.js";

const RULER = 20; // px, the width of a ruler strip
const TOGGLES = ["rulers", "rays", "grid", "snap"];
const GRID_DEFAULT = 20; // pt
// [label every, tick every] in points: the first whose labels sit at least LABEL_PX apart
const STEPS = [
  [10, 2],
  [20, 5],
  [50, 10],
  [100, 20],
  [200, 50],
];
const LABEL_PX = 42;
const DECIMALS = 10; // guide positions are written with one decimal

/** The state of each tool, read from the host's store by initCanvas. */
export const on = { rulers: false, rays: false, grid: false, snap: true };
/** The grid spacing in points. */
export const gridPt = () => Math.max(1, parseFloat(host.store.get("grid-pt")) || GRID_DEFAULT);

let top, left, tools, viewport; // the two rulers, the layer for rays, grid and guides, the viewport

const make = (tag, cls, parent) => {
  const e = document.createElement(tag);
  e.className = cls;
  parent?.append(e);
  return e;
};
const round1 = (v) => Math.round(v * DECIMALS) / DECIMALS;
/** The deck's guides, [{axis, at}] with `at` in points from the slide centre. */
const guides = () => guidesOf(D.deck?.meta.guides);
// percent of the stage of a point position on an axis, and back
const toPct = (at, axis) => 50 + at / ptPerPct()[axis];

/** Turn tool `name` on or off, keep it, and redraw. */
export function toggle(name) {
  on[name] = !on[name];
  host.store.set(name, on[name] ? "on" : "off");
  apply();
}
/** Set the grid spacing (points). */
export function setGridPt(v) {
  host.store.set("grid-pt", String(v));
  apply();
}

// the extra snap targets for editcore.js: the deck's guides and the positions recorded on the other
// slides (each placed item's edges and centre, named by its slide); null while snapping is off
function targets() {
  if (!on.snap) return null;
  const xs = [],
    ys = [];
  for (const g of guides())
    (g.axis === "x" ? xs : ys).push({ at: toPct(g.at, g.axis), a: 0, b: 100 });
  // the boxes of the current slide's theme layout (title, body, ...) are positions too
  const boxes = themeLayout(D.deck?.slides[app.cur()]?.layout)?.boxes || {};
  for (const [role, b] of Object.entries(boxes)) {
    const label = `Layout: ${role}`;
    for (const at of [b.x, b.x + b.w / 2, b.x + b.w]) xs.push({ at, a: b.y, b: b.y + b.h, label });
    for (const at of [b.y, b.y + b.h / 2, b.y + b.h]) ys.push({ at, a: b.x, b: b.x + b.w, label });
  }
  D.deck?.slides.forEach((sl, i) => {
    if (i === app.cur()) return;
    for (const it of items(sl)) {
      const p = place(it);
      if (!p || [p.x, p.y, p.w, p.h].some((v) => !(v >= 0))) continue;
      const label = `Slide ${i + 1}`;
      for (const at of [p.x, p.x + p.w / 2, p.x + p.w])
        xs.push({ at, a: p.y, b: p.y + p.h, label });
      for (const at of [p.y, p.y + p.h / 2, p.y + p.h])
        ys.push({ at, a: p.x, b: p.x + p.w, label });
    }
  });
  return { xs, ys, grid: on.grid ? gridPt() : 0 };
}

// pixel geometry of the slide in the viewport: its centre, and pixels per point
function geometry() {
  const s = stage.getBoundingClientRect();
  return { cx: s.left + s.width / 2, cy: s.top + s.height / 2, k: s.width / SLIDE_PT, s };
}

// ticks (and every few a label) along one ruler; `pos(pt)` gives the pixel along it, `lo`..`hi` the
// points it covers
function ticks(ruler, lo, hi, k, pos) {
  ruler.replaceChildren();
  const [every, step] = STEPS.find(([label]) => label * k >= LABEL_PX) || STEPS.at(-1);
  for (let v = Math.ceil(lo / step) * step; v <= hi; v += step) {
    const major = v % every === 0,
      t = make("i", major ? "tick major" : "tick", ruler);
    t.dataset.pt = v;
    t.style[ruler === top ? "left" : "top"] = pos(v) + "px";
    if (major) make("b", "", t).textContent = v;
  }
}

// the selection's extent shaded on a ruler and its edges and centre marked, in px along it
function shade(ruler, axis, u, g) {
  const a = ruler === top ? g.s.left + (u.x / 100) * g.s.width : g.s.top + (u.y / 100) * g.s.height,
    size = axis === "x" ? (u.w / 100) * g.s.width : (u.h / 100) * g.s.height,
    origin = ruler.getBoundingClientRect()[ruler === top ? "left" : "top"],
    e = make("u", "ext", ruler);
  e.style[ruler === top ? "left" : "top"] = a - origin + "px";
  e.style[ruler === top ? "width" : "height"] = size + "px";
  for (const f of on.rays ? [0, 0.5, 1] : []) {
    const m = make("s", "mark", ruler);
    m.style[ruler === top ? "left" : "top"] = a - origin + f * size + "px";
  }
}

function drawRulers(g) {
  const t = top.getBoundingClientRect(),
    l = left.getBoundingClientRect();
  ticks(top, (t.left - g.cx) / g.k, (t.right - g.cx) / g.k, g.k, (v) => g.cx + v * g.k - t.left);
  ticks(left, (l.top - g.cy) / g.k, (l.bottom - g.cy) / g.k, g.k, (v) => g.cy + v * g.k - l.top);
  if (!sel.length) return;
  const u = union(sel.map(rectOf));
  shade(top, "x", u, g);
  shade(left, "y", u, g);
}

// the grid, the rays of the selection and the guides, in the layer that follows the stage
function drawTools() {
  tools.style.transform = stage.style.transform;
  const grid = on.grid ? gridPt() * (D.stageSize.w / SLIDE_PT) : 0;
  tools.style.setProperty("--grid", grid + "px");
  tools.classList.toggle("grid", !!grid);
  tools.replaceChildren();
  if (on.rays && sel.length) {
    const u = union(sel.map(rectOf));
    // each ray runs from the item toward its ruler: up for the vertical ones, left for the others
    for (const f of [0, 0.5, 1]) {
      Object.assign(line("ray", "x", u.x + f * u.w).style, {
        top: "-5000px",
        height: `calc(${u.y}% + 5000px)`,
      });
      Object.assign(line("ray", "y", u.y + f * u.h).style, {
        left: "-5000px",
        width: `calc(${u.x}% + 5000px)`,
      });
    }
  }
  guides().forEach((g, i) => {
    const e = line("uguide", g.axis, toPct(g.at, g.axis));
    e.dataset.at = g.at;
    e.dataset.i = i;
    e.title = `${g.at} pt`;
    e.onpointerdown = (ev) => dragGuide(ev, g.axis, i);
    e.ondblclick = () => editGuide(e, g.axis, i);
  });
}
function line(cls, axis, pct) {
  const e = make("i", cls, tools);
  e.dataset.axis = axis;
  e.style[axis === "x" ? "left" : "top"] = pct + "%";
  return e;
}

/** Redraw everything the tools show (after a selection, a drag, a refit or a setting change). */
export function redraw() {
  if (!viewport) return;
  $("rb-size").value = sizeOf(D.deck?.meta);
  const g = geometry();
  if (on.rulers) drawRulers(g);
  drawTools();
}

// write the deck's guides as one edit (an empty list removes the key)
const writeGuides = (list) =>
  app.edit((t) => E.setSlideKeys(t, 0, { guides: list.length ? guidesText(list) : null }));

// drag a guide: a new one from a ruler (index -1) or an existing one; dropped on the stage it is
// kept at that position, dropped back on a ruler or off the viewport it is gone
function dragGuide(e, axis, index) {
  e.preventDefault();
  e.stopPropagation();
  const ghost = line("uguide ghost", axis, 0),
    list = guides(),
    area = viewport.getBoundingClientRect();
  let at = index >= 0 ? list[index].at : null;
  const along = (ev) => {
      const g = geometry();
      return round1((axis === "x" ? ev.clientX - g.cx : ev.clientY - g.cy) / g.k);
    },
    inside = (ev) =>
      ev.clientX > area.left + RULER &&
      ev.clientX < area.right &&
      ev.clientY > area.top + RULER &&
      ev.clientY < area.bottom,
    move = (ev) => {
      at = along(ev);
      ghost.style[axis === "x" ? "left" : "top"] = toPct(at, axis) + "%";
      ghost.classList.toggle("off", !inside(ev));
    },
    up = (ev) => {
      document.removeEventListener("pointermove", move);
      document.removeEventListener("pointerup", up);
      ghost.remove();
      const next = list.filter((_, i) => i !== index);
      if (inside(ev)) next.push({ axis, at: along(ev) });
      if (next.length !== list.length || inside(ev)) writeGuides(next);
    };
  document.addEventListener("pointermove", move);
  document.addEventListener("pointerup", up);
  move(e);
}

// double-click on a guide: type its position in points
function editGuide(el, axis, index) {
  const r = el.getBoundingClientRect(),
    box = Object.assign(make("input", "guide-edit", viewport), {
      type: "number",
      step: "0.1",
      value: el.dataset.at,
    });
  box.setAttribute("aria-label", `${axis === "x" ? "Vertical" : "Horizontal"} guide position (pt)`);
  box.style.left = r.left - viewport.getBoundingClientRect().left + 4 + "px";
  box.style.top = r.top - viewport.getBoundingClientRect().top + 4 + "px";
  // Enter commits (a change event); leaving the box, or Escape (the key router blurs it), drops it
  box.onchange = () => {
    const list = guides();
    box.onblur = null;
    box.remove();
    if (box.value !== "" && +box.value !== list[index].at) {
      list[index] = { axis, at: round1(+box.value) };
      writeGuides(list);
    }
  };
  box.onblur = () => box.remove();
  box.focus();
  box.select();
}

// settings: the deck root's classes (which also make nav.js fit the stage around the rulers), then
// redraw
function apply() {
  for (const name of TOGGLES) root.classList.toggle(`cv-${name}`, on[name]);
  for (const name of TOGGLES) host.context.set(`slides.${name}`, on[name]); // marks its toggle
  redraw();
}

/** Create the rulers and the tool layer in #viewport and start following the stage. */
export function initCanvas() {
  // the choices this browser keeps; snapping is on unless the user turned it off
  Object.assign(on, {
    rulers: host.store.get("rulers") === "on",
    rays: host.store.get("rays") === "on",
    grid: host.store.get("grid") === "on",
    snap: host.store.get("snap") !== "off",
  });
  viewport = $("viewport");
  top = make("div", "ruler", viewport);
  top.id = "ruler-top";
  left = make("div", "ruler", viewport);
  left.id = "ruler-left";
  tools = make("div", "", $("canvas"));
  tools.id = "tools";
  top.setAttribute("aria-hidden", "true");
  left.setAttribute("aria-hidden", "true");
  top.onpointerdown = (e) => dragGuide(e, "y", -1);
  left.onpointerdown = (e) => dragGuide(e, "x", -1);
  ui.targets = targets;
  $("rb-grid-pt").value = String(gridPt());
  $("rb-grid-pt").onchange = () => setGridPt(+$("rb-grid-pt").value);
  $("rb-size").onchange = () =>
    app.edit((t) => E.setSlideKeys(t, 0, { size: $("rb-size").value === "4k" ? "4k" : null }));
  for (const type of ["skyde-selection", "skyde-drag", "skyde-fit"])
    document.addEventListener(type, redraw);
  apply();
}
