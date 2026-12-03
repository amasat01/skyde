// Editing API: pure (text, ...args) -> newText, built on deck.js parse spans. Every function
// splices; all other bytes stay, so a deck written by hand keeps its formatting and a CRLF deck
// keeps its line endings (eol/nl). Items are addressed by (slide index, itemId). Imported by
// deckdoc.js (edit() runs these), editor.js, format.js, menus.js, arrange.js and others. No DOM, no
// S state: easy to test in node.
import {
  parse,
  splice,
  itemId,
  ATTR,
  GAUGES_OVERLAY,
  GAUGE_STYLES,
  boxesText,
  gaugesOf,
  layoutKey,
  styleOf,
  templateOf,
  templateText,
} from "./deck.js";

// the position keys, and r1: percent rounded to two decimals (so a position typed in points lands
// within a hundredth of a percent), as written into the deck
const KEYS = ["x", "y", "w", "h"],
  r1 = (v) => String(Math.round(v * 100) / 100);
// eol: the file's line ending; nl: convert an LF string to it, so edits never mix line endings
const eol = (t) => (t.includes("\r\n") ? "\r\n" : "\n"),
  nl = (t, s) => (eol(t) === "\n" ? s : s.replace(/\n/g, "\r\n"));
// end offset of a line without its \r
const lineEnd = (text, e) => (text[e - 1] === "\r" ? e - 1 : e);

// the parsed item (id) of a slide, or an Error the caller turns into a toast
function findBlock(d, slide, id) {
  const sl = d.slides[slide];
  if (!sl) throw new Error(`no slide ${slide + 1}`);
  for (const items of Object.values(sl.regions))
    for (const it of items) if (it.type !== "md" && itemId(it) === id) return it;
  throw new Error(`no item "${id}" on slide ${slide + 1}`);
}

/**
 * Set the position of an item: x y w h in % of the stage. A layout box (id `box:<role>`) keeps its
 * place in the slide's `boxes:` front matter key instead (see setBox); the gauges overlay (id
 * GAUGES_OVERLAY) in the deck's `gauges:` key (see setGauges).
 */
export const setRect = (text, slide, id, rect) =>
  id === GAUGES_OVERLAY
    ? setGauges(text, { rect })
    : id.startsWith("box:")
      ? setBox(text, slide, id.slice(4), rect)
      : setAttrs(text, slide, id, Object.fromEntries(KEYS.map((k) => [k, r1(rect[k])])));

/**
 * Write the deck's `gauges: x y w h [style=] [size=]` key. `change` holds the parts to set: `rect`
 * (percent of the slide), `style` (the default, strip, is left out) and `size` (null leaves it
 * out); parts it omits keep their value. `null` removes the key. Every other byte stays.
 */
export function setGauges(text, change) {
  if (change === null) return setSlideKeys(text, 0, { gauges: null });
  const own = gaugesOf(parse(text).meta.gauges),
    next = { ...own, ...change };
  if (!next.rect) throw new Error("the gauges overlay needs a rectangle to start from");
  const words = [KEYS.map((k) => r1(next.rect[k])).join(" ")];
  if (next.style !== GAUGE_STYLES[0]) words.push(`style=${next.style}`);
  if (next.size) words.push(`size=${r1(next.size)}`);
  return setSlideKeys(text, 0, { gauges: words.join(" ") });
}

/**
 * Set (rect: x y w h in % of the stage) or remove (null: "Reset to layout") the own place of a
 * layout box in the slide's `boxes:` key; the key goes when no box keeps a place.
 */
export function setBox(text, slide, role, rect) {
  const sl = parse(text).slides[slide];
  if (!sl) throw new Error(`no slide ${slide + 1}`);
  const boxes = { ...sl.boxes };
  if (rect) boxes[role] = Object.fromEntries(KEYS.map((k) => [k, +r1(rect[k])]));
  else delete boxes[role];
  return setSlideKeys(text, slide, {
    boxes: Object.keys(boxes).length ? boxesText(boxes) : null,
  });
}

/**
 * Set or remove (null) one member of the deck's `template_<layout>` key: a piece's place (a rect in
 * percent), "hidden", or the `title_slot` name. The key goes when no member is left.
 */
export function setTemplate(text, layout, member, value) {
  const entry = { ...templateOf(parse(text).meta)[layoutKey(layout)] };
  if (value == null) delete entry[member];
  else
    entry[member] =
      typeof value === "object" ? Object.fromEntries(KEYS.map((k) => [k, +r1(value[k])])) : value;
  return setSlideKeys(text, 0, { [`template_${layoutKey(layout)}`]: templateText(entry) });
}

/**
 * Set or remove (null) one style member (`title_align`, ...) of a slide's own `style:` key; the
 * key goes when no member is left.
 */
export function setStyle(text, slide, member, value) {
  const entry = { ...styleOf(parse(text).slides[slide]?.meta.style) };
  if (value == null) delete entry[member];
  else entry[member] = value;
  return setSlideKeys(text, slide, { style: templateText(entry) });
}

/**
 * Put into `text` the front matter keys of the template edit (`template_<layout>`, `theme`,
 * `footer`) that differ between `before` and `after`, so a snapshot of the deck older than the
 * edit keeps it.
 */
export function carryTemplate(text, before, after) {
  const was = parse(before).meta,
    now = parse(after).meta,
    own = (k) =>
      /^template_/.test(k)
        ? !["template_mode", "template_python", "template_footer", "template_header"].includes(k)
        : ["theme", "footer"].includes(k),
    patch = Object.fromEntries(
      [...new Set([...Object.keys(was), ...Object.keys(now)])]
        .filter((k) => own(k) && was[k] !== now[k])
        .map((k) => [k, now[k] ?? null]),
    );
  return Object.keys(patch).length ? setSlideKeys(text, 0, patch) : text;
}

/**
 * Set (string, or true for a bare flag) or remove (null) attributes of any item: `{...}` of a
 * block (`id` is its `#id`), option lines `:k: v` of the others; all other bytes stay.
 */
export function setAttrs(text, slide, id, kv) {
  const b = findBlock(parse(text), slide, id);
  if (b.type !== "block") {
    const ed = [],
      add = [],
      line = (k, v) => `:${k}: ${v === true ? "true" : v}`;
    for (const [k, v] of Object.entries(kv)) {
      const sp = b.spans[k];
      if (sp)
        ed.push(
          v == null
            ? { s: sp.s, e: sp.e + 1, t: "" }
            : { s: sp.s, e: lineEnd(text, sp.e), t: line(k, v) },
        );
      else if (v != null) add.push(line(k, v) + "\n");
    }
    if (add.length) ed.push({ s: b.at, e: b.at, t: nl(text, add.join("")) });
    return splice(text, ed);
  }
  const fmt = (k, v) =>
      k === "id"
        ? `#${v}`
        : v === true
          ? k
          : `${k}=${/[\s"]/.test(v) ? `"${v.replace(/"/g, "")}"` : v}`,
    seen = new Set(),
    out = [];
  for (const t of (b.attrs ? text.slice(b.attrs.s, b.attrs.e) : "").match(ATTR) || []) {
    const k = t[0] === "#" ? "id" : /^([\w-]+)(=|$)/.exec(t)?.[1];
    if (k && k in kv) {
      seen.add(k);
      if (kv[k] != null) out.push(fmt(k, kv[k]));
    } else out.push(t);
  }
  for (const k of Object.keys(kv)) if (!seen.has(k) && kv[k] != null) out.push(fmt(k, kv[k]));
  const e = lineEnd(text, b.line.e);
  if (!b.attrs) return out.length ? splice(text, [{ s: e, e, t: ` {${out.join(" ")}}` }]) : text;
  return splice(text, [
    out.length
      ? { s: b.attrs.s, e: b.attrs.e, t: out.join(" ") }
      : {
          s: b.attrs.s - 1 - (/ $/.test(text.slice(b.attrs.s - 2, b.attrs.s - 1)) ? 1 : 0),
          e: b.attrs.e + 1,
          t: "",
        },
  ]);
}

// inline Markdown markers per format kind; the CSS table below maps colour/size/font to a <span
// style>
const MARK = {
  bold: ["**", "**"],
  italic: ["*", "*"],
  strike: ["~~", "~~"],
  underline: ["<u>", "</u>"],
  sub: ["<sub>", "</sub>"],
  sup: ["<sup>", "</sup>"],
};
const CSS = { color: "color", size: "font-size", font: "font-family" };
// the CSS value for a span style: sizes get px, font names with spaces get quotes (the style
// attribute is double-quoted), null removes the property
const cssValue = (kind, value) => {
  if (!value) return null;
  if (kind === "size") return `${value}px`;
  if (kind === "font")
    return value.replace(/^"(.*)"$/, "'$1'").replace(/^([^'(]*\s[^'(]*)$/, "'$1'");
  return value;
};
/**
 * Format md[s, e): kind bold italic strike underline sub sup (toggle), or color size font with a
 * value (restyle the span the selection is exactly inside, else wrap). Returns {md, s, e} with
 * the selection on the text.
 */
export function wrapSelection(md, s, e, kind, value) {
  const pre = md.slice(0, s),
    sel = md.slice(s, e),
    post = md.slice(e),
    cut = (a, b, from, to) => ({
      md: md.slice(0, a) + md.slice(b, from) + md.slice(from, to) + md.slice(to),
      s: s - (from - b),
      e: e - (from - b),
    });
  if (CSS[kind]) {
    const m = /<span style="([^"]*)">$/.exec(pre),
      prop = CSS[kind],
      v = cssValue(kind, value);
    if (m && post.startsWith("</span>")) {
      const css = m[1]
        .split(";")
        .map((x) => x.trim())
        .filter((x) => x && x.split(":")[0].trim() !== prop);
      if (v) css.push(`${prop}:${v}`);
      const open = css.length ? `<span style="${css.join(";")}">` : "",
        close = css.length ? "</span>" : "",
        a = pre.length - m[0].length;
      return {
        md: md.slice(0, a) + open + sel + close + post.slice(7),
        s: a + open.length,
        e: a + open.length + sel.length,
      };
    }
    if (!v) return { md, s, e };
    const open = `<span style="${prop}:${v}">`;
    return { md: pre + open + sel + "</span>" + post, s: s + open.length, e: e + open.length };
  }
  const [o, c] = MARK[kind];
  if (o[0] === "*") {
    // runs of asterisks: 1 = italic, 2 = bold, 3 = both
    const x = /^\*+/.exec(sel)?.[0].length || 0,
      z = /\*+$/.exec(sel)?.[0].length || 0;
    // the markers are inside the selection
    if (x && z && x + z < sel.length) return wrapSelection(md, s + x, e - z, kind);
    const n = /\*+$/.exec(pre)?.[0].length || 0,
      k = /^\*+/.exec(post)?.[0].length || 0,
      r = Math.min(n, k),
      on = o === "*" ? r % 2 === 1 : r >= 2;
    if (on)
      return {
        md: pre.slice(0, -o.length) + sel + post.slice(c.length),
        s: s - o.length,
        e: e - o.length,
      };
  } else if (pre.endsWith(o) && post.startsWith(c))
    return {
      md: pre.slice(0, -o.length) + sel + post.slice(c.length),
      s: s - o.length,
      e: e - o.length,
    };
  else if (sel.length > o.length + c.length && sel.startsWith(o) && sel.endsWith(c))
    return {
      md: pre + sel.slice(o.length, sel.length - c.length) + post,
      s,
      e: e - o.length - c.length,
    };
  return { md: pre + o + sel + c + post, s: s + o.length, e: e + o.length };
}

/** Replace the Markdown body of a block. */
export function setMarkdown(text, slide, blockId, md) {
  const b = findBlock(parse(text), slide, blockId);
  if (b.type !== "block") throw new Error(`"${blockId}" is not a block`);
  const t = nl(text, md.replace(/\n+$/, "")),
    bare = b.body.s === b.body.e && !/^\r?\n/.test(text.slice(b.body.s, b.body.s + 2));
  return splice(text, [{ s: b.body.s, e: b.body.e, t: bare && t ? t + eol(text) : t }]);
}

// The slide title: the first `#`..`###` line of the default region, outside fences and blocks.
function titleSpan(text, sl) {
  let off = sl.span.s,
    fence = 0,
    inBlock = false;
  for (const line of text.slice(sl.span.s, sl.span.e).split("\n")) {
    const t = line.replace(/\r$/, ""),
      at = off;
    off += line.length + 1;
    if (fence) {
      if (new RegExp(`^\`{${fence},}\\s*$`).test(t)) fence = 0;
      continue;
    }
    const f = /^(`{3,})/.exec(t);
    if (f) {
      fence = f[1].length;
      continue;
    }
    if (inBlock) {
      inBlock = !/^:::\s*$/.test(t);
      continue;
    }
    if (/^:::\s*(block|shape)\b/.test(t)) {
      inBlock = true;
      continue;
    }
    if (/^::[\w-]+::\s*$/.test(t)) return null;
    const m = /^(#{1,3})\s+(.*)$/.exec(t);
    if (m) return { s: at + m[1].length + 1, e: at + t.length, md: m[2] };
  }
  return null;
}

/** The Markdown of the slide's title line, or null. */
export const titleOf = (text, slide) => titleSpan(text, parse(text).slides[slide])?.md ?? null;

/** Replace the slide's title (added as `# md` at the top when there is none). */
export function setTitle(text, slide, md) {
  const sl = parse(text).slides[slide],
    one = md.replace(/\s*\n\s*/g, " ").trim(),
    t = titleSpan(text, sl);
  return splice(text, [
    t ? { s: t.s, e: t.e, t: one } : { s: sl.span.s, e: sl.span.s, t: nl(text, `# ${one}\n`) },
  ]);
}

// The Markdown a layout box edits: the first markdown run of its region, without the slide title
// line for the default region ("body"). {s, e, md} with the span of its text, or null when the box
// has no text. Later runs, which `::: block` items or fences cut off, stay as they are.
function boxSpan(text, sl, role) {
  const title = role === "body" ? titleSpan(text, sl) : null;
  for (const it of sl.regions[role === "body" ? "default" : role] || []) {
    if (it.type !== "md") continue;
    let { s, e } = it.span;
    if (title && title.s >= s && title.s <= e) s = e - text.slice(title.e, e).trimStart().length;
    if (s < e) return { s, e, md: text.slice(s, e).replace(/\r\n/g, "\n") };
  }
  return null;
}

/** The Markdown of a layout box (`body`, `left`, `right`), or null when it has no text. */
export const boxText = (text, slide, role) =>
  boxSpan(text, parse(text).slides[slide], role)?.md ?? null;

/** Replace the Markdown of a layout box (see boxText); only that span changes. */
export function setBoxText(text, slide, role, md) {
  const sp = boxSpan(text, parse(text).slides[slide], role);
  if (!sp) throw new Error(`slide ${slide + 1} has no ${role} text`);
  return splice(text, [{ s: sp.s, e: sp.e, t: nl(text, md.replace(/\n+$/, "")) }]);
}

// the pictures `![alt](src)` of the slide's markdown runs outside code fences, in document order
// (the order of the pictures the page draws in the flow): [{s, e, line: {s, e}}] with offsets of
// the picture and of its line
function flowPictures(text, sl) {
  const found = [];
  for (const it of Object.values(sl.regions).flat()) {
    if (it.type !== "md") continue;
    let off = it.span.s,
      fence = 0;
    for (const line of text.slice(it.span.s, it.span.e).split("\n")) {
      const t = line.replace(/\r$/, ""),
        f = /^(`{3,})/.exec(t);
      if (fence) fence = new RegExp(`^\`{${fence},}\\s*$`).test(t) ? 0 : fence;
      else if (f) fence = f[1].length;
      else
        for (const m of t.matchAll(/!\[[^\]]*\]\([^)]*\)/g))
          found.push({
            s: off + m.index,
            e: off + m.index + m[0].length,
            md: m[0],
            line: { s: off, e: off + line.length + 1, bare: t.trim() === m[0] },
          });
      off += line.length + 1;
    }
  }
  return found;
}

/**
 * Take the `index`-th flow picture of a slide out of its text into a positioned block at `rect`
 * (percent of the stage): `::: block {#id x y w h}` holding the same `![](...)`. One text, so one
 * undo step.
 */
export function popOutPicture(text, slide, index, rect) {
  const pic = flowPictures(text, parse(text).slides[slide])[index];
  if (!pic) throw new Error(`slide ${slide + 1} has no flow picture ${index + 1}`);
  const cut = pic.line.bare ? { s: pic.line.s, e: Math.min(pic.line.e, text.length) } : pic,
    out = splice(text, [{ s: cut.s, e: cut.e, t: "" }]);
  return insertBlock(out, slide, { kind: "text", rect, content: pic.md });
}

/** A fresh id `<kind>-<4 hex>` that no cell or block of the deck uses. */
export function newId(text, kind) {
  const d = parse(text),
    used = new Set([...d.cells, ...d.blocks].map((x) => x.id));
  let id;
  do
    id = `${kind}-${Math.floor(Math.random() * 65536)
      .toString(16)
      .padStart(4, "0")}`;
  while (used.has(id));
  return id;
}

// the opening line(s) of a special fence for each non-block kind (the cell, output, media,
// terminal, web or gauges fence)
const fenceHeader = (kind, id, content) => {
  if (kind === "cell") return `{code-cell} python\n:id: ${id}\n`;
  if (kind === "output") return `{output} ${content}\n`;
  if (kind === "media") return `{media} ${content || "*"}\n`;
  if (kind === "terminal") return "{terminal}\n";
  if (kind === "web") return `{web} ${content}\n`;
  if (kind === "qr") return "{qr}\n";
  return "{gauges}\n";
};
/**
 * Append an item to a slide: kind text | shape (attrs = its `kind=...` attributes) | image
 * (content = path) | cell (content = code) | output (content = cell id) | media (content = glob)
 * | web (content = url, attrs = a host port) | terminal | gauges | table (content = its Markdown) |
 * qr (attrs = `for` or `url`, content = its value). `id` defaults to a fresh one.
 * @param {string} text
 * @param {number} slide
 * @param {{ kind: string, rect?: object, content?: string, id?: string, attrs?: string }} block
 */
export function insertBlock(text, slide, { kind, rect, content = "", id, attrs = "" }) {
  const sl = parse(text).slides[slide];
  if (!sl) throw new Error(`no slide ${slide + 1}`);
  id ||= newId(text, kind);
  const pos = KEYS.filter((k) => rect?.[k] != null);
  let s;
  if (["text", "table", "image", "shape", "icon"].includes(kind))
    s =
      `::: ${kind === "shape" || kind === "icon" ? kind : "block"} ` +
      `{#${id}${pos.map((k) => ` ${k}=${r1(rect[k])}`).join("")}${attrs && " " + attrs}}\n` +
      `${kind === "image" ? `![](${content})` : content}\n:::\n`;
  else {
    const f = "`".repeat(Math.max(3, ...(content.match(/`+/g) || []).map((r) => r.length + 1)));
    s =
      f +
      fenceHeader(kind, id, content) +
      pos.map((k) => `:${k}: ${r1(rect[k])}\n`).join("") +
      (kind === "web" && attrs ? `:port: ${attrs}\n` : "") +
      (kind === "qr" ? `:${attrs}: ${content}\n` : "") +
      (kind === "cell" && content ? content + "\n" : "") +
      f +
      "\n";
  }
  const at = sl.span.c;
  return splice(text, [
    { s: at, e: at, t: (at && text[at - 1] !== "\n" ? eol(text) : "") + nl(text, s) },
  ]);
}

// Markdown tables: found outside fences, edited as a grid, written back; every other byte of the
// Markdown stays. split one table row into trimmed cells, honouring escaped pipes
const cells = (l) =>
    l
      .trim()
      .replace(/^\|/, "")
      .replace(/(?<!\\)\|$/, "")
      .split(/(?<!\\)\|/)
      .map((c) => c.trim().replace(/\\\|/g, "|")),
  DELIM = /^\s*\|?\s*:?-+:?\s*(\|\s*:?-+:?\s*)*\|?\s*$/;
/**
 * The tables of a Markdown text: [{s, e, rows: [[cell]], align: ["", "left", "center",
 * "right"]}] with s..e the source span (no trailing newline).
 */
export function tables(md) {
  const out = [],
    L = md.split("\n");
  let off = 0,
    fence = 0;
  for (let i = 0; i < L.length; off += L[i++].length + 1) {
    const f = /^\s*(`{3,}|~{3,})/.exec(L[i]);
    if (f) {
      fence = fence ? 0 : 1;
      continue;
    }
    if (fence) continue;
    if (
      !L[i].includes("|") ||
      !L[i + 1] ||
      !DELIM.test(L[i + 1]) ||
      !L[i + 1].includes("-") ||
      cells(L[i]).length !== cells(L[i + 1]).length
    )
      continue;
    let j = i + 2;
    while (j < L.length && L[j].trim() && L[j].includes("|")) j++;
    const len = L.slice(i, j).reduce((n, l) => n + l.length + 1, -1),
      n = cells(L[i]).length;
    out.push({
      s: off,
      e: off + len,
      rows: [i, ...Array.from({ length: j - i - 2 }, (_, k) => i + 2 + k)].map((r) =>
        Object.assign(cells(L[r]).slice(0, n), { length: n }).map((c) => c ?? ""),
      ),
      align: cells(L[i + 1]).map((c) =>
        c.startsWith(":") ? (c.endsWith(":") ? "center" : "left") : c.endsWith(":") ? "right" : "",
      ),
    });
    off += len - L[j - 1].length;
    i = j - 1;
  }
  return out;
}
/** Markdown of a grid: rows[0] is the header; align per column. */
export const tableMd = (rows, align) =>
  rows
    .map(
      (r) =>
        "| " + r.map((c) => c.replace(/\|/g, "\\|").replace(/\s*\n\s*/g, " ")).join(" | ") + " |",
    )
    .flatMap((l, i) =>
      i === 0
        ? [
            l,
            "| " +
              align
                .map((a) => ({ left: ":---", center: ":---:", right: "---:" })[a] || "---")
                .join(" | ") +
              " |",
          ]
        : [l],
    )
    .join("\n");
/** Replace the `index`-th table of a Markdown text by the grid (rows, align). */
export function setTable(md, index, rows, align) {
  const t = tables(md)[index];
  if (!t) throw new Error("no such table");
  return md.slice(0, t.s) + tableMd(rows, align) + md.slice(t.e);
}
// (SKIP) lines find never matches in:
// fences, block / option / region lines: markup, not text
const SKIP = /^\s*(:::|`{3,}|::[\w-]+::|:[\w-]+:\s)/;
/**
 * Matches of `q` (case-insensitive unless `cs`) in the text of every slide: titles, text blocks,
 * notes and cell code, never attribute or fence lines. [{s, e, slide}].
 */
export function findAll(text, q, cs = false) {
  const re = new RegExp(q.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"), cs ? "g" : "gi"),
    out = [];
  parse(text).slides.forEach((sl, slide) => {
    let at = sl.span.s;
    for (const line of text.slice(sl.span.s, sl.span.e).split("\n")) {
      if (!SKIP.test(line))
        for (const m of line.matchAll(re))
          out.push({ s: at + m.index, e: at + m.index + m[0].length, slide });
      at += line.length + 1;
    }
  });
  return out;
}
/** Replace the given matches (from findAll) by `repl`: one splice, so one undo step. */
export const replaceMatches = (text, ms, repl) =>
  splice(
    text,
    ms.map((m) => ({ s: m.s, e: m.e, t: repl })),
  );

/** Remove an item (its whole fence or block). */
export function deleteItem(text, slide, id) {
  const { span } = findBlock(parse(text), slide, id);
  return splice(text, [{ s: span.s, e: span.e, t: "" }]);
}

/**
 * Give every cell and block without an id an explicit one (the id the parser assigned), so
 * outputs stay attached when slides move.
 */
export function ensureIds(text) {
  const ed = [];
  for (const sl of parse(text).slides)
    for (const items of Object.values(sl.regions))
      for (const it of items) {
        if (it.type === "cell" && !it.cell.opts.id)
          ed.push({ s: it.at, e: it.at, t: nl(text, `:id: ${it.cell.id}\n`) });
        else if (it.type === "block" && !it.opts.id) {
          if (it.attrs)
            ed.push({
              s: it.attrs.s,
              e: it.attrs.s,
              t: `#${it.id}` + (text.slice(it.attrs.s, it.attrs.e).trim() ? " " : ""),
            });
          else {
            const e = lineEnd(text, it.line.e);
            ed.push({ s: e, e, t: ` {#${it.id}}` });
          }
        }
      }
  return splice(text, ed);
}

// Slides are pieces {head, body}: head = separator (+ frontmatter), body = content up to the next
// head. The deck frontmatter stays at the top, with whichever slide is first.
// whether a slide head has frontmatter keys beyond the bare `---` separator
const hasFm = (h) => h.split("\n").filter(Boolean).length > 1;
// Slide-level edits all go through here: cut the deck into head+body pieces, let `fn` rearrange
// them, glue back. The deck frontmatter belongs to the first slide's head, so it must stay first.
function reorder(text, fn) {
  text = text.endsWith("\n") ? text : text + eol(text);
  const d = parse(text),
    ps = d.slides.map((s) => ({
      head: text.slice(s.span.h, s.span.s),
      body: text.slice(s.span.s, s.span.e),
    })),
    first = ps[0],
    sep = nl(text, "---\n");
  return fn(ps, sep)
    .map((p, k) => {
      let h = p.head;
      if (k === 0 && p !== first) {
        if (hasFm(first.head)) {
          if (hasFm(p.head))
            throw new Error(
              "The first slide keeps the deck frontmatter: " +
                "remove the other slide's layout line first",
            );
          h = first.head;
        } else if (!hasFm(p.head)) h = "";
      } else if (k > 0 && p === first) h = sep;
      return h + p.body;
    })
    .join("");
}

/** Insert a new slide so that it becomes slide `at` (0-based). */
export const addSlide = (text, at, layout = "default") =>
  reorder(text, (ps, sep) => {
    ps.splice(at, 0, {
      head: layout === "default" ? sep : nl(text, `---\nlayout: ${layout}\n---\n`),
      body: nl(text, "# New slide\n\n"),
    });
    return ps;
  });
/** Copy slide i right after itself. */
export const duplicateSlide = (text, i) =>
  reorder(text, (ps, sep) => {
    ps.splice(i + 1, 0, { head: i ? ps[i].head : sep, body: ps[i].body });
    return ps;
  });
/** Remove slide i (the last slide cannot be removed). */
export const deleteSlide = (text, i) =>
  reorder(text, (ps) => {
    if (ps.length < 2) throw new Error("A deck needs at least one slide");
    ps.splice(i, 1);
    return ps;
  });
/** Move slide `from` so that it ends up at index `to`. */
export const moveSlide = (text, from, to) =>
  reorder(text, (ps) => {
    ps.splice(to, 0, ...ps.splice(from, 1));
    return ps;
  });

/**
 * Set (string) or remove (null) keys of the slide's frontmatter (`layout`, `background`,
 * `background-size`, `text`, ...): a key present is replaced where it stands, a new one is added
 * (`layout` first); other bytes stay.
 */
export function setSlideKeys(text, slide, kv) {
  const sl = parse(text).slides[slide];
  if (!sl) throw new Error(`no slide ${slide + 1}`);
  const lines = text.slice(sl.span.h, sl.span.s).split(/\r?\n/).filter(Boolean),
    keys = lines.length > 2 ? lines.slice(1, -1) : [];
  for (const [k, v] of Object.entries(kv)) {
    const i = keys.findIndex((l) => l.startsWith(k + ":"));
    if (i >= 0) {
      if (v == null) keys.splice(i, 1);
      else keys[i] = `${k}: ${v}`;
    } else if (v != null) keys[k === "layout" ? "unshift" : "push"](`${k}: ${v}`);
  }
  const head = keys.length
    ? nl(text, ["---", ...keys, "---"].join("\n") + "\n")
    : slide
      ? nl(text, "---\n")
      : "";
  return splice(text, [{ s: sl.span.h, e: sl.span.s, t: head }]);
}
/** Set the slide's `layout:` key ("default" removes it). */
export const setLayout = (text, slide, layout) =>
  setSlideKeys(text, slide, { layout: layout === "default" ? null : layout });

/**
 * Set the slide's speaker notes (the trailing `<!-- ... -->`): added, replaced, or removed when
 * empty.
 */
export function setNotes(text, slide, notes) {
  const sl = parse(text).slides[slide];
  if (!sl) throw new Error(`no slide ${slide + 1}`);
  const n = notes.trim().replace(/-->/g, "-- >"),
    c = sl.span.c,
    tail = text.slice(c, sl.span.e),
    o = tail.indexOf("<!--");
  const body = n.includes("\n") ? `<!--\n${n}\n-->` : `<!-- ${n} -->`;
  if (o < 0)
    return n
      ? splice(text, [
          { s: c, e: c, t: (c && text[c - 1] !== "\n" ? eol(text) : "") + nl(text, `\n${body}\n`) },
        ])
      : text;
  const e = c + tail.lastIndexOf("-->") + 3;
  if (n === sl.notes) return text;
  return splice(text, [
    n
      ? { s: c + o, e, t: nl(text, body) }
      : {
          s: c + tail.slice(0, o).trimEnd().length,
          e: e + (text.slice(e, e + 2) === "\r\n" ? 2 : text[e] === "\n" ? 1 : 0),
          t: "",
        },
  ]);
}

const flat = (sl) =>
  Object.values(sl.regions)
    .flat()
    .filter((it) => it.type !== "md");
/**
 * The source of the given items of a slide, in document order, for pasteItems (the terminal and
 * gauges, one per deck, are skipped).
 */
export const copyItems = (text, slide, ids) =>
  flat(parse(text).slides[slide])
    .filter((it) => ids.includes(itemId(it)) && it.type !== "terminal" && it.type !== "gauges")
    .map((it) => text.slice(it.span.s, it.span.e).replace(/\n?$/, "\n"))
    .join("");

/**
 * Append copied items to a slide with fresh ids (and fresh group ids), x and y moved by dx %:
 * {text, ids} (the new items' ids).
 */
export function pasteItems(text, slide, source, dx = 0) {
  const sl = parse(text).slides[slide];
  if (!sl) throw new Error(`no slide ${slide + 1}`);
  let s = source.replace(/\r\n/g, "\n");
  const ids = [],
    groups = {},
    renamed = {},
    idmap = {},
    fresh = (kind) => newId(text + "\n" + s, kind);
  for (let i = 0; i < flat(parse(s).slides[0]).length; i++) {
    const it = flat(parse(s).slides[0])[i],
      kv = {};
    for (const k of ["x", "y"])
      if (dx && it.opts[k] != null) kv[k] = r1(parseFloat(it.opts[k]) + dx);
    if (it.opts.group)
      kv.group = it.opts.group
        .split("/")
        .map((g) => (groups[g] ||= fresh("g")))
        .join("/");
    if (it.type === "cell" || it.type === "block" || it.type === "output")
      kv.id = fresh(it.type === "cell" ? "cell" : it.type === "output" ? "out" : "text");
    if (it.type === "cell") renamed[it.cell.id] = kv.id;
    idmap[itemId(it)] = kv.id ?? itemId(it);
    ids.push(idmap[itemId(it)]);
    s = setAttrs(s, 0, itemId(it), kv);
  }
  for (let i = 0; i < flat(parse(s).slides[0]).length; i++) {
    // an output pasted with its cell points at the pasted cell
    const it = flat(parse(s).slides[0])[i],
      e = s.indexOf("\n", it.span.s);
    if (it.type === "output" && renamed[it.for])
      s =
        s.slice(0, it.span.s) +
        s.slice(it.span.s, e).replace(/(\{output\}\s*)\S+/, `$1${renamed[it.for]}`) +
        s.slice(e);
  }
  for (const it of flat(parse(s).slides[0])) {
    // a connector's ends and an item's `path` follow the copies when the item they point at was
    // copied too; otherwise they keep the originals
    const o = it.opts,
      own = (k) => Object.hasOwn(idmap, o[k]),
      kv = {};
    if (o.kind === "connector" && own("from") && own("to"))
      Object.assign(kv, { from: idmap[o.from], to: idmap[o.to] });
    if (o.path && own("path")) kv.path = idmap[o.path];
    if (Object.keys(kv).length) s = setAttrs(s, 0, itemId(it), kv);
  }
  const at = sl.span.c;
  return {
    text: ids.length
      ? splice(text, [
          { s: at, e: at, t: (at && text[at - 1] !== "\n" ? eol(text) : "") + nl(text, s) },
        ])
      : text,
    ids,
  };
}

/** The edit functions of this module that a script or an agent may call by name. */
export const FNS = [
  "setAttrs",
  "setRect",
  "setNotes",
  "insertBlock",
  "addSlide",
  "duplicateSlide",
  "deleteSlide",
  "moveSlide",
  "setLayout",
  "copyItems",
  "pasteItems",
];
