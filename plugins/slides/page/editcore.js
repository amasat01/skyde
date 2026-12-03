// The editor core: shared editing state (app, stage, selection, drag, inline text box, clipboard),
// selection, snapping and pointer gestures, inline text editing, and the clipboard. Imported by
// editor.js (which wires the feature modules) and by the feature modules themselves (arrange, find,
// format, insert, menus, panes); it imports none of them. What it needs from them is registered in
// `ui` by editor.js `init`: syncFormat (refresh the format bar after a selection or text change;
// from format.js), openPanel (open a format panel; format.js), addImage (insert a dropped or pasted
// picture; insert.js), insert (insert a block; insert.js), closeMenu (close the floating menu;
// menus.js), openComments (open the comments panel for an item; panes.js), targets (the extra snap
// targets and the grid step, null while snapping is off; canvas.js). `app` is the hook object
// index.js passes to editor.js init(). Rects are in percent of the stage; items are addressed by
// key (deck.js itemId).
import {
  PX_PER_PCT_X,
  PX_PER_PCT_Y,
  LAYOUTS,
  crop as cropImg,
  bodyParts,
  placeAt,
  shape,
  wire,
} from "./slides.js";
import { GAUGES_OVERLAY, PIECES, itemId } from "./deck.js";
import * as E from "./edit.js";
import { tableGrid } from "./tablegrid.js";
import { host } from "./host.js";
import { $, D, ptPerPct, root } from "./deckstate.js";

// snap threshold and grid step (percent of the stage); round1 rounds to 0.1
const snapThreshold = 1,
  gridStep = 0.5;
export const round1 = (v) => Math.round(v * 10) / 10;
// pointer travel in px before a press becomes a drag
const DRAG_START_PX = 3;
// a block that holds a lone picture: it resizes keeping its aspect ratio and crops on double-click
const isPicture = (slot) =>
  slot.dataset.block !== undefined &&
  !slot.item.shape &&
  /^!\[[^\]]*\]\([^)]*\)$/.test(slot.item.text.trim());
// the picture of the page's own flow (not in a block) a pointer event is on, or false
const flowPicture = (target) => !!target.matches?.(".slide .md img") && !target.closest(".slot");
// the flow pictures of the slide on the stage in document order (E.popOutPicture addresses them by
// this index)
const flowPictures = () => [...stage.querySelectorAll(".slide .md img")].filter(flowPicture);
/**
 * The slot of the layout box whose content `target` is in (the box's own slot answers only on its
 * border and handles; the content lies over its inside), or undefined.
 */
/**
 * True for a layout piece that belongs to the template, not to the slide: the logo, the footer,
 * the slide number, the date and the artwork pictures. Edit template is the only place that
 * selects, moves or hides one.
 */
export const isTemplatePiece = (unit) =>
  unit.hasAttribute("data-art") || ["footer", "number", "date", "logo"].includes(unit.dataset.box);
/** The role of the template piece a pointer `target` lies on, or null. */
export const templatePieceUnder = (target) => {
  const unit = target.closest?.("[data-box]");
  return unit && isTemplatePiece(unit) ? unit.dataset.box : null;
};
export const boxUnder = (target) => slotOf("box:" + target.closest?.("[data-box]")?.dataset.box);

/** The layouts the app draws itself, besides theme layouts. */
export const BUILTIN = [...LAYOUTS];
/** Default rect {x, y, w, h} (percent of the stage) for a newly inserted block, by kind. */
export const DEFAULT = {
  text: { x: 25, y: 35, w: 50, h: 15 },
  cell: { x: 10, y: 30, w: 50, h: 35 },
  output: { x: 62, y: 30, w: 30, h: 35 },
  gauges: { x: 30, y: 75, w: 40, h: 20 },
  overlay: { x: 3, y: 92, w: 40, h: 6 }, // the deck's gauges overlay, a slim band along the bottom
  media: { x: 20, y: 25, w: 40, h: 45 },
  terminal: { x: 10, y: 55, w: 80, h: 35 },
  table: { x: 10, y: 30, w: 80, h: 40 },
  qr: { x: 40, y: 30, w: 20, h: 36 },
};
// starting content of a new block of that kind (text starts as "Text", a media slot matches every
// file)
export const INSERT_CONTENT = { text: "Text", media: "*" };
export const SHAPES = [
  ["Rectangle", "rect"],
  ["Rounded rectangle", "rounded"],
  ["Ellipse", "ellipse"],
  ["Line", "line"],
  ["Arrow", "arrow"],
  ["Callout", "callout"],
  ["Highlight", "rect fill=var(--accent1) opacity=25 stroke=var(--accent1) width=3"],
];
/**
 * The format-bar attributes that belong to shapes only (a text control does not apply them to
 * text boxes).
 */
// the bar attributes that belong to shapes only
export const SHAPE = { fill: 1, stroke: 1, width: 1, dash: 1 };
/**
 * Shared editor state, exported as live bindings (read-only for other modules; changed through the
 * functions here): app - hook object from index.js; stage - the #stage element; sel - keys of
 * the selected items; drag - the pointer gesture in progress, or null; readout - the x/y/w/h
 * tooltip while dragging; editArea - the inline text <textarea> (with .kind, .box, .done), or null;
 * folded - collapsed section names; clip - the internal clipboard.
 */
export let app,
  stage,
  sel = [],
  drag = null,
  readout,
  editArea = null,
  folded = new Set(),
  clip = null;
// editor-internal state: slide index last restored; snap guide elements; slide index being dragged
// in the panel; Show pasteboard; the item in crop mode; the connector tool (0 off, 1 pick source, 2
// pick target) and its source; how deep into a nested group a click has selected; the paste count
// of the clipboard
export let pasteboardOn = false,
  cropKey = null,
  connecting = 0;
let guides = [],
  connectFrom = null,
  groupDepth = 1,
  pasteCount = 0;

/** The stage's on-screen rect (all gestures convert pixels to percent through it). */
export const stageRect = () => stage.getBoundingClientRect();
/** Keep the deck root's `pb` (the pasteboard margin around the stage) in step with the slide. */
export function pbSync() {
  // the pasteboard margin: the current slide holds off-slide items or Show pasteboard is on;
  // otherwise the stage fills the viewport
  root.classList.toggle(
    "pb",
    editing() && (pasteboardOn || !!stage?.querySelector(".slot[data-pb]")),
  );
}
/** Take the Show pasteboard choice this browser keeps (the host's store, there from start). */
export function initPasteboard() {
  pasteboardOn = host.store.get("pasteboard") === "on";
}
export function pbToggle() {
  pasteboardOn = !pasteboardOn;
  host.store.set("pasteboard", pasteboardOn ? "on" : "off");
  pbSync();
  document.dispatchEvent(new Event("skyde-pasteboard"));
}
/** True in Edit mode (not presenting). */
export const editing = () => !root.classList.contains("presenting");
/**
 * The layout whose template edits the stage's boxes now write (the current slide's), while Edit
 * template (templateedit.js) is on; null otherwise.
 */
export const tplLayout = () =>
  root.classList.contains("tpl-editing") ? app.deck().slides[app.cur()].layout : null;
// the template piece a selected key names (`box:<piece>`: a layout piece or an artwork picture),
// else null
export const pieceOf = (key) => {
  const role = key.startsWith("box:") ? key.slice(4) : "";
  return PIECES.includes(role) || stage.querySelector(`.slide [data-box="${role}"][data-art]`)
    ? role
    : null;
};
/** The item key (deck.js itemId) of a slot element. */
export const keyOf = (slot) => itemId(slot.item);
/** The slot element of item key `k` on the stage, or undefined. */
export const slotOf = (k) => [...stage.querySelectorAll(".slot")].find((s) => keyOf(s) === k);
const SL = () => stage.querySelector(".slide");
/**
 * Rect {x, y, w, h} of a slot in percent of the stage (the stored unrotated rect for a rotated
 * item, so rotation does not change its numbers).
 */
export function rect(el) {
  // a rotated item keeps its stored (unrotated) rect; everything else is measured
  if ("rot" in el.dataset && el.offsetParent) {
    const s = el.offsetParent;
    return {
      x: (el.offsetLeft / s.offsetWidth) * 100,
      y: (el.offsetTop / s.offsetHeight) * 100,
      w: (el.offsetWidth / s.offsetWidth) * 100,
      h: (el.offsetHeight / s.offsetHeight) * 100,
    };
  }
  return vis(el);
}
// the rect a slot actually occupies on screen, in percent of the stage
function vis(el) {
  const s = stageRect(),
    r = el.getBoundingClientRect();
  return {
    x: ((r.left - s.left) / s.width) * 100,
    y: ((r.top - s.top) / s.height) * 100,
    w: (r.width / s.width) * 100,
    h: (r.height / s.height) * 100,
  };
}
/**
 * Rect of item key `k`; groupOf(k): its group path ("a/b", outermost first) or undefined; top(k):
 * the outermost group.
 */
export const rectOf = (k) => rect(slotOf(k)),
  groupOf = (k) => slotOf(k).item.opts.group,
  top = (k) => groupOf(k)?.split("/")[0]; // group="a/b": a nested path, outermost first
/** Position an overlay element at rect `r` (percent). */
export const frame = (m, r) =>
  Object.assign(m.style, { left: r.x + "%", top: r.y + "%", width: r.w + "%", height: r.h + "%" });
/** True when two rects overlap. */
export const overlaps = (a, b) =>
  a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;
/** The smallest rect containing all rects `rs`. */
export const union = (rs) => {
  const x = Math.min(...rs.map((r) => r.x)),
    y = Math.min(...rs.map((r) => r.y));
  return {
    x,
    y,
    w: Math.max(...rs.map((r) => r.x + r.w)) - x,
    h: Math.max(...rs.map((r) => r.y + r.h)) - y,
  };
};
/**
 * Expand keys to whole groups down to depth `d` of the group path; past an item's last group
 * level only the item itself.
 */
export function expandToGroups(ks, d = 1) {
  // a group is selected whole, down to depth d of its path; past its last level, the item alone
  return [
    ...new Set(
      ks.flatMap((k) => {
        const g = groupOf(k)?.split("/");
        if (!g || d > g.length) return [k];
        const p = g.slice(0, d).join("/") + "/";
        return [...stage.querySelectorAll(".slot")]
          .filter((s) => ((s.item.opts.group || "") + "/").startsWith(p))
          .map(keyOf);
      }),
    ),
  ];
}
// a click on a selected item of a group goes one level deeper (the next level that selects fewer
// items); the last click selects the item alone
function deeper(k, n) {
  // a click on a selected item of a group goes one level deeper (the next that selects fewer
  // items), the last click selects the item alone
  const len = groupOf(k)?.split("/").length || 0;
  for (let d = groupDepth + 1; d <= len; d++) {
    const g = expandToGroups([k], d);
    if (g.length < n) {
      groupDepth = d;
      return g;
    }
  }
  groupDepth = len + 1;
  return [k];
}
// the draggable handle points of a single selected item, [name, x%, y%] in its own box: line/arrow
// ends (a, b), the callout tail, the rotation handle, crop sides
const handlePoints = (slot, kind, opts, flipH, flipV) => {
  const pts = [];
  if (kind === "line" || kind === "arrow")
    pts.push(["a", flipH, flipV], ["b", 100 - flipH, 100 - flipV]);
  else if (kind === "callout")
    pts.push(["tail", ...(opts.tail || "20,130").split(",").map(parseFloat)]);
  if (slot.classList.contains("placed") && !("conn" in slot.dataset)) pts.push(["rot", 50, 0]);
  if (cropKey) pts.push(["cl", 0, 50], ["cr", 100, 50], ["ct", 50, 0], ["cb", 50, 100]);
  return pts;
};
/**
 * Select item key `k`, a list of keys, or null: marks the slots, draws the multi-selection box
 * and handle points, refreshes the format bar and tells the page (`skyde-selection`).
 */
export function select(k) {
  // k: a key, a list of keys or null; several keys get the dashed box with the corner handles
  stage.querySelectorAll(".slot.sel").forEach((e) => e.classList.remove("sel"));
  stage.querySelector(".multi")?.remove();
  stage.querySelectorAll(".pt").forEach((e) => e.remove());
  sel = [].concat(k ?? []).filter(slotOf);
  // the gauges overlay is a deck key, not a slide item: it is selected alone, so the commands that
  // act on several items (group, arrange, copy, duplicate) never meet it
  if (sel.length > 1) sel = sel.filter((x) => x !== GAUGES_OVERLAY);
  sel.forEach((x) => slotOf(x).classList.add("sel"));
  stage.classList.toggle("msel", sel.length > 1);
  if (sel.length > 1) {
    const m = Object.assign(document.createElement("div"), { className: "multi" });
    m.append(
      ...["nw", "ne", "sw", "se"].map((c) => {
        const h = document.createElement("i");
        h.className = "h";
        h.dataset.c = c;
        return h;
      }),
    );
    frame(m, union(sel.map(rectOf)));
    stage.append(m);
  }
  if (sel.length === 1) {
    // a line or arrow shows its two ends, a callout its tail tip
    const s = slotOf(sel[0]),
      o = s.item.opts,
      k = s.item.shape && o.kind,
      fh = Number(/h/.test(o.flip || "")) * 100,
      fv = Number(/v/.test(o.flip || "")) * 100;
    if (cropKey !== sel[0]) cropKey = null;
    const pts = handlePoints(s, k, o, fh, fv);
    s.append(
      ...pts.map(([p, x, y]) => {
        const e = document.createElement("i");
        e.className = "pt";
        e.dataset.p = p;
        e.style.left = x + "%";
        e.style.top = y + "%";
        return e;
      }),
    );
  }
  ui.syncFormat();
  document.dispatchEvent(new Event("skyde-selection"));
}
// the rect `r` of a piece that keeps its proportions (the logo's picture, an artwork picture): its
// height follows its width; any other piece's rect is returned as it is
function keepRatio(key, r) {
  const role = key.slice(4),
    unit = stage.querySelector(`.slide [data-box="${role}"]`),
    img = unit?.matches("img") ? unit : unit?.querySelector("img"),
    ratio =
      +(unit?.dataset.ratio ?? 0) ||
      (role === "logo" && img?.naturalWidth ? img.naturalWidth / img.naturalHeight : 0),
    s = stageRect();
  return ratio ? { ...r, h: (r.w / ratio) * (s.width / s.height) } : r;
}
/**
 * Write new rects [[key, rect], ...] as one edit; `merge` groups consecutive nudges into one
 * undo step.
 */
export const setRects = (pairs, merge) => {
  pairs = pairs.map(([k, r]) => [k, k.startsWith("box:") ? keepRatio(k, r) : r]);
  const layout = tplLayout(),
    write = (t, [k, r]) =>
      !layout
        ? E.setRect(t, app.cur(), k, r)
        : pieceOf(k)
          ? E.setTemplate(t, layout, pieceOf(k), r)
          : t; // only the layout's pieces move while a template is edited
  return app.edit((t) => pairs.reduce(write, t), false, undefined, merge);
};

// --- snapping. A target is {at, a, b, label}: a position (percent of the stage) on one axis, the
// extent a..b it has on the other axis (a matched guide line spans it and the dragged box), and for
// a recorded position the name of the slide it comes from. Targets are the stage centre, the other
// items' edges and centres, and what ui.targets() adds (the deck's guides and the positions
// recorded on other slides); ui.targets() is null while snapping is off.
const AX = { x: { p: "x", s: "w", q: "y", t: "h" }, y: { p: "y", s: "h", q: "x", t: "w" } };
function lines(skip, extra) {
  const xs = [{ at: 50, a: 0, b: 100 }, ...extra.xs],
    ys = [{ at: 50, a: 0, b: 100 }, ...extra.ys],
    others = [];
  for (const o of skip[0].closest(".slide").querySelectorAll(".slot"))
    if (!skip.includes(o)) {
      const r = rect(o);
      others.push(r);
      for (const at of [r.x, r.x + r.w / 2, r.x + r.w]) xs.push({ at, a: r.y, b: r.y + r.h });
      for (const at of [r.y, r.y + r.h / 2, r.y + r.h]) ys.push({ at, a: r.x, b: r.x + r.w });
    }
  return { xs, ys, others };
}
// the closest candidate within the snap threshold, as {d: offset, c: candidate}, or null
function near(vals, cands) {
  let best = null;
  for (const v of vals)
    for (const c of cands) {
      const d = c.at - v;
      if (Math.abs(d) <= snapThreshold && (!best || Math.abs(d) < Math.abs(best.d)))
        best = { d, c };
    }
  return best;
}
// true when two rects overlap across `axis` (their extents on the other axis intersect)
const across = (axis, a, b) => {
  const A = AX[axis];
  return a[A.q] < b[A.q] + b[A.t] && b[A.q] < a[A.q] + a[A.t];
};
// the gaps between items that follow one another along `axis` with nothing between: {lo, hi, a, b}
function gaps(axis, rs) {
  const A = AX[axis],
    out = [];
  for (const a of rs)
    for (const b of rs) {
      const lo = a[A.p] + a[A.s];
      if (b[A.p] <= lo || !across(axis, a, b)) continue;
      const between = rs.some(
        (c) =>
          c !== a &&
          c !== b &&
          c[A.p] < b[A.p] &&
          c[A.p] + c[A.s] > lo &&
          across(axis, c, a) &&
          across(axis, c, b),
      );
      if (!between) out.push({ lo, hi: b[A.p], a, b });
    }
  return out;
}
// the nearest item before and after box `r` along `axis` (those that overlap it across), as gaps
function neighbours(axis, r, rs) {
  const A = AX[axis],
    mine = rs.filter((o) => across(axis, r, o)),
    before = mine.filter((o) => o[A.p] + o[A.s] <= r[A.p]),
    after = mine.filter((o) => o[A.p] >= r[A.p] + r[A.s]);
  const pick = (list, key, sign) => list.sort((u, v) => sign * (key(u) - key(v)))[0];
  return {
    before: pick(before, (o) => o[A.p] + o[A.s], -1),
    after: pick(after, (o) => o[A.p], 1),
  };
}
// left/top edge positions of box `r` along `axis` that make its gap to a neighbour equal another
// gap of the slide, or the two gaps around it equal
function spacingTargets(axis, r, rs) {
  const A = AX[axis],
    { before, after } = neighbours(axis, r, rs),
    sizes = gaps(axis, rs).map((g) => g.hi - g.lo),
    end = before && before[A.p] + before[A.s],
    out = [];
  if (before) out.push(...sizes.map((g) => ({ at: end + g })));
  if (after) out.push(...sizes.map((g) => ({ at: after[A.p] - g - r[A.s] })));
  if (before && after) out.push({ at: (end + after[A.p] - r[A.s]) / 2 });
  return out;
}
// one drawn line or label in the stage's percent space; `cls` "guide" or "dist"
function mark(cls, axis, at, from, to, extra = {}) {
  const g = document.createElement("div");
  g.className = cls;
  g.dataset.axis = axis;
  g.style[axis === "x" ? "left" : "top"] = at + "%";
  g.style[axis === "x" ? "top" : "left"] = from + "%";
  g.style[axis === "x" ? "height" : "width"] = to - from + "%";
  Object.assign(g.dataset, extra);
  stage.append(g);
  guides.push(g);
}
const clearGuides = () => {
  guides.forEach((g) => g.remove());
  guides = [];
};
// the distance (in points) to the nearest item on each side of box `r`, drawn in the gap; a gap
// equal to another gap of the slide is marked `data-eq`
function hints(r, rs) {
  const pt = ptPerPct();
  for (const axis of ["x", "y"]) {
    const A = AX[axis],
      sizes = gaps(axis, rs).map((g) => g.hi - g.lo),
      { before, after } = neighbours(axis, r, rs),
      sides = [
        before && { lo: before[A.p] + before[A.s], hi: r[A.p], o: before },
        after && { lo: r[A.p] + r[A.s], hi: after[A.p], o: after },
      ].filter(Boolean),
      same = (a, b) => Math.abs(a - b) < 0.1,
      eq = (g) =>
        sizes.some((s) => same(s, g.hi - g.lo)) ||
        sides.some((n) => n !== g && same(n.hi - n.lo, g.hi - g.lo));
    for (const g of sides) {
      const q = Math.max(r[A.q], g.o[A.q]),
        mid = (q + Math.min(r[A.q] + r[A.t], g.o[A.q] + g.o[A.t])) / 2;
      mark("dist", axis === "x" ? "y" : "x", mid, g.lo, g.hi, {
        pt: ((g.hi - g.lo) * pt[axis]).toFixed(1),
        ...(eq(g) ? { eq: "" } : {}),
      });
    }
  }
}
// snap a rect while dragging (mode "move" or the grabbed edges, e.g. "nw"): to the targets (other
// boxes' edges and centres, the stage centre, guides, recorded positions), equal spacing between
// boxes (moves only), else to the grid when it is on; draws the matched guides and, for a move,
// the distance hints
function snap(r, mode, slots) {
  clearGuides();
  const extra = ui.targets(),
    min = (v) => Math.max(2, v);
  if (!extra) {
    if (mode === "move") return { ...r };
    return { ...r, w: min(r.w), h: min(r.h) };
  }
  const { xs, ys, others } = lines(slots, extra),
    pt = ptPerPct(),
    // a position on the grid, which counts from the stage centre like the rulers
    grid = (v, axis) =>
      extra.grid
        ? 50 + (Math.round(((v - 50) * pt[axis]) / extra.grid) * extra.grid) / pt[axis]
        : v,
    hit = [];
  if (mode === "move") {
    const o = { ...r },
      bx = near([r.x, r.x + r.w / 2, r.x + r.w], xs),
      by = near([r.y, r.y + r.h / 2, r.y + r.h], ys),
      sx = near([r.x], spacingTargets("x", r, others)),
      sy = near([r.y], spacingTargets("y", r, others)),
      fx = bx && !(sx && Math.abs(sx.d) < Math.abs(bx.d)) ? bx : sx,
      fy = by && !(sy && Math.abs(sy.d) < Math.abs(by.d)) ? by : sy;
    o.x = fx ? r.x + fx.d : grid(r.x, "x");
    o.y = fy ? r.y + fy.d : grid(r.y, "y");
    for (const [f, axis, lo, hi] of [
      [bx === fx && bx, "x", o.y, o.y + o.h],
      [by === fy && by, "y", o.x, o.x + o.w],
    ])
      if (f)
        mark(
          "guide",
          axis,
          f.c.at,
          Math.min(f.c.a, lo),
          Math.max(f.c.b, hi),
          f.c.label ? { label: f.c.label } : {},
        );
    hints(o, others);
    return o;
  }
  let x0 = r.x,
    x1 = r.x + r.w,
    y0 = r.y,
    y1 = r.y + r.h;
  const edge = (v, c, axis) => {
    const b = near([v], c);
    if (b) hit.push([axis, b.c]);
    return b ? v + b.d : grid(v, axis);
  };
  if (mode.includes("w")) x0 = edge(x0, xs, "x");
  if (mode.includes("e")) x1 = edge(x1, xs, "x");
  if (mode.includes("n")) y0 = edge(y0, ys, "y");
  if (mode.includes("s")) y1 = edge(y1, ys, "y");
  for (const [axis, c] of hit)
    mark(
      "guide",
      axis,
      c.at,
      Math.min(c.a, axis === "x" ? y0 : x0),
      Math.max(c.b, axis === "x" ? y1 : x1),
      c.label ? { label: c.label } : {},
    );
  return { x: x0, y: y0, w: min(x1 - x0), h: min(y1 - y0) };
}

// --- pointer: a cell moves by its grip, every other box by any point of it; a click selects (a
// group whole), Shift/Cmd-click toggles, a drag on empty stage draws a marquee pointerdown on the
// stage: decides what the gesture is (handle point, marquee, connector pick, toggle selection,
// move/resize) and sets `drag` for move()/up() to carry out
export function down(e) {
  if (!editing() || e.button !== 0 || D.view.armed || !e.target.closest("#stage")) return;
  if (e.target.closest(".runb")) return;
  if (e.target.closest(".pin")) {
    e.preventDefault();
    return ui.openComments(keyOf(e.target.closest(".slot")));
  }
  if (connecting) {
    // Insert > Shape > Connector: the source item, then the target item
    e.preventDefault();
    const k = e.target.closest(".slot:not([data-conn])") && keyOf(e.target.closest(".slot"));
    if (k && connecting === 1) {
      connectFrom = k;
      connecting = 2;
      app.toast("Click the target item");
    } else {
      connecting = 0;
      if (k && k !== connectFrom)
        ui.insert("shape", "", undefined, `kind=connector from=${connectFrom} to=${k}`);
    }
    return;
  }
  if (editArea) {
    if (!editArea.contains(e.target)) done();
    return;
  }
  const slot = e.target.closest(".slot") || boxUnder(e.target),
    grip = e.target.closest(".grip, .h"),
    more = e.target.closest(".multi > .h"),
    k = slot && keyOf(slot),
    pt = e.target.closest(".pt");
  if (pt && slot) {
    e.preventDefault();
    // the handle follows the pointer by where it was grabbed, not by its centre jumping under it
    const hb = pt.getBoundingClientRect();
    drag = {
      pt: pt.dataset.p,
      h: pt,
      slot,
      r0: rect(slot),
      x0: e.clientX,
      y0: e.clientY,
      grabX: hb.left + hb.width / 2 - e.clientX,
      grabY: hb.top + hb.height / 2 - e.clientY,
    };
    return;
  }
  if (
    !more &&
    (!slot || ((slot.dataset.for !== undefined || slot.dataset.terminal !== undefined) && !grip))
  ) {
    select(null);
    if (slot) return;
    e.preventDefault();
    /** @type {HTMLElement} */ (document.activeElement)?.blur?.();
    drag = { marquee: true, x0: e.clientX, y0: e.clientY };
    return;
  }
  e.preventDefault();
  /** @type {HTMLElement} */ (document.activeElement)?.blur?.();
  if (e.shiftKey || e.metaKey || e.ctrlKey) {
    const g = expandToGroups([k]);
    select(
      g.every((x) => sel.includes(x))
        ? sel.filter((x) => !g.includes(x))
        : [...new Set([...sel, ...g])],
    );
    return;
  }
  // a click that does not drag narrows the selection
  const narrow = !more && sel.includes(k) && sel.length > 1 ? deeper(k, sel.length) : null;
  if (!more && !narrow) {
    groupDepth = 1;
    select(expandToGroups([k]));
  }
  // a connector follows its two items: it is selected, never moved
  if (slot && "conn" in slot.dataset) return;
  const set = sel.map((x) => ({ slot: slotOf(x), r0: rectOf(x) }));
  drag = {
    set,
    box: union(set.map((m) => m.r0)),
    mode: e.target.dataset.c || "move",
    x0: e.clientX,
    y0: e.clientY,
    moved: false,
    narrow,
    // a press on a picture of a box's text drags the picture out of the flow, not the box
    pic: flowPicture(e.target) && e.target,
  };
  if (drag.pic) drag.r0 = vis(drag.pic);
}
/**
 * pointermove during a gesture: updates the live preview (moving, resizing, marquee, handle
 * point) without touching the deck; nothing is written until up().
 */
export function move(e) {
  if (!drag) return;
  if (!drag.moved && Math.abs(e.clientX - drag.x0) + Math.abs(e.clientY - drag.y0) < DRAG_START_PX)
    return; // a click, not a drag
  drag.moved = true;
  ui.closeMenu();
  if (drag.pt) return movePt(e);
  if (drag.marquee) {
    const a = point({ clientX: drag.x0, clientY: drag.y0 }),
      b = point(e);
    drag.box = {
      x: Math.min(a.x, b.x),
      y: Math.min(a.y, b.y),
      w: Math.abs(a.x - b.x),
      h: Math.abs(a.y - b.y),
    };
    frame(
      (drag.el ||= stage.appendChild(
        Object.assign(document.createElement("div"), { className: "marquee" }),
      )),
      drag.box,
    );
    return;
  }
  if (drag.pic) return movePicture(e);
  if (drag.mode !== "move" && drag.set.length === 1 && "rot" in drag.set[0].slot.dataset)
    return rotResize(e);
  const s = stageRect(),
    dx = ((e.clientX - drag.x0) / s.width) * 100,
    dy = ((e.clientY - drag.y0) / s.height) * 100,
    b = drag.box,
    r = { ...b },
    m = drag.mode;
  if (m === "move") {
    r.x += dx;
    r.y += dy;
  } else {
    if (m.includes("w")) {
      r.x += dx;
      r.w -= dx;
    }
    if (m.includes("e")) r.w += dx;
    if (m.includes("n")) {
      r.y += dy;
      r.h -= dy;
    }
    if (m.includes("s")) r.h += dy;
  }
  let f = snap(
    r,
    m,
    drag.set.map((x) => x.slot),
  );
  // a picture keeps its proportions unless Shift is held: the larger of the two scale factors,
  // anchored at the corner opposite the grabbed one
  if (m !== "move" && !e.shiftKey && drag.set.length === 1 && isPicture(drag.set[0].slot)) {
    const k = Math.max(f.w / b.w, f.h / b.h);
    f = {
      x: m.includes("w") ? b.x + b.w - b.w * k : b.x,
      y: m.includes("n") ? b.y + b.h - b.h * k : b.y,
      w: b.w * k,
      h: b.h * k,
    };
  }
  const pt = ptPerPct(),
    q = (v, axis) => (v * pt[axis]).toFixed(1),
    kx = f.w / b.w,
    ky = f.h / b.h;
  for (const o of drag.set) {
    // a flowing box gets a position on its first move
    if (!o.slot.classList.contains("placed")) o.slot.closest(".slide").append(o.slot);
    o.r = {
      x: round1(f.x + (o.r0.x - b.x) * kx),
      y: round1(f.y + (o.r0.y - b.y) * ky),
      w: round1(o.r0.w * kx),
      h: round1(o.r0.h * ky),
    };
    placeAt(o.slot, o.r);
    if (m !== "move") redraw(o.slot, o.r);
  }
  wire(SL());
  stage.querySelector(".multi") && frame(stage.querySelector(".multi"), f);
  // the same numbers as the position fields: points, on the rulers' centred axes
  const v = { x: round1(f.x) - 50, y: round1(f.y) - 50, w: round1(f.w), h: round1(f.h) };
  readout.textContent = `x ${q(v.x, "x")}  y ${q(v.y, "y")}  w ${q(v.w, "x")}  h ${q(v.h, "y")} pt`;
  readout.hidden = false;
  readout.style.left = e.clientX + 16 + "px";
  readout.style.top = e.clientY + 16 + "px";
  document.dispatchEvent(new Event("skyde-drag"));
}
// a flow picture dragged: a translucent copy follows the pointer (the picture is cut out of the
// text only on release); the guides show where it would land
function movePicture(e) {
  const s = stageRect(),
    r0 = drag.r0,
    f = snap(
      {
        ...r0,
        x: r0.x + ((e.clientX - drag.x0) / s.width) * 100,
        y: r0.y + ((e.clientY - drag.y0) / s.height) * 100,
      },
      "move",
      drag.set.map((x) => x.slot),
    );
  drag.drop = { x: round1(f.x), y: round1(f.y), w: round1(r0.w), h: round1(r0.h) };
  drag.el ||= stage.appendChild(
    Object.assign(drag.pic.cloneNode(), { className: "pic-ghost", style: "" }),
  );
  frame(drag.el, drag.drop);
}
// a shape redraws its SVG while it is dragged (the stored attributes have not changed yet)
const redraw = (slot, over) =>
  slot.item.shape &&
  slot
    .querySelector(":scope > .block > svg")
    ?.replaceWith(shape({ ...slot.item.opts, ...over }, slot.item.id)); // a shape follows the drag
// resize a rotated item
function rotResize(e) {
  // a rotated item resizes along its own axes: the opposite corner stays where it is on screen, x y
  // w h are re-derived (stage px, then %)
  const o = drag.set[0],
    th = (parseFloat(o.slot.item.opts.rotate) * Math.PI) / 180,
    cs = Math.cos(th),
    sn = Math.sin(th),
    r = o.r0,
    m = drag.mode,
    p = point(e),
    sx = m.includes("e") ? 1 : -1,
    sy = m.includes("s") ? 1 : -1;
  const rot = (x, y) => [x * cs - y * sn, x * sn + y * cs],
    W = r.w * PX_PER_PCT_X,
    H = r.h * PX_PER_PCT_Y,
    [fx, fy] = rot((-sx * W) / 2, (-sy * H) / 2),
    F = [r.x * PX_PER_PCT_X + W / 2 + fx, r.y * PX_PER_PCT_Y + H / 2 + fy];
  const dx = p.x * PX_PER_PCT_X - F[0],
    dy = p.y * PX_PER_PCT_Y - F[1],
    w = Math.max(2 * PX_PER_PCT_X, sx * (dx * cs + dy * sn)),
    h = Math.max(2 * PX_PER_PCT_Y, sy * (-dx * sn + dy * cs)),
    [cx, cy] = rot((sx * w) / 2, (sy * h) / 2);
  o.r = {
    x: round1((F[0] + cx - w / 2) / PX_PER_PCT_X),
    y: round1((F[1] + cy - h / 2) / PX_PER_PCT_Y),
    w: round1(w / PX_PER_PCT_X),
    h: round1(h / PX_PER_PCT_Y),
  };
  placeAt(o.slot, o.r);
  redraw(o.slot, o.r);
}
// drag a handle point (see handlePoints): line/arrow end -> x y w h flip, callout tail -> tail,
// rotation -> rotate (Shift snaps to 15 degrees), crop side -> crop plus the box; the result waits
// in drag.attrs until up()
function movePt(e) {
  // an end of a line / arrow (writes x y w h flip), the callout's tail tip (writes tail), the
  // rotation handle (rotate) or a crop side (crop x y w h)
  const d = drag,
    p = point({ clientX: e.clientX + d.grabX, clientY: e.clientY + d.grabY }),
    r = d.r0,
    o = d.slot.item.opts;
  if (d.pt === "rot") {
    const b = d.slot.getBoundingClientRect(),
      a =
        (Math.atan2(e.clientY - b.top - b.height / 2, e.clientX - b.left - b.width / 2) * 180) /
          Math.PI +
        90,
      v = ((Math.round(e.shiftKey ? Math.round(a / 15) * 15 : a) + 540) % 360) - 180;
    d.slot.style.rotate = v + "deg";
    d.attrs = { rotate: v ? String(v) : null };
    return;
  }
  if (d.pt[0] === "c") {
    // crop: dragging a side moves that edge of the box and cuts (or restores) that much of the
    // picture, so the rest stays where it is
    const c = (o.crop || "0,0,0,0").split(",").map(parseFloat),
      i = "ltrb".indexOf(d.pt[1]),
      hz = i % 2 === 0,
      far = i > 1,
      [pos, size] = hz ? [r.x, r.w] : [r.y, r.h],
      vis = 100 - c[hz ? 0 : 1] - c[hz ? 2 : 3],
      q = hz ? p.x : p.y;
    const dx = Math.max(
      far ? 4 - size : (-c[i] * size) / vis,
      Math.min(far ? (c[i] * size) / vis : size - 4, q - (far ? pos + size : pos)),
    );
    c[i] += ((far ? -dx : dx) * vis) / size;
    const g = {
      ...r,
      ...(hz
        ? { x: far ? r.x : r.x + dx, w: size + (far ? dx : -dx) }
        : { y: far ? r.y : r.y + dx, h: size + (far ? dx : -dx) }),
    };
    d.attrs = {
      crop: c.some((v) => v > 0.05) ? c.map(round1).join(",") : null,
      x: round1(g.x),
      y: round1(g.y),
      w: round1(g.w),
      h: round1(g.h),
    };
    placeAt(d.slot, g);
    cropImg(d.slot.querySelector(".block"), d.attrs.crop);
    return;
  }
  if (d.pt === "tail") {
    const t = [((p.x - r.x) / r.w) * 100, ((p.y - r.y) / r.h) * 100].map(round1);
    d.attrs = { tail: t.join(",") };
    d.h.style.left = t[0] + "%";
    d.h.style.top = t[1] + "%";
    return redraw(d.slot, d.attrs);
  }
  const fh = /h/.test(o.flip || ""),
    fv = /v/.test(o.flip || ""),
    a = { x: fh ? r.x + r.w : r.x, y: fv ? r.y + r.h : r.y },
    b = { x: fh ? r.x : r.x + r.w, y: fv ? r.y : r.y + r.h };
  const [s, t] = d.pt === "a" ? [p, b] : [a, p],
    g = {
      x: Math.min(s.x, t.x),
      y: Math.min(s.y, t.y),
      w: Math.abs(s.x - t.x),
      h: Math.abs(s.y - t.y),
    };
  d.attrs = {
    x: round1(g.x),
    y: round1(g.y),
    w: round1(g.w),
    h: round1(g.h),
    flip: (s.x > t.x ? "h" : "") + (s.y > t.y ? "v" : "") || null,
  };
  placeAt(d.slot, g);
  redraw(d.slot, d.attrs);
}
/**
 * pointerup: commit the gesture as ONE edit (rects, handle attributes or marquee selection) and
 * clear the preview state.
 */
export function pointerUp() {
  if (!drag) return;
  const d = drag;
  drag = null;
  clearGuides();
  readout.hidden = true;
  d.el?.remove();
  if (d.pt) {
    if (d.attrs) app.edit((t) => E.setAttrs(t, app.cur(), keyOf(d.slot), d.attrs));
    return;
  }
  if (d.pic && d.moved) {
    const index = flowPictures().indexOf(d.pic);
    app.edit((t) => E.popOutPicture(t, app.cur(), index, d.drop));
    return;
  }
  if (d.marquee) {
    if (d.moved)
      select(
        expandToGroups(
          [...stage.querySelectorAll(".slot:not(.lbox)")]
            .filter((s) => overlaps(vis(s), d.box))
            .map(keyOf),
        ),
      );
  } else if (d.moved) setRects(d.set.map((o) => [keyOf(o.slot), o.r]));
  else if (d.narrow) select(d.narrow);
}

// --- inline text: a textarea with the Markdown over the box; Esc, Enter or click-away commits,
// Shift+Enter is a newline
/**
 * Open the inline Markdown textarea over element `el` with text `md`; `commit(newText)` runs
 * when it closes with a changed value. `el` is the element (or the list of elements) the text
 * covers, hidden meanwhile. `kind` is "block", "title" or "box" (a layout box: the textarea takes
 * the place of its slot `slot`); `slot` the item's slot. Blur commits unless focus moved to the
 * format bar.
 */
export function open(el, md, commit, kind, slot) {
  const els = [].concat(el),
    r = rect(kind === "box" ? slot : els[0]),
    cs = getComputedStyle(els[0]),
    fit = () => {
      editArea.style.height = "0";
      editArea.style.height = editArea.scrollHeight + "px";
    };
  editArea = Object.assign(document.createElement("textarea"), {
    className: "inline",
    value: md,
    spellcheck: false,
  });
  Object.assign(editArea.style, {
    left: r.x + "%",
    top: r.y + "%",
    width: Math.max(r.w, 12) + "%",
    font: cs.font,
    color: cs.color,
    textAlign: cs.textAlign,
  });
  const me = editArea;
  me.done = () => {
    for (const x of els) x.style.visibility = "";
    if (me.value !== md) commit(me.value);
  };
  Object.assign(editArea, { kind, box: kind === "box" ? undefined : slot, md, fit });
  editArea.oninput = fit;
  editArea.onblur = (e) => {
    if (!e.relatedTarget?.closest?.("#fmt")) done();
  }; // the format bar must not commit the text
  stage.append(editArea);
  for (const x of els) x.style.visibility = "hidden";
  fit();
  editArea.focus();
  editArea.setSelectionRange(md.length, md.length);
  ui.syncFormat();
}
/** Close the inline text editor without committing what was typed. */
export function cancel() {
  if (editArea) editArea.value = editArea.md;
  done();
}
/** Close the inline text editor, committing a changed text. */
export function done() {
  if (!editArea) return;
  const t = editArea;
  editArea = null;
  t.remove();
  t.done();
  ui.syncFormat();
}
// double-click: edit a block's text, pick an icon, edit a table in the grid, enter crop mode on a
// lone picture, or edit the slide title
export function dbl(e) {
  if (!editing() || editArea) return;
  const piece = !tplLayout() && templatePieceUnder(e.target);
  if (piece) return ui.editTemplatePiece(piece); // a template piece: its editor is Edit template
  const slot = e.target.closest(".slot") || boxUnder(e.target),
    cur = app.cur(),
    h = [...stage.querySelectorAll(".slide :is(h1, h2, h3)")].find((x) => !x.closest(".slot"));
  if (slot?.classList.contains("lbox")) editBox(slot);
  else if (slot?.dataset.block !== undefined && slot.item.icon) pickIcon(slot);
  else if (slot?.dataset.block !== undefined && e.target.closest("table"))
    editTable(slot, e.target.closest("table"), e);
  else if (slot && isPicture(slot)) {
    cropKey = keyOf(slot);
    select(cropKey);
  } // a lone picture: crop mode (Enter / Esc leave it)
  else if (slot?.dataset.block !== undefined) editBlock(slot);
  else if (!slot && h && h.contains(e.target) && E.titleOf(app.deck().text, cur) !== null)
    open(
      h,
      E.titleOf(app.deck().text, cur),
      (v) => app.edit((t) => E.setTitle(t, cur, v)),
      "title",
    );
}
// the grid editor for the clicked table; one app.edit = one undo step
function editTable(slot, tbl, e) {
  // the grid editor for the clicked table; one app.edit = one undo step
  const i = [...slot.querySelectorAll(".block table")].indexOf(tbl),
    t = E.tables(slot.item.text)[i],
    id = slot.item.id,
    cur = app.cur();
  if (t)
    tableGrid(t, { x: e.clientX, y: e.clientY }, (rows, align) =>
      app.edit((x) => E.setMarkdown(x, cur, id, E.setTable(slot.item.text, i, rows, align))),
    );
}
/** The icon picker, anchored on the icon item `slot`, that names the item's icon. */
const pickIcon = (slot) =>
  host.ui.picker(slot, (name) => app.edit((t) => E.setAttrs(t, app.cur(), slot.item.id, { name })));
/**
 * Start inline editing of a layout box slot: the title through its own edit, the other boxes with
 * the Markdown of their region. Enter or a click away commits, Esc cancels.
 */
function editBox(slot) {
  const role = slot.item.role,
    cur = app.cur(),
    unit = stage.querySelector(`.slide [data-box="${role}"]`);
  if (tplLayout()) {
    // the footer text is the deck's: edited in place; the other pieces have none of their own
    if (role === "footer")
      open(
        unit,
        app.deck().meta.footer || "",
        (v) => app.edit((t) => E.setSlideKeys(t, 0, { footer: v.trim() || null })),
        "box",
        slot,
      );
    return;
  }
  if (role === "title") {
    const h = unit.matches("h1, h2, h3") ? unit : unit.querySelector("h1, h2, h3");
    open(
      h,
      E.titleOf(app.deck().text, cur),
      (v) => app.edit((t) => E.setTitle(t, cur, v)),
      "title",
    );
    return;
  }
  const md = E.boxText(app.deck().text, cur, role);
  if (md !== null)
    open(bodyParts(unit), md, (v) => app.edit((t) => E.setBoxText(t, cur, role, v)), "box", slot);
}
/** Start inline editing of a block slot. */
export function editBlock(slot) {
  const id = slot.item.id,
    cur = app.cur();
  open(
    slot.querySelector(".block"),
    slot.item.text,
    (v) => app.edit((t) => E.setMarkdown(t, cur, id, v)),
    "block",
    slot,
  );
}

// pointer event -> {x, y} in percent of the stage
export const point = (e) => {
  const s = stageRect();
  return { x: ((e.clientX - s.left) / s.width) * 100, y: ((e.clientY - s.top) / s.height) * 100 };
};

// --- copy / cut / paste / duplicate: the items' source, on an internal clipboard and as system
// clipboard text
/** Delete the selected items (ids are named first so outputs stay attached). */
export const deleteSelection = () => {
  const layout = tplLayout();
  if (layout) {
    // while a template is edited, Delete hides the selected pieces
    const hide = sel.map(pieceOf).filter(Boolean);
    app.edit((t) => hide.reduce((t, p) => E.setTemplate(t, layout, p, "hidden"), t));
    return;
  }
  // a layout box has nothing to delete; the gauges overlay is removed with its deck key
  const ks = sel.filter((k) => !k.startsWith("box:") && k !== GAUGES_OVERLAY),
    overlay = sel.includes(GAUGES_OVERLAY);
  select(null);
  app.edit((t) => {
    const rest = ks.reduce((t, k) => E.deleteItem(t, app.cur(), k), t);
    return overlay ? E.setGauges(rest, null) : rest;
  }, true);
};
// paste item source (with fresh ids, shifted by dx %) and select the new items
export function paste(src, dx) {
  let ids = [];
  app.edit((t) => {
    const r = E.pasteItems(t, app.cur(), src, dx);
    ids = r.ids;
    return r.text;
  });
  select(ids);
}
// copy / cut / paste events: items go through the internal clipboard and as text; a pasted image
// file becomes an image block
export function clipboard(e) {
  if (!editing() || e.target.closest?.(".cm-editor, input, textarea")) return;
  if (e.type === "paste") {
    const f = e.clipboardData.files[0],
      t = e.clipboardData.getData("text/plain"),
      src = /^\s*(:::|```\{)/.test(t) ? t : clip?.src;
    if (f) ui.addImage(f);
    else if (src) {
      e.preventDefault();
      pasteSrc(src);
    }
    return;
  }
  if (tplLayout() && sel.some(pieceOf)) {
    e.preventDefault();
    if (e.type === "copy") copyPiece(); // a template piece is never cut
    return;
  }
  const src = copySel();
  if (!src) return;
  e.clipboardData.setData("text/plain", src);
  e.preventDefault();
  if (e.type === "cut") deleteSelection();
}
/**
 * Paste item source from the internal clipboard or text; repeated pastes on the same slide are
 * offset by 2 % each.
 */
export const pasteSrc = (src) =>
  // +2 % each time on the slide it came from
  paste(src, src === clip?.src && clip.slide === app.cur() ? 2 * ++pasteCount : 0);
// remember the selection's source on the internal clipboard
function copySel() {
  const src = sel.length && E.copyItems(app.text(), app.cur(), sel);
  if (src) {
    clip = { src, slide: app.cur() };
    pasteCount = 0;
  }
  return src;
}
// Copy the selected template piece while Edit template is on: a picture goes to the system
// clipboard as a PNG of its natural size, a text piece as its text. True when a piece was copied.
function copyPiece() {
  const role = tplLayout() && sel.map(pieceOf).find(Boolean),
    unit = role && stage.querySelector(`.slide [data-box="${role}"]`);
  if (!unit) return false;
  const img = unit.matches("img") ? unit : unit.querySelector("img");
  if (!img) {
    toClipboard(unit.textContent.trim());
    return true;
  }
  const canvas = document.createElement("canvas");
  canvas.width = img.naturalWidth || img.width;
  canvas.height = img.naturalHeight || img.height;
  canvas.getContext("2d").drawImage(img, 0, 0, canvas.width, canvas.height);
  canvas.toBlob((png) =>
    navigator.clipboard?.write([new ClipboardItem({ "image/png": png })]).then(
      () => app.toast("Copied"),
      () => {},
    ),
  );
  return true;
}
/**
 * Copy the selection to the internal and the system clipboard; returns its source, or falsy when
 * nothing is selected.
 */
export const copy = () => {
  if (copyPiece()) return true;
  const src = copySel();
  if (src) toClipboard(src);
  return src;
};
/** Copy the selection, then delete it. */
export const cut = () => copy() && deleteSelection();
/** Paste what the internal clipboard holds, if anything. */
export const pasteClip = () => clip && pasteSrc(clip.src);
/** Write text to the system clipboard and toast. */
export const toClipboard = (t) =>
  navigator.clipboard?.writeText(t).then(
    () => app.toast("Copied"),
    () => {},
  );
/** Duplicate the selection, offset by 2 %. */
export const duplicateSelection = () => {
  let ids = [];
  app.edit((t) => {
    const r = E.pasteItems(t, app.cur(), E.copyItems(t, app.cur(), sel), 2);
    ids = r.ids;
    return r.text;
  });
  select(ids);
};

/** The "Format background" menu item: opens the background panel with nothing selected. */
export const bgItem = {
  label: "Format background\u2026",
  run: () => {
    select(null);
    ui.openPanel("bg");
  },
};
/**
 * Callbacks into the feature modules (format bar, menus, panels, insert, canvas tools), which
 * import this module: set once by editor.js `init`.
 */
export const ui = {};
/**
 * Bind the editor to the page's `app` hooks and the #stage element, and create the drag read-
 * out.
 */
export function attach(a, stageEl) {
  app = a;
  stage = stageEl;
  readout = Object.assign(document.createElement("div"), { id: "readout", hidden: true });
  document.body.append(readout);
}
/** Start the connector tool: the next two clicks pick the source and the target item. */
export function startConnector() {
  connecting = 1;
  app.toast("Click the source item");
}
/** Leave the connector tool. */
export function cancelConnector() {
  connecting = 0;
}
/** Leave crop mode. */
export function leaveCrop() {
  cropKey = null;
}
/** After a stage render: forget a text box the render removed. */
export function forgetStaleState() {
  if (editArea && !editArea.isConnected) editArea = null;
}
