// Arrange and style items: align, distribute, z-order, group, appear (steps, effects) and
// cell-style menu entries, as menu item lists. Imported by editor.js, find.js, format.js, menus.js
// and panes.js. Works on the editor's selection (sel) in percent-of-stage rects; every command is
// one app.edit over the whole selection, so one undo step. No S state.
import * as E from "./edit.js";
import {
  rectOf,
  app,
  groupOf,
  overlaps,
  keyOf,
  sel,
  setRects,
  slotOf,
  top,
  union,
  stage,
} from "./editcore.js";
import { host } from "./host.js";

// --- arrange: order, align, distribute, group, appear; each command is one app.edit over the whole
// selection (a group counts as one object) the selection as movable units: members of one group
// count as one object, with their union rect
function units() {
  const m = new Map();
  for (const k of sel) {
    const u = top(k) ? "g" + top(k) : k;
    m.set(u, [...(m.get(u) || []), k]);
  }
  return [...m.values()].map((keys) => ({ keys, r: union(keys.map(rectOf)) }));
}
// move units by {x, y} deltas (percent), as one rect update for all their members
const shift = (moves) =>
  setRects(
    moves.flatMap(([u, d]) =>
      u.keys.map((k) => {
        const r = rectOf(k);
        return [k, { x: r.x + (d.x || 0), y: r.y + (d.y || 0), w: r.w, h: r.h }];
      }),
    ),
  );
// align name -> [axis, fraction of the free space]: 0 = start edge, 0.5 = centre, 1 = end edge
const ALIGN = {
  left: ["x", 0],
  center: ["x", 0.5],
  right: ["x", 1],
  top: ["y", 0],
  middle: ["y", 0.5],
  bottom: ["y", 1],
};
/**
 * Align the selection to its own bounds, or to the slide when it is a single item. `a` is a key
 * of ALIGN.
 */
export function align(a) {
  // to the selection's bounds, or to the slide for one item
  const us = units(),
    b = us.length > 1 ? union(us.map((u) => u.r)) : { x: 0, y: 0, w: 100, h: 100 },
    [ax, f] = ALIGN[a],
    sz = ax === "x" ? "w" : "h";
  shift(us.map((u) => [u, { [ax]: b[ax] + (b[sz] - u.r[sz]) * f - u.r[ax] }]));
}
// spread the units so the gaps between them are equal, first and last staying put; `ax` is "x" or
// "y"
function distribute(ax) {
  // equal gaps between the first and the last
  const us = units().sort((p, q) => p.r[ax] - q.r[ax]),
    sz = ax === "x" ? "w" : "h",
    last = us.at(-1).r,
    gap =
      (last[ax] + last[sz] - us[0].r[ax] - us.reduce((n, u) => n + u.r[sz], 0)) / (us.length - 1);
  let at = us[0].r[ax];
  shift(
    us.map((u) => {
      const d = at - u.r[ax];
      at += u.r[sz] + gap;
      return [u, { [ax]: d }];
    }),
  );
}
/**
 * Change z-order: `how` is front | back | fwd | bwd. Renormalises z to 1..n; forward/backward
 * swap past the nearest overlapping item that is not selected.
 */
export function order(how) {
  // z: renormalised to 1..n over the placed items; forward / backward swap with the nearest
  // overlapping neighbour
  const current = [...stage.querySelectorAll(".slot.placed")]
      .sort((a, b) => (+a.item.opts.z || 1) - (+b.item.opts.z || 1))
      .map(keyOf),
    selected = new Set(sel),
    stacking = [...current];
  if (how === "front" || how === "back") {
    const [a, b] = [
      stacking.filter((k) => selected.has(k)),
      stacking.filter((k) => !selected.has(k)),
    ];
    stacking.splice(0, stacking.length, ...(how === "front" ? [...b, ...a] : [...a, ...b]));
  } else {
    const d = how === "fwd" ? 1 : -1;
    for (const k of d > 0 ? [...stacking].reverse() : [...stacking])
      if (selected.has(k)) {
        let j = stacking.indexOf(k) + d;
        while (
          stacking[j] !== undefined &&
          (selected.has(stacking[j]) || !overlaps(rectOf(k), rectOf(stacking[j])))
        )
          j += d;
        if (stacking[j] !== undefined) {
          stacking.splice(stacking.indexOf(k), 1);
          stacking.splice(j, 0, k);
        }
      }
  }
  if (stacking.every((k, i) => k === current[i])) return;
  app.edit((t) =>
    stacking.reduce(
      (t, k, i) =>
        +slotOf(k).item.opts.z === i + 1 ? t : E.setAttrs(t, app.cur(), k, { z: String(i + 1) }),
      t,
    ),
  );
}
/** Set attributes `kv` (null removes) selected every selected item; `only` limits it to blocks. */
export const tag = (kv, only) =>
  app.edit((t) =>
    sel
      .filter((k) => !only || slotOf(k).dataset.block !== undefined)
      .reduce((t, k) => E.setAttrs(t, app.cur(), k, kv), t),
  );
/** Group the selection under a new id; an existing group is nested inside it. */
export const group = () =>
  app.edit((t) => {
    const g = E.newId(t, "g");
    return sel.reduce(
      (t, k) => E.setAttrs(t, app.cur(), k, { group: groupOf(k) ? g + "/" + groupOf(k) : g }),
      t,
    );
  }); // groups inside the selection nest
/** Remove the outermost group level of each selected item. */
export const ungroup = () =>
  app.edit((t) =>
    sel.reduce(
      (t, k) =>
        groupOf(k)
          ? E.setAttrs(t, app.cur(), k, { group: groupOf(k).split("/").slice(1).join("/") || null })
          : t,
      t,
    ),
  ); // one level
/** Menu items for Arrange: order, align, distribute and (with `grouping`) group/ungroup. */
export function arrangeItems(grouping = true) {
  const a = (label, run, off) => ({ label, run, off }),
    us = units().length;
  return [
    a("Bring to front", () => order("front")),
    a("Bring forward", () => order("fwd")),
    a("Send backward", () => order("bwd")),
    a("Send to back", () => order("back")),
    "-",
    ...Object.keys(ALIGN).map((x) => a("Align " + x, () => align(x))),
    "-",
    a("Distribute horizontally", () => distribute("x"), us < 3),
    a("Distribute vertically", () => distribute("y"), us < 3),
    ...(grouping
      ? ["-", a("Group", group, sel.length < 2), a("Ungroup", ungroup, !sel.some(groupOf))]
      : []),
  ];
}
/** Keys of the selected code cells. */
export const cellKeys = () => sel.filter((k) => slotOf(k).dataset.for !== undefined);
/** The "Show code while presenting" toggle item for the selected cells. */
export const showItem = () => {
  const cs = cellKeys(),
    shown = cs.every((k) => slotOf(k).item.opts.show !== "none");
  return {
    label: "Show code while presenting",
    on: shown,
    off: !cs.length,
    run: () =>
      app.edit((t) =>
        cs.reduce((t, k) => E.setAttrs(t, app.cur(), k, { show: shown ? "none" : null }), t),
      ),
  };
};
/** The toggle item "Fade in new output" for the selected cells and {output} boxes. */
export const fadeInItem = () => {
  const ks = sel.filter((k) => ["for", "output"].some((d) => slotOf(k).dataset[d] !== undefined)),
    on = ks.length > 0 && ks.every((k) => slotOf(k).item.opts["fade-in"] === "true");
  return {
    label: "Fade in new output",
    on,
    off: !ks.length,
    run: () =>
      app.edit((t) =>
        ks.reduce((t, k) => E.setAttrs(t, app.cur(), k, { "fade-in": on ? null : true }), t),
      ),
  };
};
/**
 * Menu items for when and how the selection appears: with the slide, on click N, item by item,
 * entrance and emphasis effects.
 */
export function appearItems(show = true) {
  const os = sel.map((k) => slotOf(k).item.opts),
    n = Math.max(0, ...[...stage.querySelectorAll(".slot")].map((s) => +s.item.opts.step || 0)),
    on = (v) => os.every((o) => (+o.step || 0) === v && !o.build);
  const fx = (label, key, vs) => ({
    label,
    sub: vs.map(([l, v]) => ({
      label: l,
      on: os.every((o) => (o[key] || null) === v),
      run: () => tag({ [key]: v }),
    })),
  }); // entrance / emphasis: played when the item's step is reached
  const a = (label, v, kv, only) => ({
    label,
    on: v !== undefined && on(v),
    run: () => tag(kv, only),
    off: only && !sel.some((k) => slotOf(k).dataset.block !== undefined),
  });
  return [
    a("With the slide", 0, { step: null, build: null }),
    ...Array.from({ length: n + 1 }, (_, i) =>
      a(`On click ${i + 1}`, i + 1, { step: String(i + 1) }),
    ),
    a("Items one by one", undefined, { build: "items" }, true),
    "-",
    fx("Effect", "anim", [
      ["None", null],
      ["Fade", "fade"],
      ["Fly in left", "fly-left"],
      ["Fly in right", "fly-right"],
      ["Fly in up", "fly-up"],
      ["Zoom", "zoom"],
      ["Wipe", "wipe"],
    ]),
    fx("Emphasis", "emph", [
      ["None", null],
      ["Pulse", "pulse"],
      ["Grow", "grow"],
      ["Dim", "dim"],
    ]),
    ...(show ? ["-", showItem(), fadeInItem()] : []),
  ];
}
// cell style: a limited set (the syntax colours never change); absent = today's look
/** Capitalise a menu value and split a trailing digit: "accent2" -> "Accent 2". */
export const CAP = (v) => v.replace(/^./, (c) => c.toUpperCase()).replace(/(\d)$/, " $1");
/** The code sizes (px) the menu and the format pane offer for a cell. */
export const CODE_SIZES = ["18", "22", "26", "30", "36", "44"];
/** Write the attributes `kv` (null removes one) on every selected cell: one undo step. */
export const setCellStyle = (kv) =>
  app.edit((t) => cellKeys().reduce((t, k) => E.setAttrs(t, app.cur(), k, kv), t));
/**
 * Menu items for the selected cells' look (background, border, corners, code size); a null
 * attribute means the default.
 */
export function cellStyleItems() {
  const cs = cellKeys(),
    o = cs[0] ? slotOf(cs[0]).item.opts : {},
    off = !cs.length,
    set = setCellStyle;
  const opt = (key, vals, dflt, label = CAP) =>
    vals.map((v) => ({
      label: label(v),
      on: (o[key] || dflt) === v,
      off,
      run: () => set({ [key]: v === dflt ? null : v }),
    }));
  return [
    {
      label: "Background",
      sub: opt(
        "bg",
        [
          "panel",
          "transparent",
          "lighter",
          "darker",
          ...[1, 2, 3, 4, 5, 6].map((n) => "accent" + n),
        ],
        "panel",
      ),
    },
    { label: "Border", sub: opt("border", ["none", "subtle", "accent"]) },
    { label: "Corners", sub: opt("radius", ["square", "rounded"]) },
    {
      label: "Code size",
      sub: [
        ...opt("code-size", CODE_SIZES, undefined, (v) => v + " px"),
        { label: "Default", off, run: () => set({ "code-size": null }) },
      ],
    },
  ];
}
