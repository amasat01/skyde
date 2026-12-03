// Slide DOM: markdown-it body, theme layouts/boxes, placed blocks, masters, slots for the live
// nodes, view-transition names. buildSlide() turns one parsed slide (deck.js) into a DOM tree whose
// items are empty `.slot`s; mount() then moves the live nodes (cells, outputs, blocks, gauges) into
// them when the slide is shown (nav.js). preview() makes a static copy for the presenter window,
// share and export. Imported by docio, editor, export, format, main, nav, present, presenter and
// share. All text is sanitised (host.ui.sanitize). No S state.
import MarkdownIt from "./vendor/markdown-it.js";
import {
  GAUGES_OVERLAY,
  itemId,
  layoutKey,
  offstage,
  opacityOf,
  parseAttrs,
  place,
} from "./deck.js";
import { mediaUrl, mountMedia, setControl } from "./deckdoc.js";
import { getTheme, layoutLook, logoScale, themeAsset, themeLogo } from "./theme.js";
import * as embed from "./embed.js";
import { mathPlugin, enrich } from "./rich.js";
import { host } from "./host.js";
import { fillQr } from "./qrstyle.js";

const md = new MarkdownIt({ html: true }).use(mathPlugin);
/** The layouts the app draws itself, besides theme layouts (editor.js BUILTIN lists them). */
export const LAYOUTS = ["default", "title", "two-cols", "code"];
/** The 1920 x 1080 stage: one percent of its width / height in px. */
export const PX_PER_PCT_X = 19.2,
  PX_PER_PCT_Y = 10.8;
// a view-transition-name from a prefix and a content hash, so the same heading or image keeps its
// name across slides and morphs
const name = (p, s) => {
  let h = 0;
  for (const c of s) h = (h * 31 + c.charCodeAt(0)) | 0;
  return `${p}${(h >>> 0).toString(36)}`;
};
// element-id-safe version of an item id (SVG marker ids, transition names)
const safe = (s) => s.replace(/[^\w-]/g, "_");
// deck-relative media paths (images, video) are served by the host under /files/ and need the
// page token; absolute, data: and #fragment URLs are left alone
function rewrite(root) {
  for (const m of root.querySelectorAll("img[src],video[src],source[src]")) {
    const s = m.getAttribute("src");
    if (!/^([a-z][\w+.-]*:|\/|#)/i.test(s)) m.setAttribute("src", mediaUrl(decodeURI(s)));
  }
}
/** Text colour: a colour, or a linear-gradient drawn as a text-clipped background. */
const paint = (st, c) =>
  /^linear-gradient\(/.test(c)
    ? Object.assign(st, {
        backgroundImage: c,
        backgroundClip: "text",
        webkitBackgroundClip: "text",
        color: "transparent",
      })
    : (st.color = c);
// markdown -> sanitised DOM; maths and diagrams are filled in by enrich(); inline `color:
// linear-gradient(..)` spans are converted to clipped backgrounds because the sanitiser keeps the
// style but the browser ignores a gradient as `color`
function html(text, opts) {
  const el = document.createElement("div");
  el.className = "md";
  el.innerHTML = host.ui.sanitize(md.render(text));
  rewrite(el);
  enrich(el, opts);
  for (const s of el.querySelectorAll('span[style*="linear-gradient"]')) {
    const st = s.getAttribute("style"),
      c = /color:\s*(linear-gradient\([^;]*)/.exec(st);
    if (c) {
      s.setAttribute("style", st.replace(c[0], ""));
      paint(s.style, c[1]);
    }
  } // inline gradient colour
  return el;
}
// sanitise an author-supplied SVG string (theme backgrounds)
const svg = (s) => host.ui.sanitize(s, { USE_PROFILES: { svg: true, svgFilters: true } });

// a theme box's font setting: "head" and "body" are the theme's font tokens, anything else a family
// name
const fontFamilyFor = (font) => {
  if (font === "head") return "var(--font-head, var(--font))";
  if (font === "body") return "var(--font)";
  return `"${font}", sans-serif`;
};
function box(role, b) {
  const e = document.createElement("div");
  e.className = "box";
  e.dataset.role = role;
  Object.assign(e.style, {
    left: b.x + "%",
    top: b.y + "%",
    width: b.w + "%",
    height: b.h + "%",
    fontSize: b.size + "px",
    color: b.color,
    textAlign: { l: "left", c: "center", r: "right" }[b.align] || "left",
    justifyContent: { t: "flex-start", m: "center", b: "flex-end" }[b.valign] || "flex-start",
    fontWeight: b.bold ? "bold" : "normal",
    fontFamily: fontFamilyFor(b.font),
  });
  return e;
}
/** Position a slot absolutely: p = {x,y,w,h} in % of the stage. */
export function placeAt(el, p) {
  el.classList.add("placed");
  Object.assign(el.style, {
    left: (p.x ?? 0) + "%",
    top: (p.y ?? 0) + "%",
    width: (p.w ?? 30) + "%",
  });
  if (p.h != null) {
    el.style.height = p.h + "%";
    el.classList.add("has-h");
  }
}

/**
 * Whole-box text formatting from the block attributes (size in px, color, font, bold italic
 * underline strike, align, valign); absent = the theme's.
 */
function format(n, o) {
  const st = n.style;
  if (parseFloat(o.size) > 0) st.fontSize = parseFloat(o.size) + "px";
  if (o.color) paint(st, o.color);
  if (o.font) st.fontFamily = /^var\(|,/.test(o.font) ? o.font : `"${o.font}", sans-serif`;
  if (o.bold) st.fontWeight = "bold";
  if (o.italic) st.fontStyle = "italic";
  st.textDecoration = [o.underline && "underline", o.strike && "line-through"]
    .filter(Boolean)
    .join(" ");
  if (/^(left|center|right|justify)$/.test(o.align)) st.textAlign = o.align;
  if (/^(top|middle|bottom)$/.test(o.valign)) n.dataset.valign = o.valign;
  if (o.crop) crop(n, o.crop);
}

/** `crop=l,t,r,b` (% insets of the picture): the box shows only the rest, filling it. */
export function crop(n, c) {
  const [l, t, r, b] = (c || "").split(",").map((v) => parseFloat(v) || 0),
    img = n.querySelector("img");
  if (!img) return;
  const on = l + t + r + b > 0;
  n.style.position = on ? "relative" : "";
  Object.assign(
    img.style,
    on
      ? {
          objectViewBox: `inset(${t}% ${r}% ${b}% ${l}%)`,
          position: "absolute",
          left: 0,
          top: 0,
          width: "100%",
          height: "100%",
          objectFit: "fill",
          maxWidth: "none",
        }
      : {
          objectViewBox: "",
          position: "",
          left: "",
          top: "",
          width: "",
          height: "",
          objectFit: "",
          maxWidth: "",
        },
  );
}

/**
 * Highlight groups of a `:highlight: 1-3|5|7-9` spec: one Set of 1-based line numbers per `|`
 * group.
 */
const hlGroups = (spec) =>
  spec.split("|").map((g) => {
    const s = new Set();
    for (const r of g.split(",")) {
      const [a, b = a] = r.split("-").map(Number);
      for (let i = a; i <= Math.min(b, a + 10000); i++) s.add(i);
    }
    return s;
  });
const build = (n, from) => {
  // build=items: the top-level list items (else paragraphs) appear one per click
  const all = [...n.querySelectorAll(":scope > .md > ul > li, :scope > .md > ol > li")],
    items = all.length ? all : [...n.querySelectorAll(":scope > .md > p")];
  items.forEach((e, i) => {
    e.dataset.step = from + i;
  });
};
/**
 * Steps of a built slide: the highest `step`, a build's last item, or one click past the last
 * highlight group (all lines normal again).
 */
export const stepCount = (el) =>
  Math.max(
    0,
    ...[...el.querySelectorAll("[data-step]")].map((e) => +e.dataset.step),
    ...[...el.querySelectorAll("[data-hl]")].map(
      (e) => +e.dataset.hlFrom + hlGroups(e.dataset.hl).length,
    ),
  );
// entrance and emphasis animations by name (the `anim` and `emph` item attributes), played by fx()
const FX = {
  fade: [{ opacity: 0 }, { opacity: 1 }],
  "fly-left": [
    { translate: "-320px 0", opacity: 0 },
    { translate: "0 0", opacity: 1 },
  ],
  "fly-right": [
    { translate: "320px 0", opacity: 0 },
    { translate: "0 0", opacity: 1 },
  ],
  "fly-up": [
    { translate: "0 240px", opacity: 0 },
    { translate: "0 0", opacity: 1 },
  ],
  zoom: [
    { scale: 0.4, opacity: 0 },
    { scale: 1, opacity: 1 },
  ],
  wipe: [{ clipPath: "inset(0 100% 0 0)" }, { clipPath: "inset(0 0 0 0)" }],
  pulse: [{ scale: 1 }, { scale: 1.12 }, { scale: 1 }],
  grow: [{ scale: 1 }, { scale: 1.3 }, { scale: 1 }],
  dim: [{ opacity: 1 }, { opacity: 0.35 }],
};
// play the entrance/emphasis/path animation of item `e` (a slot) on the slide `el`
function fx(e, el) {
  // the item's step was reached: its entrance (400 ms), then its emphasis, or a move along the line
  // `path` ends at the item's own place; nothing with reduced motion
  if (!e.animate || matchMedia("(prefers-reduced-motion: reduce)").matches) return;
  const L = e.dataset.path && el.querySelector(`.slot[data-iid="${CSS.escape(e.dataset.path)}"]`),
    o = L?.item.opts || {},
    d = L && [
      (/h/.test(o.flip || "") ? -1 : 1) * (parseFloat(o.w) || 0) * PX_PER_PCT_X,
      (/v/.test(o.flip || "") ? -1 : 1) * (parseFloat(o.h) || 0) * PX_PER_PCT_Y,
    ];
  if (d)
    e.animate([{ translate: `${-d[0]}px ${-d[1]}px` }, { translate: "0 0" }], {
      duration: 800,
      easing: "ease-in-out",
    });
  else if (FX[e.dataset.anim]) e.animate(FX[e.dataset.anim], { duration: 400, easing: "ease-out" });
  if (FX[e.dataset.emph])
    e.animate(FX[e.dataset.emph], {
      duration: 400,
      delay: e.dataset.anim || d ? 400 : 0,
      fill: e.dataset.emph === "dim" ? "forwards" : "none",
    }); // dim stays for the rest of the slide's steps
}
/**
 * Show step `n` of a built slide: items after it are hidden, entrance/emphasis animations play when
 * an item is revealed, and each cell's highlight group for this step is applied (`cells` null = a
 * static copy, whose <pre> lines are dimmed directly). Stepping back or jumping more than one step
 * cancels running animations, so persistent effects (dim) do not leak.
 */
export function applyStep(el, n, cells) {
  const far = Math.abs(n - (el._last ?? n)) > 1;
  el._last = n; // stepping back, or entering the slide anew, ends the persistent effects
  for (const e of el.querySelectorAll("[data-step]")) {
    const un = +e.dataset.step > n;
    if (un || far) e.getAnimations?.().forEach((a) => a.cancel());
    if (e._un && !un) fx(e, el);
    e._un = un;
    e.classList.toggle("unrevealed", un);
  }
  for (const s of el.querySelectorAll("[data-hl]")) {
    const g = hlGroups(s.dataset.hl),
      k = n - s.dataset.hlFrom,
      lit = k >= 0 && k < g.length ? g[k] : null,
      pre = !cells && s.querySelector("pre.static");
    cells?.get(s.dataset.for)?.highlight(lit);
    // a static copy dims its lines too: its <pre> holds one span per line
    if (pre)
      [...pre.children].forEach((l, i) => l.classList.toggle("dim", !!lit && !lit.has(i + 1)));
  }
}

/**
 * The one SVG of a `::: shape`: geometry in stage px from w and h (a line or arrow in % of its
 * box, so a zero extent works); fill, stroke, width, dash, opacity, flip, tail.
 */
export function shape(o, id) {
  const k = o.kind || "rect",
    line = k === "line" || k === "arrow",
    num = (v, d) => (v != null && v !== "" && !isNaN(parseFloat(v)) ? parseFloat(v) : d),
    W = num(o.w, 30) * PX_PER_PCT_X,
    H = num(o.h, 20) * PX_PER_PCT_Y,
    w = num(o.width, 3),
    r = Math.min(24, W / 4, H / 4);
  const tok = (v) =>
    v.replace(
      /var\(--(accent\d|fg)\)/g,
      (m, n) => `var(--${n}, var(--${n === "fg" ? "text" : "accent"}))`,
    ); // the theme tokens fall back to the base ones when a deck has no theme
  const st = {
    fill: tok(line ? "none" : o.fill || "var(--accent1)"),
    stroke: tok(o.stroke || (line ? "var(--fg)" : "none")),
    strokeWidth: w + "px",
    fillOpacity: num(o.opacity, 100) / 100,
    strokeDasharray: o.dash ? `${w * 3}px ${w * 2}px` : "",
  };
  const svg = host.ui.svgEl(
      "svg",
      line
        ? { width: "100%", height: "100%" }
        : { viewBox: `0 0 ${W} ${H}`, preserveAspectRatio: "none", width: "100%", height: "100%" },
    ),
    fh = /h/.test(o.flip || ""),
    fv = /v/.test(o.flip || "");
  if (line) {
    const A = [fh ? 100 : 0, fv ? 100 : 0],
      // a connector hands its own route (polyline in % of the box)
      poly = o.poly || [A, [100 - A[0], 100 - A[1]]];
    poly
      .slice(1)
      .forEach((q, i) =>
        svg.append(
          host.ui.svgEl(
            "line",
            { x1: poly[i][0] + "%", y1: poly[i][1] + "%", x2: q[0] + "%", y2: q[1] + "%" },
            { ...st, strokeLinecap: o.poly ? "square" : "" },
          ),
        ),
      );
    if (k === "arrow") {
      const m = host.ui.svgEl("marker", {
        id: `ah-${safe(id)}`,
        markerWidth: 4,
        markerHeight: 4,
        refX: 3,
        refY: 2,
        orient: "auto",
      });
      m.append(host.ui.svgEl("path", { d: "M0,0 L4,2 L0,4 z", fill: "context-stroke" }));
      svg.lastChild.setAttribute("marker-end", `url(#ah-${safe(id)})`);
      svg.prepend(host.ui.svgEl("defs", {}));
      svg.firstChild.append(m);
    }
  } else if (k === "ink")
    svg.append(
      host.ui.svgEl(
        "path",
        { d: o.d || "" },
        {
          ...st,
          fill: "none",
          stroke: o.stroke || "#ff3b3b",
          strokeOpacity: num(o.opacity, 100) / 100,
          strokeLinecap: "round",
          strokeLinejoin: "round",
        },
      ),
    );
  else if (k === "ellipse")
    svg.append(host.ui.svgEl("ellipse", { cx: W / 2, cy: H / 2, rx: W / 2, ry: H / 2 }, st));
  else {
    svg.append(
      host.ui.svgEl("rect", { width: W, height: H, ...(k === "rect" ? {} : { rx: r, ry: r }) }, st),
    );
    if (k === "callout") {
      // the tail: a filled wedge over the box edge, stroked on its two sides only
      const [dx, dy] = (o.tail || "20,130").split(",").map((v) => num(v, 0)),
        tx = (dx / 100) * W,
        ty = (dy / 100) * H,
        v = Math.abs(ty - H / 2) / H >= Math.abs(tx - W / 2) / W,
        c = (x, lo, hi) => Math.max(lo, Math.min(hi, x));
      const b = v
          ? [c(tx, W * 0.15, W * 0.85), ty > H / 2 ? H : 0]
          : [tx > W / 2 ? W : 0, c(ty, H * 0.15, H * 0.85)],
        hw = (v ? W : H) * 0.07,
        s = (v ? (ty > H / 2 ? -1 : 1) : tx > W / 2 ? -1 : 1) * w;
      const p = (a, d) => (v ? [b[0] + a, b[1] + d] : [b[0] + d, b[1] + a]),
        pts = [p(-hw, s), p(-hw, 0), [tx, ty], p(hw, 0), p(hw, s)].map((q) => q.join(","));
      svg.append(
        host.ui.svgEl("polygon", { points: pts.join(" ") }, { ...st, stroke: "none" }),
        host.ui.svgEl("polyline", { points: pts.slice(1, 4).join(" ") }, { ...st, fill: "none" }),
      );
    }
  }
  return svg;
}

/**
 * The slide's look from its keys: `background` (colour, gradient or an image path;
 * `background-size` cover|contain), else the deck's `template_background` (the same kinds of value,
 * drawn behind every slide), and `text` light|dark (readable text tokens).
 */
function slideLook(el, slide) {
  const m = slide.meta,
    v = m.background || slide.master.template_background;
  if (v) {
    const img = !CSS.supports("background", v),
      src = /^([a-z][\w+.-]*:|\/)/i.test(v) ? v : mediaUrl(v);
    el.dataset.bg = "";
    el.style.background = img
      ? `center / ${m["background-size"] === "contain" ? "contain" : "cover"} ` +
        `no-repeat url("${src}")`
      : v;
  }
  if (m.text === "light" || m.text === "dark") el.dataset.text = m.text;
}

// the grip: a tab above the box's corner that moves it (cells and the terminal move by it only,
// the rest of their box is live content)
const addGrip = (s) => {
  const g = document.createElement("b");
  g.className = "grip";
  g.title = "Drag to move";
  s.append(g);
};
// the four corner handles that resize a box in Edit mode
const addHandles = (s) => {
  for (const c of ["nw", "ne", "sw", "se"]) {
    const h = document.createElement("i");
    h.className = "h";
    h.dataset.c = c;
    s.append(h);
  }
};
/**
 * The Edit-mode slot laid over a layout box (title, body, left, right): an item of type `box`
 * that the editor selects, moves and resizes like a block. Only its four border strips, handles
 * and grip take the pointer; the box's content is hit as itself. The page builds one per box after
 * each render, never inside a slide that is presented or exported.
 */
export function boxSlot(role) {
  const s = document.createElement("div");
  s.className = "slot lbox";
  s.item = { type: "box", role, opts: {} };
  s.dataset.iid = "box:" + role;
  for (const side of "nesw") {
    const edge = document.createElement("i");
    edge.className = "edge";
    edge.dataset.side = side;
    s.append(edge);
  }
  addHandles(s);
  addGrip(s);
  return s;
}
/**
 * The Edit-mode slot over the deck's gauges overlay (the `gauges:` key): a box slot whose key is
 * GAUGES_OVERLAY, so the editor selects, moves and resizes it with the same handles.
 */
export function overlaySlot() {
  const s = boxSlot("gauges");
  s.classList.add("overlay");
  s.item = { type: "overlay", opts: {} };
  s.dataset.iid = GAUGES_OVERLAY;
  return s;
}
// The block node (text, shape, icon, picture) is built once per block id and reused when the slide
// is rebuilt (first definition wins).
function blockNode(it, ctx) {
  if (ctx.blocks.has(it.id)) return;
  const n = document.createElement("div");
  n.className = "block";
  n.append(html(it.text, it.opts));
  if (it.shape) {
    n.classList.add("shape");
    n.prepend(shape(it.opts, it.id));
  }
  if (it.icon) (n.classList.add("icon"), n.replaceChildren(host.ui.icon(it.opts)));
  if (it.opts.build === "items") build(n, parseInt(it.opts.step) || 1);
  n.style.viewTransitionName = "b-" + safe(it.id);
  format(n, it.opts);
  ctx.blocks.set(it.id, n);
}
// Mark the slot with what it holds (data-for, data-output, data-block, ...): mount() and the editor
// find slots by these attributes.
function markKind(s, it, ctx) {
  switch (it.type) {
    case "cell":
      s.dataset.for = it.cell.id;
      s.dataset.lang = it.cell.lang; // a static copy colours the code as the cell does
      addGrip(s);
      break;
    case "terminal":
      s.dataset.terminal = "";
      addGrip(s);
      break;
    case "output": {
      s.dataset.output = it.for;
      const b = Object.assign(document.createElement("button"), {
        type: "button",
        className: "runb",
        textContent: "\u25b6",
        title: "Run cell",
        ariaLabel: "Run cell",
      });
      s.append(b);
      break;
    }
    case "media":
      s.dataset.media = it.for;
      for (const k of ["soft", "radius"])
        // this block's own edge, over the deck's `panel`
        if (it.opts[k]) s.style.setProperty(`--deck-panel-${k}`, it.opts[k]);
      break;
    case "web":
      s.dataset.web = it.for;
      break;
    case "embed":
      s.dataset.embed = it.for;
      break;
    case "block":
      s.dataset.block = it.id;
      blockNode(it, ctx);
      addGrip(s);
      break;
    case "control":
      s.dataset.control = "";
      break;
    case "qr":
      // slot.qrDeck: the deck layer of the style (`qr:` key); slot.logoImage: the picture of
      // `logo=deck|<path>` (read by qrstyle.js, qrpanel.js)
      s.dataset.qr = "";
      s.qrOpts = it.opts; // read back by qrstyle.js `renderFor` and `refreshQr`
      s.qrDeck = ctx.qrDeck;
      s.logoImage = qrLogo(it.opts.logo || parseAttrs(ctx.qrDeck).logo, ctx.logo);
      break;
    case "gauges":
      s.dataset.gauges = ""; // the one shared gauges element is mounted here
      break;
    default:
      break; // md never reaches here
  }
}
// The limited cell look from the item options: panel colour, border, corners and editor font size
// (the syntax colours never change).
function cellLook(s, it) {
  // the limited cell look: panel colour, border and corners (the syntax colours never change),
  // editor font size
  const o = it.opts,
    n = /^accent([1-6])$/.exec(o.bg)?.[1],
    bg =
      {
        transparent: "transparent",
        lighter: "color-mix(in srgb, var(--code-bg, var(--surface)) 82%, white)",
        darker: "color-mix(in srgb, var(--code-bg, var(--surface)) 82%, black)",
      }[o.bg] ||
      (n &&
        `color-mix(in srgb, var(--accent${n}, var(--accent)) 14%, var(--code-bg, var(--surface)))`);
  const bd =
      {
        none: "transparent",
        subtle: "color-mix(in srgb, var(--border) 45%, transparent)",
        accent: "var(--accent1, var(--accent))",
      }[o.border] || (/^#[0-9a-f]{6}$/i.test(o.border) ? o.border : undefined),
    rd = { square: "0", rounded: "16px" }[o.radius];
  for (const [k, v] of [
    ["bg", bg],
    ["bd", bd],
    ["rd", rd],
    ["cs", parseFloat(o["code-size"]) > 0 && parseFloat(o["code-size"]) + "px"],
  ])
    if (v) {
      s.dataset["c" + k] = "";
      s.style.setProperty("--c" + k, v);
    }
}
// the kinds whose `opacity` fades their panel (background and border) and keeps the content opaque;
// every other kind, but a shape (which fades its fill), fades as a whole
const PANEL_KINDS = new Set(["cell"]);
/**
 * Draw the item's `opacity` (a number 0..100, or null for none) on its slot: `--op` for the CSS,
 * `data-sop` (panel) or `data-op` (whole item) for the kind, `data-faint` at 20 or less so the
 * editor can outline an item that is hard to see. A shape draws its own fill opacity instead.
 */
export function drawOpacity(s, value) {
  for (const k of ["op", "sop", "faint"]) delete s.dataset[k];
  s.style.removeProperty("--op");
  if (value === null || s.item.shape) return;
  s.dataset[PANEL_KINDS.has(s.item.type) ? "sop" : "op"] = "";
  s.style.setProperty("--op", value + "%");
  if (value <= 20) s.dataset.faint = "";
}
// one empty slot per item: data attributes say what it is (for, output, block, media, web, control,
// qr, gauges, terminal) so mount() and the editor can find it; block nodes are built once per id
// and reused
function slotFor(it, ctx) {
  const s = document.createElement("div");
  s.className = "slot";
  s.item = it; // the parsed deck item of this slot; read by the editor modules, set only here
  if (+it.opts?.z) s.style.zIndex = it.opts.z;
  const o0 = it.opts || {};
  s.dataset.iid = itemId(it);
  if (parseFloat(o0.rotate)) {
    s.style.rotate = parseFloat(o0.rotate) + "deg";
    s.dataset.rot = "";
  } // any placed item turns about its centre
  for (const k of ["anim", "emph", "path"]) if (o0[k]) s.dataset[k] = o0[k];
  drawOpacity(s, opacityOf(o0.opacity));
  // `:fade-in: true`: the output area of a cell or {output} box fades in when output first arrives
  if (o0["fade-in"] === "true" && (it.type === "cell" || it.type === "output"))
    s.dataset.fadeIn = "";
  if (it.shape && o0.kind === "connector") s.dataset.conn = ""; // placed and drawn by wire()
  // on the pasteboard: dimmed in Edit mode, never drawn otherwise (css)
  if (offstage(place(it))) s.dataset.pb = "";
  addHandles(s);
  markKind(s, it, ctx);
  if (it.type === "cell") cellLook(s, it);
  // `:show: none`: faded in Edit mode, not drawn while presenting, in previews and in exports
  if (it.type === "cell" && it.opts.show === "none") s.dataset.hidden = "";
  if (["scale", "scroll"].includes(it.opts?.fit) && (it.type === "cell" || it.type === "output"))
    s.dataset.fit = it.opts.fit;
  const st = parseInt(it.opts?.step);
  if (st >= 1 && it.opts.build !== "items") s.dataset.step = String(st);
  if (it.type === "cell" && it.opts.highlight) {
    s.dataset.hl = it.opts.highlight;
    s.dataset.hlFrom = String(st >= 1 ? st : 1);
  }
  return s;
}

/**
 * The parts of a region that are not the slide's title: the children of its markdown runs and its
 * other items, in order. The editor measures the body box from them.
 */
export const bodyParts = (unit) =>
  [...unit.children]
    .flatMap((c) => (c.classList.contains("md") ? [...c.children] : [c]))
    .filter((c) => !c.matches("[data-box=title]"));
/**
 * The elements where layout box `unit` lies on the slide: a body box that also holds the slide's
 * title lies where its body parts are, so the body is never placed over the title.
 */
export const boxParts = (unit) =>
  unit.dataset.box === "body" && unit.querySelector("[data-box=title]") ? bodyParts(unit) : [unit];
// The unit of the default region's body: the region itself while it follows the layout; once the
// slide moved the body (`moved`), its parts go into a box of their own on the slide `el`, so the
// title stays where it is.
function bodyUnit(r, el, moved) {
  if (!moved) return r;
  const md = r.querySelector("[data-box=title]")?.closest(".md");
  if (md && md.children.length > 1) {
    const rest = md.cloneNode(false);
    rest.append(...[...md.children].filter((c) => !c.matches("[data-box=title]")));
    md.after(rest);
  }
  const unit = document.createElement("div");
  unit.className = "body-box";
  unit.append(...[...r.children].filter((c) => c !== md));
  el.append(unit);
  return unit;
}

/**
 * The theme's layout for a slide's layout name (through the theme's aliases; "default" is its
 * first layout), or null when the theme has none by that name.
 */
export function themeLayout(layout) {
  const theme = getTheme(),
    layouts = theme?.layouts || {};
  return (
    (theme &&
      (layouts[layout] ||
        layouts[theme.aliases?.[layout]] ||
        (layout === "default" ? Object.values(layouts)[0] : null))) ||
    null
  );
}

// the text style the template edit gives a piece (`<role>_size`, `_color`, `_font`, `_bold`)
function textStyle(tpl, role, unit) {
  const { [`${role}_size`]: size, [`${role}_color`]: color } = tpl,
    { [`${role}_font`]: font, [`${role}_bold`]: bold } = tpl,
    { [`${role}_align`]: align, [`${role}_valign`]: valign } = tpl;
  if (size) unit.style.fontSize = size + "px";
  if (color) unit.style.color = color;
  if (font) unit.style.fontFamily = `"${font}", sans-serif`;
  if (bold !== undefined) unit.style.fontWeight = bold ? "bold" : "normal";
  if (align) unit.style.textAlign = align;
  if (valign && unit.style.display !== "none") {
    // the text sits at the top, middle or bottom of the piece's frame: a column that spreads out
    Object.assign(unit.style, {
      display: "flex",
      flexDirection: "column",
      justifyContent: { top: "flex-start", middle: "center", bottom: "flex-end" }[valign],
    });
  }
}
// A picture of the layout's own artwork (the theme's `pictures` entry {name, x, y, w, h, href,
// ratio}) as a piece named by its name with `-` for spaces. `data-ratio` is the width over the
// height of the picture, which the editor keeps when it resizes the piece.
function artwork(pic, claim) {
  const img = node("img", "", {
    src: /^(data:|\/|https?:)/.test(pic.href) ? pic.href : themeAsset(pic.href),
    alt: "",
    draggable: "false",
  });
  const unit = node("div", "art", { "data-art": "", "data-ratio": pic.ratio });
  unit.append(img);
  if (pic.crop) {
    // the picture's `crop` [l, t, r, b] are fractions cut from each side: the frame shows the
    // rest, stretched, so the whole picture is drawn larger and shifted by what is cut
    const [l, t, r, b] = pic.crop,
      w = 1 - l - r,
      h = 1 - t - b;
    Object.assign(img.style, {
      position: "absolute",
      width: 100 / w + "%",
      height: 100 / h + "%",
      left: (-l / w) * 100 + "%",
      top: (-t / h) * 100 + "%",
    });
  } else Object.assign(img.style, { width: "100%", height: "100%" });
  placeAt(unit, pic);
  claim(layoutKey(pic.name), unit);
  return unit;
}
/**
 * How a slide's layout pieces are placed: `placeOf(role)` is where a piece lies (the slide's own
 * `boxes:` entry, else the deck's template edit; Edit template shows the template layer, so the
 * slide's own places are left out), and `claim(role, unit)` marks the element that holds a piece
 * `data-box=<role>` and puts it there, or hides it. The unit of a role is claimed once.
 */
function claimer(slide, ctx) {
  // the text style a piece gets: the slide's own `style:` over the layout's template edit (Edit
  // template shows the template layer alone)
  const tpl = slide.template,
    look = ctx.template ? tpl : { ...tpl, ...slide.style },
    placeOf = (role) =>
      (ctx.template ? null : slide.boxes[role]) ||
      (typeof tpl[role] === "object" ? tpl[role] : null);
  const claim = (role, unit) => {
    if (!unit || unit.dataset.box) return;
    unit.dataset.box = role;
    const at = placeOf(role);
    if (at) placeAt(unit, at);
    else if (tpl[role] === "hidden") unit.style.display = "none";
    textStyle(look, role, unit);
  };
  return { placeOf, claim };
}

/**
 * Build one slide's DOM: {el, gauges}. Slots start empty; mount() moves the live nodes in.
 * ctx.blocks: block id -> node (the first definition wins).
 */
export function buildSlide(slide, index, count, ctx) {
  ctx.qrDeck = slide.master.qr;
  ctx.logo = slide.master.logo || themeLogo(); // for {qr} items
  const theme = getTheme();
  if (theme?.native) return nativeSlide(slide, index, count, ctx, theme.native);
  let layout = slide.layout;
  const L = themeLayout(layout);
  if (!L && !LAYOUTS.includes(layout)) {
    console.warn(`unknown layout "${layout}", using default`);
    layout = "default";
  }
  const el = document.createElement("div");
  el.className = "slide";
  el.dataset.layout = layout;
  slideLook(el, slide);
  const bs = L?.boxes?.body?.size;
  if (bs) el.style.setProperty("--body-size", bs + "px");
  // the layout's boxes, the title one drawn from the named slot when the deck's template edit for
  // this layout picks one
  // only the template's own logo takes `logo_size`
  const tpl = slide.template,
    slot = L?.slots?.find((s) => s.name === tpl.title_slot),
    layoutBox = (role) =>
      role === "title" && slot
        ? { ...L.boxes?.title, ...slot }
        : role === "logo" && L?.boxes?.logo && !slide.master.logo
          ? { ...L.boxes.logo, ...scaledFrame(L.boxes.logo) }
          : L?.boxes?.[role],
    boxes = {},
    getBox = (role) =>
      boxes[role] ||
      (layoutBox(role) ? (boxes[role] = el.appendChild(box(role, layoutBox(role)))) : null),
    { placeOf, claim } = claimer(slide, ctx);
  if (L) {
    el.dataset.themed = "";
    if (!el.dataset.text) layoutLook(el, L.tokens);
    const bg = document.createElement("div");
    bg.className = "bg";
    bg.innerHTML = svg(L.background || theme.master?.background || "");
    el.append(bg);
    for (const pic of L.pictures || []) el.append(artwork(pic, claim));
  }
  for (const [region, items] of Object.entries(slide.regions)) {
    const r = document.createElement("div");
    r.className = "region";
    r.dataset.region = region;
    for (const it of items) {
      if (it.type === "md") {
        r.append(html(it.text));
        continue;
      }
      const s = slotFor(it, ctx),
        p = place(it);
      if (p) {
        placeAt(s, p);
        el.append(s);
      } else r.append(s);
    }
    const h = region === "default" && r.querySelector(".md h1, .md h2, .md h3"),
      t = h && L && getBox("title");
    if (t) t.append(h);
    claim("title", t || h);
    const role = region === "default" ? "body" : region,
      hasBody = bodyParts(r).length > 0;
    if (!L) {
      el.append(r);
      if (hasBody) claim(role, role === "body" ? bodyUnit(r, el, placeOf("body") || tpl.body) : r);
      continue;
    }
    const home =
      region === "default"
        ? getBox("body") || getBox("subtitle")
        : getBox(region === "right" ? "body2" : "body") || getBox("body");
    // a heading no title box took stays in the region, which then shows it like body text
    if (hasBody || region !== "default" || (h && !t)) (home || el).append(r);
    if (hasBody) claim(role, home);
  }
  masters(el, slide.master, index, count, getBox, claim, ctx.template && !!getBox("footer"));
  summary(el, slide, ctx);
  const seen = new Set(),
    tag = (e, n) => {
      if (!seen.has(n)) {
        seen.add(n);
        e.style.viewTransitionName = n;
      }
    };
  for (const h of el.querySelectorAll("h1,h2,h3,h4,h5,h6")) tag(h, name("h", h.textContent.trim()));
  for (const i of el.querySelectorAll(".md img")) tag(i, name("i", i.getAttribute("src")));
  wire(el);
  return {
    el,
    gauges: !!el.querySelector("[data-gauges]"),
    blocks: !!el.querySelector("[data-block]"),
  };
}

// create an element with a class and attributes
const node = (tag, cls, attrs) => {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  for (const [k, v] of Object.entries(attrs || {})) e.setAttribute(k, v);
  return e;
};
// a theme's header/footer HTML snapshot as sanitised nodes (cache assets need the page token)
const snapshot = (h) => {
  // sanitised; cache assets need the page token
  const d = node("div");
  d.innerHTML = host.ui.sanitize(h);
  for (const i of d.querySelectorAll('img[src^="/plugins/slides/api/theme_asset/"]'))
    i.src = host.url(i.getAttribute("src"));
  return [...d.childNodes];
};
/**
 * The picture of a QR `logo` setting: a deck-relative path or `deck` (the deck or theme logo),
 * as a URL the page can load, else null.
 */
const qrLogo = (lg, deckLogo) => {
  if (!lg || lg === "none") return null;
  const i = document.createElement("img"),
    w = document.createElement("div");
  i.setAttribute("src", lg === "deck" ? deckLogo || "" : lg);
  w.append(i);
  rewrite(w);
  return i.getAttribute("src") || null;
};
/**
 * The QR look the presenter window shows: the deck layer, the first {qr} item's options and its
 * picture (for qrstyle's `ambient`).
 */
export function qrFromDeck(d) {
  const it = d.slides.flatMap((s) => Object.values(s.regions).flat()).find((i) => i.type === "qr"),
    m = d.slides[0]?.master || {};
  return {
    deck: m.qr,
    opts: it?.opts,
    logo: qrLogo(it?.opts.logo || parseAttrs(m.qr).logo, m.logo || themeLogo()),
  };
}
/**
 * The title of a slide: its first `#`..`###` line, markup stripped (the docs layout lists them).
 */
export const slideTitle = (slide) => {
  for (const it of slide.regions.default || []) {
    const m = it.type === "md" && /^#{1,3}\s+(.*)$/m.exec(it.text);
    if (m) return m[1].replace(/[*_`]/g, "");
  }
  return "";
};

// A native-theme slide: .docs-native root (the compiled site's CSS applies inside it), the site's
// article chain, its header snapshot inside the chain (where the real page has it, so padding and
// widths match), then the slide's regions. Layouts: docs (sidebar with the deck's slide titles in
// the docs' nav classes), title, default, two-cols, code.
function nativeSlide(slide, index, count, ctx, nat) {
  const layout = ["docs", "title", "two-cols", "code"].includes(slide.layout)
    ? slide.layout
    : "default";
  const el = node("div", "slide nat", { "data-layout": layout }),
    { class: cls, ...attrs } = nat.html_attrs || {};
  slideLook(el, slide);
  // the deck's `theme:` background and text win over the site's, as over a template layout's
  if (!el.dataset.text) layoutLook(el, null);
  const root = el.appendChild(
      node("div", ["docs-native", cls, nat.body_class].filter(Boolean).join(" "), attrs),
    ),
    chain = [root];
  for (const c of nat.article) chain.push(chain.at(-1).appendChild(node(c.tag, c.class, c.attrs)));
  const inner = chain.at(-1),
    body = node("div", "nat-body", { "data-layout": layout });
  if (layout === "docs") {
    const sb = nat.sidebar || {},
      mi = Math.max(1, nat.article.findIndex((c) => c.tag === "main") + 1),
      nav = node("nav", "nat-nav bd-docs-nav"),
      ul = nav.appendChild(node("ul", sb.ul));
    (ctx.titles || []).forEach((t, i) => {
      const li = ul.appendChild(
          node("li", [sb.li, i === index && sb.current_li].filter(Boolean).join(" ")),
        ),
        a = li.appendChild(
          node("a", [sb.a, i === index && (sb.current_a || "active")].filter(Boolean).join(" ")),
        );
      a.textContent = t || `Slide ${i + 1}`;
      if (i === index) a.setAttribute("aria-current", "page");
    });
    chain[mi - 1].insertBefore(nav, chain[mi]);
  }
  if (nat.header && slide.master.template_header !== "false") {
    inner.append(...snapshot(nat.header));
  }
  // the site's logo, in its header, is the `logo` piece
  const siteLogo = inner.querySelector("img") || themeLogoPiece(layout);
  inner.append(body);
  if (nat.footer && slide.master.template_footer) inner.append(...snapshot(nat.footer));
  // a piece the slide or the template places leaves the site's flow for the docs root, whose
  // percentages are the stage's (the site's own boxes may be positioned)
  const { placeOf, claim } = claimer(slide, ctx),
    claimIn = (role, unit) => {
      claim(role, unit);
      // `unit` is falsy where the slide has no such piece (a column region has no title), as
      // claim() takes it
      if (unit && unit.classList.contains("placed")) root.append(unit);
    };
  claimIn("logo", siteLogo);
  for (const [region, items] of Object.entries(slide.regions)) {
    const r = body.appendChild(node("div", "region", { "data-region": region }));
    for (const it of items) {
      if (it.type === "md") {
        r.append(html(it.text));
        continue;
      }
      const s = slotFor(it, ctx),
        p = place(it);
      if (p) {
        placeAt(s, p);
        el.append(s);
      } else r.append(s);
    }
    const h = region === "default" && r.querySelector(".md h1, .md h2, .md h3"),
      role = region === "default" ? "body" : region;
    claimIn("title", h);
    if (bodyParts(r).length)
      claimIn(
        role,
        role === "body" ? bodyUnit(r, root, placeOf("body") || slide.template.body) : r,
      );
  }
  if (layout === "title")
    body.querySelector(".md a")?.classList.add("btn", "btn-primary", "nat-cta");
  masters(
    el,
    { ...slide.master, logo: null, header: null, themeLogo: false },
    index,
    count,
    () => null,
    claim,
    ctx.template,
  );
  summary(el, slide, ctx);
  const seen = new Set(),
    tag = (e, n) => {
      if (!seen.has(n)) {
        seen.add(n);
        e.style.viewTransitionName = n;
      }
    };
  for (const h of body.querySelectorAll("h1,h2,h3,h4,h5,h6"))
    tag(h, name("h", h.textContent.trim()));
  for (const i of body.querySelectorAll(".md img")) tag(i, name("i", i.getAttribute("src")));
  wire(el);
  return {
    el,
    gauges: !!el.querySelector("[data-gauges]"),
    blocks: !!el.querySelector("[data-block]"),
  };
}

// The frame {x, y, w, h} of the theme's own logo as the deck's `logo_size` makes it: scaled about
// its centre, so that the rect the page draws is the rect a drag writes.
function scaledFrame({ x, y, w, h }) {
  const s = logoScale();
  return { x: x + (w * (1 - s)) / 2, y: y + (h * (1 - s)) / 2, w: w * s, h: h * s };
}
/**
 * The theme's own logo as the `logo` piece of a site-flow slide whose site header has no picture:
 * placed where the layout's `logo` box lies (a layout the theme does not name takes the default
 * layout's), or null when the theme has no logo or the layout carries none.
 */
function themeLogoPiece(layout) {
  const src = themeLogo(),
    place = (themeLayout(layout) || themeLayout("default"))?.boxes?.logo;
  if (!src || !place) return null;
  const img = node("img", "logo theme-logo", { src, alt: "", draggable: "false" });
  placeAt(img, scaledFrame(place));
  return img;
}

// footer / header / logo / page numbers: the theme's footer/date/slide_number boxes, else a default
// corner.
/**
 * `summary: true`: one tile per section (a scaled preview of its first slide, the name under
 * it); a click while presenting jumps there (index.js). The sections ride on ctx.titles.
 */
function summary(el, slide, ctx) {
  if (slide.meta.summary !== "true") return;
  const g = el.appendChild(node("div", "summary"));
  const t = ctx.titles,
    // the tiles' own previews carry no sections: no recursion
    plain = Object.assign([...(t || [])], { slides: t?.slides });
  for (const s of t?.sections || []) {
    const b = g.appendChild(node("button", "tile", { type: "button", "data-i": s.i })),
      fr = b.appendChild(node("div", "pv-frame")),
      sl = t.slides[s.i],
      pv = preview(sl, new Map(sl.cells.map((c) => [c.id, c.code])), s.i, t.length, plain);
    fr.append(pv);
    b.append(node("b"));
    b.lastChild.textContent = s.name;
    new ResizeObserver(() => {
      if (pv.offsetWidth) pv.style.transform = `scale(${fr.clientWidth / pv.offsetWidth})`;
    }).observe(fr);
  }
}
// footer, header, logo and page number: into the theme's boxes when it has them, else a default
// corner element
function masters(el, m, index, count, getBox, claim, offerFooter) {
  // `piece` is the template piece the element is (null: none)
  const put = (role, fb, piece, ...kids) => {
    const b =
      getBox(role) || Object.assign(document.createElement("div"), { className: "m-" + fb });
    b.classList.add("master");
    if (piece) claim(piece, b);
    b.append(...kids);
    if (!b.parentNode) el.append(b);
    return b;
  };
  const text = (t) => document.createTextNode(t);
  // Edit template offers the footer piece before the deck has footer text (offerFooter)
  if (m.footer || offerFooter)
    put("footer", "footer", "footer", ...(m.footer ? [text(m.footer)] : []));
  if (m.header) put("header", "header", null, text(m.header));
  // a site-flow slide draws the theme's logo itself, as a piece (`themeLogo: false`)
  const logo = m.logo || (m.themeLogo === false ? "" : themeLogo());
  if (logo) {
    const i = document.createElement("img");
    i.src = logo;
    i.className = m.logo ? "logo" : "logo theme-logo";
    const w = document.createElement("div");
    w.append(i);
    rewrite(w);
    // the layout's `logo` box when it has one (a web theme's; its frame already has `logo_size`),
    // else the date box, in which the picture takes `logo_size` of the box (a placed box is the
    // piece itself and is not scaled again)
    const hasBox = !!getBox("logo"),
      box = put(hasBox ? "logo" : "date", "logo", "logo", i);
    if (!m.logo && !hasBox && !box.classList.contains("placed"))
      Object.assign(i.style, {
        maxWidth: logoScale() * 100 + "%",
        maxHeight: logoScale() * 100 + "%",
      });
  }
  if (m.page_numbers) put("slide_number", "number", "number", text(String(index + 1)));
}

/** Put the live nodes (cells, outputs, blocks, gauges) of slide `s` into its slots. */
export function mount(s, cells, blocks, style = "exhibit") {
  const slots = [...s.el.querySelectorAll(".slot")],
    by = (k) => slots.filter((x) => k in x.dataset);
  for (const slot of by("for")) {
    if (
      slot.dataset.hidden !== undefined &&
      !s.el.querySelector(`[data-output="${CSS.escape(slot.dataset.for)}"]`)
    )
      slot.dataset.nooutput = "";
    const c = cells.get(slot.dataset.for);
    c.el.dataset.show = slot.item.opts.show || "both";
    c.el.dataset.style = slot.item.opts.style || style;
    // The `:timeout:` option (seconds) travels through the DOM: deckrun.js run() reads it back with
    // parseFloat(c.el.dataset.timeout) and sends it with `execute`; cell.js shows it in the
    // "Stopped after N s" status. Empty string = no limit.
    c.el.dataset.timeout = slot.item.opts.timeout || "";
    // `:run: never` shows the "Not run live" label and hides the cell's run button (CSS)
    c.el.dataset.run = slot.item.opts.run || "";
    c.home();
    slot.append(c.el);
  }
  for (const slot of by("output")) {
    const c = cells.get(slot.dataset.output);
    c.placeOut(slot);
    slot.toggleAttribute("data-never", c.el.dataset.run === "never"); // hides its run button
  }
  for (const slot of by("block")) slot.append(blocks.get(slot.dataset.block));
  for (const slot of by("gauges")) host.outputs.mount(slot, { kind: "gauges" });
  for (const slot of by("media")) mountMedia(slot, slot.dataset.media);
  for (const slot of by("web")) host.outputs.mount(slot, { ...slot.item, kind: "web" });
  for (const slot of by("embed")) embed.fill(slot, slot.item);
  for (const slot of by("control"))
    host.outputs.mount(slot, { ...slot.item, kind: "control" }, { onControl: setControl });
  for (const slot of by("qr")) fillQr(slot, slot.item);
  // the terminal follows the slide: into its slot, or back to the dock when it has none
  const terminalSlot = by("terminal")[0];
  if (terminalSlot) terminal = host.outputs.mount(terminalSlot, { kind: "terminal" });
  else terminal = terminal?.release() ?? null;
  wire(s.el); // the connectors' arrows go in once the blocks are mounted
}

/** The host's terminal item while a slide shows it in its slot, else null. */
let terminal = null;

/** A static copy of a slide (presenter, thumbnails, exports): code coloured, no live nodes. */
export function preview(slide, codes, index, count, titles, step) {
  const ctx = { blocks: new Map(), titles },
    s = buildSlide(slide, index, count, ctx);
  for (const slot of s.el.querySelectorAll(".slot")) {
    if ("for" in slot.dataset) {
      const p = document.createElement("pre");
      p.className = "static";
      p.append(...host.outputs.codeLines(codes.get(slot.dataset.for) ?? "", slot.dataset.lang));
      slot.append(p);
    } else if ("block" in slot.dataset) slot.append(ctx.blocks.get(slot.dataset.block));
    else if ("embed" in slot.dataset) embed.fillStatic(slot, slot.item);
  }
  wire(s.el);
  if (step != null) applyStep(s.el, step);
  return s.el;
}

// connector path between two edge midpoints a and b (in % of the connector's box); aDir/bDir say
// whether each end leaves its item horizontally ("h") or vertically ("v"): same direction gives a Z
// with a mid segment, different directions a single L bend
const elbowRoute = (a, b, aDir, bDir) => {
  if (aDir !== bDir) return aDir === "h" ? [a, [b[0], a[1]], b] : [a, [a[0], b[1]], b];
  const midX = (a[0] + b[0]) / 2,
    midY = (a[1] + b[1]) / 2;
  return aDir === "h" ? [a, [midX, a[1]], [midX, b[1]], b] : [a, [a[0], midY], [b[0], midY], b];
};
/**
 * Draw every connector of a slide (`::: shape {kind=connector from=<id> to=<id>
 * route=straight|elbow}`) between the nearest edge midpoints of its two items, with an arrowhead
 * at the target. Reads the items' placed rects from their styles, so the editor calls it again
 * while an item moves. An end that is missing or not placed hides the connector.
 */
export function wire(root) {
  const slots = [...root.querySelectorAll(".slot")],
    rectOfSlot = (s) =>
      s && s.classList.contains("placed")
        ? ["left", "top", "width", "height"].map((k) => parseFloat(s.style[k]))
        : null;
  for (const s of root.querySelectorAll(".slot[data-conn]")) {
    const o = s.item.opts,
      ra = rectOfSlot(slots.find((x) => x.dataset.iid === o.from)),
      rb = rectOfSlot(slots.find((x) => x.dataset.iid === o.to));
    s.style.display = ra && rb && !isNaN(ra[3] + rb[3]) ? "" : "none";
    if (s.style.display) continue;
    const ends = (r) => [
      [r[0] + r[2] / 2, r[1], "v"],
      [r[0] + r[2] / 2, r[1] + r[3], "v"],
      [r[0], r[1] + r[3] / 2, "h"],
      [r[0] + r[2], r[1] + r[3] / 2, "h"],
    ];
    let best;
    for (const p of ends(ra))
      for (const q of ends(rb)) {
        const d = Math.hypot((p[0] - q[0]) * PX_PER_PCT_X, (p[1] - q[1]) * PX_PER_PCT_Y);
        if (!best || d < best[0]) best = [d, p, q];
      }
    const [, p, q] = best,
      X = Math.min(p[0], q[0]) - 1,
      Y = Math.min(p[1], q[1]) - 1.5,
      W = Math.abs(p[0] - q[0]) + 2,
      H = Math.abs(p[1] - q[1]) + 3,
      f = (a) => [((a[0] - X) / W) * 100, ((a[1] - Y) / H) * 100],
      [a, b] = [f(p), f(q)];
    const poly = o.route === "elbow" ? elbowRoute(a, b, p[2], q[2]) : [a, b];
    placeAt(s, { x: X, y: Y, w: W, h: H });
    if (s.parentElement !== root) root.append(s);
    s.querySelector(":scope > .block > svg")?.replaceWith(
      shape({ ...o, kind: "arrow", w: W, h: H, poly }, s.dataset.iid),
    );
  }
}
