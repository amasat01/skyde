// Deck parser + splice serialiser (Slidev frontmatter/::regions:: + MyST code-cell). Pure; runs in
// the browser and in node (tools/deck.mjs). The deck is plain text. parse() never rewrites it:
// every item records its byte offsets (spans), and edit.js changes the deck by splicing those
// offsets, so bytes the app does not understand survive untouched. Imported by almost every module;
// touches no DOM and no S state.
const MASTER = [
    "footer",
    "header",
    "logo",
    "page_numbers",
    "template_footer",
    "template_header",
    "qr",
    "template_background",
  ],
  BLOCK = /^:::\s*(block|shape|icon)\b\s*(?:\{([^}]*)\})?\s*$/,
  CLOSE = /^:::\s*$/;
/**
 * One attribute token: a quoted string, or a value that may hold one level of parentheses with
 * spaces, e.g. fg=linear-gradient(90deg, red, blue).
 */
export const ATTR = /(?:[^\s"(]|"[^"]*"|\((?:[^()]|\([^()]*\))*\)|\()+/g;
// "key=value" or key="quoted value" -> [key, value]; null for a bare word
const pair = (w) => {
  const m = /^([\w-]+)=(.*)$/.exec(w);
  return m && [m[1], m[2].replace(/^"(.*)"$/, "$1")];
};
/** `key=value key="two words"` attributes of a string as an object (bare words ignored). */
export const parseAttrs = (s) =>
  Object.fromEntries(
    String(s || "")
      .match(ATTR)
      ?.map(pair)
      .filter(Boolean) || [],
  );
/**
 * The inverse of parseAttrs: `key=value` pairs joined by spaces, skipping empty values (values
 * with spaces are not quoted here; edit.js quotes when it writes).
 */
export const formatAttrs = (o) =>
  Object.entries(o)
    .filter(([, v]) => v)
    .map(([k, v]) => `${k}=${v}`)
    .join(" ");
/**
 * Split `s` at commas that are not inside parentheses (colour stops such as rgb(1, 2, 3) contain
 * commas). Used for gradients in qrstyle.js and export.js.
 */
export const splitTopLevel = (s) => {
  const out = [];
  let depth = 0,
    cur = "";
  for (const ch of s) {
    if (ch === "(") depth++;
    if (ch === ")") depth--;
    if (ch === "," && !depth) {
      out.push(cur.trim());
      cur = "";
    } else cur += ch;
  }
  return [...out, cur.trim()];
};
const SEP = /^---\s*$/,
  KV = /^([A-Za-z_][\w-]*):\s*(.*)$/,
  OPEN = /^(`{3,})(.*)$/,
  REGION = /^::([\w-]+)::\s*$/;

// split text into lines with their byte offsets {s, e, t} (t has no trailing \r); offsets are what
// edit.js splices by
function split(text) {
  const out = [];
  let i = 0;
  while (i < text.length) {
    let j = text.indexOf("\n", i);
    if (j < 0) j = text.length;
    out.push({ s: i, e: j, t: text.slice(i, j).replace(/\r$/, "") });
    i = j + 1;
  }
  return out;
}
// frontmatter lines (a..b of L) -> {key: value}
const kv = (L, a, b) =>
  Object.fromEntries(
    L.slice(a, b)
      .map((l) => KV.exec(l.t))
      .map((m) => [m[1], m[2].trim().replace(/^(["'])(.*)\1$/, "$2")]),
  ); // a quoted value ("#fff") reads as its content
// a line that closes a code fence opened with `n` backticks (a fence closes on at least as many)
const closes = (t, n) => {
  const m = /^(`{3,})\s*$/.exec(t);
  return !!m && m[1].length >= n;
};

/**
 * Parse deck text into {text, meta, slides, cells, blocks}; every item keeps its source offsets
 * for splicing.
 */
export function parse(text) {
  const L = split(text),
    cells = [],
    slides = [],
    blocks = [];
  // a `---` at k opens a flat key: value block closed by another `---`: return the closing index,
  // else -1
  const fmEnd = (k) => {
    if (!L[k] || !SEP.test(L[k].t)) return -1;
    for (let j = k + 1; j < L.length; j++) {
      if (SEP.test(L[j].t)) return j > k + 1 ? j : -1;
      if (!KV.test(L[j].t)) return -1;
    }
    return -1;
  };
  // meta: deck frontmatter; sm: the current slide's; fence: length of the open code fence (0 =
  // none); hd: offset where the current slide's head starts
  let meta = {},
    start = 0,
    sm = {},
    fence = 0,
    hd = 0; // hd: offset where the current slide's head (separator + frontmatter) starts
  // the first `---` block, when it holds only key: value lines, is frontmatter
  const e0 = fmEnd(0);
  if (e0 > 0) {
    meta = sm = kv(L, 1, e0);
    start = e0 + 1;
  } // like Slidev, the deck frontmatter is slide 1's too
  // pass 1: cut the text into slide ranges at `---` lines outside code fences (fences are skipped
  // so a `---` in code is not a separator)
  const ranges = [];
  for (let j = start; j <= L.length; j++) {
    const t = j < L.length ? L[j].t : null;
    if (t !== null && fence) {
      if (closes(t, fence)) fence = 0;
      continue;
    }
    if (t !== null && !SEP.test(t)) {
      const m = OPEN.exec(t);
      if (m) fence = m[1].length;
      continue;
    }
    ranges.push({ a: start, b: j, meta: sm, h: hd });
    if (t === null) break;
    const fe = fmEnd(j);
    hd = L[j].s;
    if (fe > 0) {
      sm = kv(L, j + 1, fe);
      start = fe + 1;
      j = fe;
    } else {
      sm = {};
      start = j + 1;
    }
  }
  // pass 2: parse each range into a slide; assign ids to cells and blocks that have none (c1, c2..,
  // b1, b2.., skipping taken ones)
  for (const r of ranges) {
    // blank trailing slide
    if (r.a >= r.b && !Object.keys(r.meta).length && slides.length) continue;
    slides.push(parseSlide(L, text, r, cells, blocks, meta));
  }
  slides.forEach((sl, i) => {
    sl.span.e = slides[i + 1]?.span.h ?? text.length;
  }); // span: h head start, s body start, c end of content (insert point), e end
  const used = new Set(cells.map((c) => c.opts.id).filter(Boolean));
  let n = 0;
  for (const c of cells)
    if (!c.opts.id) {
      while (used.has(`c${++n}`));
      c.id = `c${n}`;
      used.add(c.id);
    } else c.id = c.opts.id;
  const ids = new Set(blocks.map((b) => b.id).filter(Boolean));
  n = 0;
  for (const b of blocks)
    if (!b.id) {
      while (ids.has(`b${++n}`));
      b.id = `b${n}`;
      ids.add(b.id);
    }
  return { text, meta, slides, cells, blocks };
}

/** The items of a slide other than plain markdown runs, across its regions. */
export const items = (sl) =>
  Object.values(sl.regions)
    .flat()
    .filter((it) => it.type !== "md");

const KERNEL_MEMBER = /([\w-]+)\s*:\s*("[^"]*"|[^,}]*)/g;
/**
 * The members the deck's `kernel: {host: h100, python: ~/envs/x/bin/python, folder: ~/project}` key
 * states, as {host, python, folder} with only the given ones (`host: local` is no host). Written in
 * the flat flow map of `theme` (parseCustom there validates theme members, so it cannot be shared);
 * other members are ignored.
 */
export function kernelOf(value) {
  const out = {};
  for (const [, name, raw] of String(value ?? "").matchAll(KERNEL_MEMBER)) {
    const v = raw.trim().replace(/^"(.*)"$/, "$1");
    if (["host", "python", "folder"].includes(name) && v)
      out[name] = name === "host" && v === "local" ? "" : v;
  }
  return out;
}
/** The key the editor selects the deck's gauges overlay by (it is a deck key, not a slide item). */
export const GAUGES_OVERLAY = "overlay:gauges";
/** The styles of the deck's `gauges` key, the first being the default. */
export const GAUGE_STYLES = ["strip", "compact", "full"];
/**
 * The parts of the deck's `gauges: x y w h [style=] [size=]` key: `rect` (percent of the slide, or
 * null when the key is absent or its four numbers are not all given), `style` (one of
 * GAUGE_STYLES, else the first) and `size` (the dial diameter in slide pixels, or null).
 */
export function gaugesOf(value) {
  const [x, y, w, h] = String(value ?? "")
      .split(/\s+/)
      .map(Number),
    own = parseAttrs(value),
    size = Number.parseFloat(own.size);
  return {
    rect: [x, y, w, h].every(Number.isFinite) ? { x, y, w, h } : null,
    style: GAUGE_STYLES.includes(own.style) ? own.style : GAUGE_STYLES[0],
    size: size > 0 ? size : null,
  };
}

/**
 * The id edit.js addresses an item by: cell id, block id, "output:<cell>" (or its own `:id:`),
 * "media:<glob>", "terminal", "gauges".
 */
export function itemId(it) {
  switch (it.type) {
    case "cell":
      return it.cell.id;
    case "block":
      return it.id;
    case "output":
      return it.opts.id || "output:" + it.for;
    case "media":
      return "media:" + it.for;
    case "control":
      return "control:" + (it.opts.id || it.opts.var);
    case "web":
      return "web:" + it.for + (it.opts.port ? "@" + it.opts.port : "");
    case "embed":
      return "embed:" + (it.opts.id || it.for);
    case "terminal":
      return "terminal";
    case "box":
      return "box:" + it.role;
    case "overlay":
      return GAUGES_OVERLAY;
    case "qr":
      return "qr:" + (it.opts.for || it.opts.url || "remote");
    default:
      return "gauges"; // one per deck
  }
}

/**
 * Position {x,y,w,h} of a placed item (cell, output, gauges, block) in % of the stage, or null
 * when it flows. edit.js splices through item.opts / item.spans / item.at / item.span.
 */
export function place(item) {
  const o = item.opts || {},
    f = (k) => (o[k] != null && o[k] !== "" ? parseFloat(o[k]) : undefined);
  const p = { x: f("x"), y: f("y"), w: f("w"), h: f("h") };
  return Object.values(p).some((v) => v !== undefined) ? p : null;
}

/**
 * True when a placed item lies wholly outside the slide (x y w h all given): it lives on the
 * pasteboard, never drawn.
 */
export const offstage = (p) =>
  !!p &&
  [p.x, p.y, p.w, p.h].every((v) => v !== undefined && !isNaN(v)) &&
  (p.x + p.w <= 0 || p.x >= 100 || p.y + p.h <= 0 || p.y >= 100);

/**
 * An item's `opacity` attribute as a number from 0 to 100, or null when it is absent or not a
 * percentage in that range.
 */
export const opacityOf = (v) => {
  const n = v === undefined || v === "" ? NaN : Number(v);
  return n >= 0 && n <= 100 ? n : null;
};

const GUIDE = /\{\s*axis:\s*([xy])\s*,\s*at:\s*(-?\d+(?:\.\d+)?)\s*\}/g;
/**
 * The deck's guides from its `guides:` front matter value, `[{axis: x, at: -120}, ...]`, as
 * [{axis, at}] with `at` in points from the slide centre; none when the key is absent.
 */
export const guidesOf = (v) =>
  [...(v || "").matchAll(GUIDE)].map((m) => ({ axis: m[1], at: +m[2] }));
/** The `guides:` front matter value of a list of guides (the inverse of guidesOf). */
export const guidesText = (list) =>
  `[${list.map((g) => `{axis: ${g.axis}, at: ${g.at}}`).join(", ")}]`;
const BOX = /([A-Za-z][\w-]*):\s*(-?[\d.]+)\s+(-?[\d.]+)\s+(-?[\d.]+)\s+(-?[\d.]+)/g;
/**
 * The places of a slide's moved layout boxes from its `boxes:` front matter value,
 * `{left: 8 22 40 60, title: 6 6 88 12}`, as {role: {x, y, w, h}} in percent of the stage; `{}`
 * when the key is absent.
 */
export const boxesOf = (v) =>
  Object.fromEntries(
    [...(v || "").matchAll(BOX)].map((m) => [m[1], { x: +m[2], y: +m[3], w: +m[4], h: +m[5] }]),
  );
/** The `boxes:` front matter value of a {role: {x, y, w, h}} map (the inverse of boxesOf). */
export const boxesText = (map) =>
  `{${Object.entries(map)
    .map(([role, b]) => `${role}: ${b.x} ${b.y} ${b.w} ${b.h}`)
    .join(", ")}}`;
/** The pieces of a layout a `template_<layout>` key places, in the order they are written. */
export const PIECES = ["title", "body", "left", "right", "footer", "number", "date", "logo"];
// `template_` keys that name something other than a layout
const NOT_LAYOUT = new Set(["mode", "python", "footer"]),
  PLACE = /^(-?[\d.]+)\s+(-?[\d.]+)\s+(-?[\d.]+)\s+(-?[\d.]+)$/;
/** A layout name as a `template_` key writes it: spaces are written as `-`. */
export const layoutKey = (layout) => layout.replace(/\s+/g, "-");
/** The pieces with text, whose style `<piece>_size|_color|_font|_bold|_align|_valign` set. */
export const TEXT_PIECES = ["title", "body", "left", "right", "footer", "number"],
  // what each style member's value must be
  STYLE = {
    size: (v) => (+v > 0 ? +v : null),
    color: (v) => (/^#[0-9a-fA-F]{6}$/.test(v) ? v : null),
    font: (v) => (/^[\p{L}\p{N}_ .+-]{1,64}$/u.test(v) ? v : null),
    bold: (v) => (v === "true" ? true : v === "false" ? false : null),
    align: (v) => (["left", "center", "right", "justify"].includes(v) ? v : null),
    valign: (v) => (["top", "middle", "bottom"].includes(v) ? v : null),
  };
/** The style member names of a text piece, in the order they are written: `footer_size`, ... */
export const styleMembers = (piece) => Object.keys(STYLE).map((k) => `${piece}_${k}`);
// the members of one key value (`{title: 4 19 90 9, footer_size: 14}`) as an entry: see templateOf
function entryOf(value) {
  const entry = {},
    ignored = [];
  for (const part of value.replace(/^\{|\}$/g, "").split(",")) {
    const member = /^\s*([\w-]+):\s*(.*?)\s*$/.exec(part);
    if (!member) continue;
    const [, name, raw] = member,
      v = raw.replace(/^(["'])(.*)\1$/, "$2"),
      rect = PLACE.exec(v),
      style = /^(.+)_(size|color|font|bold|align|valign)$/.exec(name),
      styled = style && TEXT_PIECES.includes(style[1]) ? STYLE[style[2]](v) : null;
    if (styled !== null) entry[name] = styled;
    else if (name === "title_slot" && v) entry.title_slot = v;
    else if (style && TEXT_PIECES.includes(style[1])) ignored.push(`${name}: ${raw}`);
    else if (v === "hidden") entry[name] = "hidden";
    else if (rect) entry[name] = { x: +rect[1], y: +rect[2], w: +rect[3], h: +rect[4] };
    else ignored.push(`${name}: ${raw}`);
  }
  if (ignored.length) entry.ignored = ignored;
  return entry;
}
/**
 * The deck's template edits from its `template_<layout>` front matter keys, as
 * {layout: {member: {x, y, w, h} | "hidden" | style value, title_slot?, ignored?}} with the layout
 * as the key writes it. A member is a piece or an artwork picture (a place or "hidden"), a text
 * piece's style (`footer_size`, ...) or `title_slot`; one that is unknown or invalid is kept as
 * written in `ignored` (`name: value`).
 */
export const templateOf = (meta) =>
  Object.fromEntries(
    Object.entries(meta || {}).flatMap(([key, value]) => {
      const m = /^template_(.+)$/.exec(key);
      return !m || NOT_LAYOUT.has(m[1]) ? [] : [[m[1], entryOf(value)]];
    }),
  );
/** The text regions of a slide, whose style the slide's own `style:` key can set. */
export const REGIONS = ["title", "body", "left", "right"];
/**
 * A slide's `style:` front matter value as an entry of the template style members of its text
 * regions (`title_align: center`); a member that is not one is kept as written in `ignored`.
 */
export const styleOf = (value) => {
  const { ignored = [], ...members } = entryOf(value || "");
  const own = Object.keys(members).filter((k) => REGIONS.some((r) => styleMembers(r).includes(k)));
  const rest = Object.keys(members).filter((k) => !own.includes(k));
  return {
    ...Object.fromEntries(own.map((k) => [k, members[k]])),
    ...(ignored.length + rest.length
      ? { ignored: [...rest.map((k) => memberText(k, members[k])), ...ignored] }
      : {}),
  };
};
// one member of a template entry as the key writes it
const memberText = (name, v) =>
  v === "hidden"
    ? `${name}: hidden`
    : typeof v === "object"
      ? `${name}: ${v.x} ${v.y} ${v.w} ${v.h}`
      : name.endsWith("_color")
        ? `${name}: "${v}"`
        : `${name}: ${v}`;
/**
 * The `template_<layout>` key value of one layout's entry (the inverse of templateOf): the fixed
 * pieces each followed by its style members, the artwork pictures in the order the entry has
 * them, `title_slot`, then what was ignored; null when the entry holds nothing.
 */
export const templateText = (entry) => {
  const fixed = PIECES.flatMap((p) => [p, ...styleMembers(p)]),
    art = Object.keys(entry).filter(
      (k) => !fixed.includes(k) && !["title_slot", "ignored"].includes(k),
    ),
    parts = [
      ...[...fixed, ...art]
        .filter((k) => entry[k] !== undefined)
        .map((k) => memberText(k, entry[k])),
      ...(entry.title_slot ? [`title_slot: ${entry.title_slot}`] : []),
      ...(entry.ignored || []),
    ];
  return parts.length ? `{${parts.join(", ")}}` : null;
};
/** The deck's `size:` setting: "4k" (3840 x 2160 pictures), anything else "fhd" (1920 x 1080). */
export const sizeOf = (meta) => (meta?.size === "4k" ? "4k" : "fhd");

/** The sections of a deck: [{name, i}] for each slide whose `section:` key starts one. */
export const sectionsOf = (slides) =>
  slides.flatMap((s, i) => (s.meta?.section ? [{ name: s.meta.section, i }] : []));

// the `for` of an item fence: output -> the cell id, media -> a glob (default all files), web ->
// the address or path, embed -> the file or topic the plugin's view shows; other kinds have none
const forOf = (kind, arg) => {
  if (kind === "output" || kind === "web" || kind === "embed") return { for: arg };
  if (kind === "media") return { for: arg || "*" };
  return {};
};
// peel the trailing <!-- notes --> comment off lines a..b: the notes text, and `end`, the first
// line of the comment (or b without one)
function peelNotes(L, text, a, b) {
  let end = b,
    notes = "";
  let z = b - 1;
  while (z >= a && !L[z].t.trim()) z--;
  if (z >= a && L[z].t.trimEnd().endsWith("-->")) {
    let k = z;
    while (k >= a && !L[k].t.trimStart().startsWith("<!--")) k--;
    if (k >= a) {
      notes = text
        .slice(L[k].s, L[z].e)
        .replace(/^\s*<!--/, "")
        .replace(/-->\s*$/, "")
        .trim();
      end = k;
    }
  }
  return { notes, end };
}
// the slide's master keys: its own value, else the deck's; unset and "false" are null
function masterOf(meta, deckMeta) {
  const master = {};
  for (const k of MASTER) {
    const v = k in meta ? meta[k] : deckMeta[k];
    // `template_header: false` stays as written: the site's header shows unless switched off
    master[k] = v === undefined || (v === "false" && k !== "template_header") ? null : v;
  }
  return master;
}
// the block item of the `:::` opener on line i whose closing line is j (`bl` is the opener's BLOCK
// match); eo(j) is the offset after line j
function blockItem(L, text, i, j, bl, eo) {
  const t = L[i].t,
    opts = {};
  for (const w of (bl[2] || "").match(ATTR) || []) {
    const p = pair(w);
    if (w[0] === "#") opts.id = w.slice(1);
    else if (p) opts[p[0]] = p[1];
    else if (/^[\w-]+$/.test(w)) opts[w] = "true";
  } // k=v, k="two words", bare flags
  const o = t.indexOf("{");
  return {
    type: "block",
    shape: bl[1] === "shape",
    icon: bl[1] === "icon",
    id: opts.id || null,
    opts,
    text: L.slice(i + 1, j)
      .map((l) => l.t)
      .join("\n"),
    line: { s: L[i].s, e: L[i].e },
    span: { s: L[i].s, e: eo(j) },
    body:
      j > i + 1
        ? { s: L[i + 1].s, e: L[j - 1].s + L[j - 1].t.length }
        : { s: j < L.length ? L[j].s : text.length, e: j < L.length ? L[j].s : text.length },
    attrs: o < 0 ? null : { s: L[i].s + o + 1, e: L[i].s + t.lastIndexOf("}") },
  };
}
// the item of a special fence (`{code-cell}`, `{output}`, ...) opened on line i with n colons and
// closed on line j; a code cell carries its `cell`
function fenceItem(L, text, i, j, n, special, eo) {
  const opts = {},
    spans = {};
  let k = i + 1,
    mm;
  while (k < j && (mm = /^:([\w-]+):\s*(.*)$/.exec(L[k].t))) {
    opts[mm[1]] = mm[2].trim();
    spans[mm[1]] = { s: L[k].s, e: L[k].e };
    k++;
  }
  const at = L[i + 1] ? L[i + 1].s : text.length,
    kind = special[1],
    span = { s: L[i].s, e: eo(j) };
  if (kind !== "code-cell")
    return { type: kind, ...forOf(kind, special[2]), opts, spans, at, span };
  const has = k < j,
    cs = has ? L[k].s : L[j] ? L[j].s : text.length,
    ce = has ? L[j - 1].e : cs,
    cell = {
      id: null,
      lang: special[2] || "python",
      opts,
      code: text.slice(cs, ce).replace(/\r/g, ""),
      codeStart: cs,
      codeEnd: ce,
      empty: !has,
      fence: { n, open: L[i].s, close: L[j] ? L[j].s : null },
    };
  return { type: "cell", cell, opts, spans, at, span };
}
// Parse one slide body (lines a..b of L): peel the trailing <!-- notes -->, then walk the lines
// collecting markdown runs, `:::` blocks and special fences into regions. `span` offsets: h head
// start, s body start, c end of content (insert point), e end.
function parseSlide(L, text, { a, b, meta, h }, cells, blocks, deckMeta) {
  const { notes, end } = peelNotes(L, text, a, b);
  let q = end - 1;
  while (q >= a && !L[q].t.trim()) q--;
  const eo = (j) => Math.min(L[Math.min(j, end - 1)].e + 1, text.length),
    span = {
      h,
      s: a < L.length ? L[a].s : text.length,
      c: q >= a ? Math.min(L[q].e + 1, text.length) : a < L.length ? L[a].s : text.length,
    };
  const master = masterOf(meta, deckMeta);
  const slide = {
    span,
    meta,
    layout: meta.layout || "default",
    boxes: boxesOf(meta.boxes),
    template: templateOf(deckMeta)[layoutKey(meta.layout || "default")] || {},
    style: styleOf(meta.style),
    regions: {},
    notes,
    cells: [],
    master,
  };
  let region = "default",
    buf = [];
  const items = () => (slide.regions[region] ||= []);
  // a markdown run keeps the span of its text (first to last non-blank line) for edit.js
  const flush = () => {
    const t = buf.map((l) => l.t).join("\n"),
      lines = buf.filter((l) => l.t.trim());
    if (lines.length)
      items().push({
        type: "md",
        text: t,
        span: { s: lines[0].s, e: lines.at(-1).s + lines.at(-1).t.length },
      });
    buf = [];
  };
  for (let i = a; i < end; i++) {
    const t = L[i].t,
      m = OPEN.exec(t),
      bl = BLOCK.exec(t);
    if (bl) {
      let j = i + 1;
      while (j < end && !CLOSE.test(L[j].t)) {
        const f = OPEN.exec(L[j].t);
        if (f) {
          let k = j + 1;
          while (k < end && !closes(L[k].t, f[1].length)) k++;
          j = k;
        }
        j++;
      }
      flush();
      const it = blockItem(L, text, i, j, bl, eo);
      blocks.push(it);
      items().push(it);
      i = j;
      continue;
    }
    if (m) {
      const n = m[1].length,
        special =
          /^\s*\{(code-cell|gauges|output|terminal|media|web|embed|control|qr)\}\s*(\S*)/.exec(
            m[2],
          );
      let j = i + 1;
      while (j < end && !closes(L[j].t, n)) j++;
      if (!special) {
        buf.push(...L.slice(i, Math.min(j + 1, end)));
        i = j;
        continue;
      }
      flush();
      const item = fenceItem(L, text, i, j, n, special, eo);
      if (item.type === "cell") {
        cells.push(item.cell);
        slide.cells.push(item.cell);
      }
      items().push(item);
      i = j;
      continue;
    }
    const r = REGION.exec(t);
    if (r) {
      flush();
      region = r[1];
      items();
    } else buf.push(L[i]);
  }
  flush();
  return slide;
}

// the longest run of backticks in `code`: the fence must be longer than this
const longestRun = (code) => Math.max(0, ...(code.match(/`+/g) || []).map((r) => r.length));

// Edits for a changed cell: its code span, and longer fences when the new code contains a backtick
// run that would close them.
function codeEdits(c, code, text) {
  const crlf = text.includes("\r\n"),
    tail = crlf && text[c.codeEnd - 1] === "\r" ? "\r" : ""; // a CRLF line's span ends with its \r
  const body = (crlf ? code.replace(/\n/g, "\r\n") : code) + tail,
    ed = [
      { s: c.codeStart, e: c.codeEnd, t: c.empty && code ? body + (crlf ? "\r\n" : "\n") : body },
    ];
  const n = Math.max(3, longestRun(code) + 1);
  if (n > c.fence.n && c.fence.close !== null) {
    ed.push(
      { s: c.fence.open, e: c.fence.open + c.fence.n, t: "`".repeat(n) },
      { s: c.fence.close, e: c.fence.close + c.fence.n, t: "`".repeat(n) },
    );
  }
  return ed;
}

/** Apply edits [{s, e, t}] (offsets into text, non-overlapping) and return the new text. */
export function splice(text, edits) {
  let out = text;
  for (const e of [...edits].sort((x, y) => y.s - x.s || y.e - x.e))
    out = out.slice(0, e.s) + e.t + out.slice(e.e);
  return out;
}

/**
 * Re-serialise the deck. codes: {cellId: currentCode}. Only changed code spans (with fences
 * grown if needed) are replaced; every other byte is kept.
 */
export function serialise(deck, codes = {}) {
  const ed = [];
  for (const c of deck.cells)
    if (c.id in codes && codes[c.id] !== c.code) ed.push(...codeEdits(c, codes[c.id], deck.text));
  return splice(deck.text, ed);
}
