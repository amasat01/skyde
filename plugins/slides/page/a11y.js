// Deck checks shared by the page and tools/deck.mjs: pure functions over a parsed deck (see
// deck.js): accessibility (`audit`, used by panes.js) and the whole `check` of tools/deck.mjs.
// Reads no DOM and no S state.
import { itemId, items, opacityOf, parse, place, offstage } from "./deck.js";
import { host } from "./host.js";
// every item of a slide, across its regions
const all = (sl) => Object.values(sl.regions).flat();

/**
 * Findings from the source: [{slide, id, kind: "alt" | "contrast", text}]. Contrast is literal
 * colours only (an item's `color` against the slide's `background`).
 */
export function audit(d) {
  const out = [],
    { MIN, parseHex, ratio } = host.ui.colour;
  d.slides.forEach((sl, slide) => {
    const bg = parseHex(sl.meta.background);
    for (const it of all(sl)) {
      const id = it.type === "md" ? null : itemId(it),
        fg = parseHex(it.opts?.color);
      for (const m of (it.text || "").matchAll(/!\[\]\(([^)]*)\)|<img(?![^>]*\balt=)[^>]*>/g))
        out.push({
          slide,
          id,
          kind: "alt",
          text: `image without alt text${m[1] ? ` (${m[1]})` : ""}`,
        });
      if (fg && bg && ratio(fg, bg) < MIN)
        out.push({
          slide,
          id,
          kind: "contrast",
          text: `text contrast ${ratio(fg, bg).toFixed(1)}:1, below ${MIN}:1`,
        });
    }
  });
  return out;
}
/** Reading order of a slide: its items in source order, with the z they stack at. */
export const order = (sl) =>
  items(sl).map((it) => ({ id: itemId(it), kind: it.type, z: it.opts?.z ?? null }));
// the deck and slide keys, the item attributes, and the animation and emphasis names the page knows
const KEYS = new Set(
  (
    "template template_mode template_python template_footer template_header title footer header " +
    "logo page_numbers cells plots prerun env_file loop share qr hide time transition section " +
    "summary layout background background-size text mermaid style"
  ).split(" "),
);
const KNOWN = new Set(
  (
    "id x y w h show style step build highlight run timeout bg border radius code-size z group " +
    "kind fill stroke width dash opacity flip tail size color font align valign bold italic " +
    "underline strike channel fit port rotate crop anim emph path from to route base var min " +
    "max options value runs label name morph-from d eye eye-color fg logo logo-size frame " +
    "fade-in url " +
    "margin look curve palette line"
  ).split(" "),
);
const ANIM = new Set("fade fly-left fly-right fly-up zoom wipe".split(" ")),
  EMPH = new Set(["pulse", "grow", "dim"]);
/**
 * What `tools/deck.mjs check` reports for a deck text: [{slide (from 0), id?, warning | info}] for
 * unknown keys and attributes, bad values, duplicate ids, skipped steps and the `audit` findings;
 * with `withOrder` also each slide's reading order as info.
 */
export function check(text, withOrder) {
  const out = [],
    seen = new Map(),
    d = parse(text),
    cellIds = new Set(d.cells.map((c) => c.id));
  d.slides.forEach((sl, i) => {
    for (const k of Object.keys(sl.meta))
      if (!KEYS.has(k))
        out.push({ slide: i, warning: `unknown ${i ? "slide" : "deck"} key "${k}"` });
    const steps = new Set(),
      here = new Set(items(sl).map(itemId));
    for (const it of items(sl)) {
      const id = itemId(it),
        at = { slide: i, id },
        o = it.opts || {},
        r = place(it);
      if (seen.has(id))
        out.push({ ...at, warning: `duplicate id (also on slide ${seen.get(id)})` });
      else seen.set(id, i);
      for (const k of Object.keys(o))
        if (!KNOWN.has(k)) out.push({ ...at, warning: `unknown attribute "${k}"` });
      if (offstage(r))
        out.push({ ...at, info: "on the pasteboard (outside the slide: never drawn)" });
      else if (
        (r && [r.x, r.y, r.w, r.h].some((v) => v < 0)) ||
        (r && (r.x + (r.w || 0) > 100.05 || r.y + (r.h || 0) > 100.05))
      )
        out.push({ ...at, warning: "rect outside 0..100" });
      if (o.anim && !ANIM.has(o.anim)) out.push({ ...at, warning: `unknown anim "${o.anim}"` });
      if (o.emph && !EMPH.has(o.emph)) out.push({ ...at, warning: `unknown emph "${o.emph}"` });
      if (o.route && !/^(straight|elbow)$/.test(o.route))
        out.push({ ...at, warning: `unknown route "${o.route}"` });
      if (o.opacity !== undefined && opacityOf(o.opacity) === null)
        out.push({ ...at, warning: `opacity "${o.opacity}" is not a percentage from 0 to 100` });
      if (o.rotate && isNaN(parseFloat(o.rotate)))
        out.push({ ...at, warning: `rotate "${o.rotate}" is not a number` });
      if (o.crop && o.crop.split(",").length !== 4)
        out.push({ ...at, warning: "crop needs four numbers: l,t,r,b" });
      for (const k of o.kind === "connector" ? ["from", "to"] : o.path ? ["path"] : [])
        if (!here.has(o[k]))
          out.push({ ...at, warning: `${k} "${o[k]}" is not an item of this slide` });
      if (it.type === "output" && !cellIds.has(it.for))
        out.push({ ...at, warning: `output of missing cell "${it.for}"` });
      if (o.step) steps.add(parseInt(o.step, 10));
    }
    const top = Math.max(0, ...steps);
    for (let s = 1; s < top; s++)
      if (!steps.has(s))
        out.push({
          slide: i,
          warning: `step ${s} is skipped (steps ${[...steps].sort((a, b) => a - b).join(", ")})`,
        });
  });
  for (const f of audit(d))
    out.push({ slide: f.slide, ...(f.id && { id: f.id }), warning: f.text });
  if (withOrder)
    d.slides.forEach((sl, i) =>
      out.push({
        slide: i,
        info:
          "reading order: " +
          order(sl)
            .map((o) => o.id + (o.z ? ` (z ${o.z})` : ""))
            .join(", "),
      }),
    );
  return out;
}
