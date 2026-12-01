// QR styling: ONE resolver (theme default < the deck key `qr:` < the item's own options, the most
// specific wins) and one SVG renderer, plus the `{qr}` item. Used by slides.js (fillQr), share.js
// (renderFor, urls, refreshQr), qrpanel.js (preview) and deckdoc.js/export.js. Colours are resolved
// by the browser and checked for contrast against the surface they sit on. Encoding is in qr.js. No
// S state.
import { qr, shapes, marks, eyePath } from "./qr.js";
import { parseAttrs, splitTopLevel } from "./deck.js";
import { host } from "./host.js";
const ATTRS = "style eye fg eye-color bg logo logo-size frame label margin".split(" ");
let gid = 0,
  lastSlot = null;
// --- colours (resolved by the browser, so var(--x), names and color-mix all work)
const LABEL_HEIGHT = 3.6; // module units reserved under the code for the caption
/** WCAG contrast ratio of two #rrggbb colours. */
const contrast = (a, b) =>
  host.ui.colour.ratio(host.ui.colour.parseHex(a), host.ui.colour.parseHex(b));
// the background colour actually behind `anchor`: the nearest non-transparent ancestor, else white
const surface = (anchor) => {
  for (let e = anchor; e; e = e.parentElement) {
    const c = getComputedStyle(e).backgroundColor;
    if (!/, 0\)$|transparent/.test(c)) return host.theme.resolve(c);
  }
  return "#ffffff";
};
/**
 * Layer 1: the theme's default, from its tokens: the accent when it passes contrast on the
 * slide, else --fg; rounded modules and eyes when the theme's radius tokens are rounded.
 */
function themeStyle(anchor) {
  const cs = getComputedStyle(
      anchor.closest("#stage, .pv-frame") || document.querySelector("#stage, .pv-frame") || anchor,
    ),
    v = (n) => cs.getPropertyValue(n).trim(),
    bg = surface(anchor),
    base = v("--fg") ? "var(--fg)" : "var(--text)";
  const rounded =
    Math.max(...["--exhibit-radius", "--radius"].map((n) => parseFloat(v(n)) || 0)) >= 8;
  return {
    style: rounded ? "rounded" : "square",
    eye: rounded ? "rounded" : "square",
    fg:
      v("--accent1") && contrast(host.theme.resolve("var(--accent1)", anchor), bg) >= 4
        ? "var(--accent1)"
        : base,
    bg: "transparent",
  };
}
/**
 * The three layers merged: theme default, deck attributes (the `qr:` key text), item options (an
 * object of the same keys).
 */
export function resolveStyle(anchor, deck, item) {
  const pick = (o) => Object.fromEntries(ATTRS.filter((k) => o?.[k]).map((k) => [k, o[k]]));
  return {
    margin: "4",
    "logo-size": "18",
    frame: "none",
    logo: "none",
    ...themeStyle(anchor),
    ...pick(parseAttrs(deck)),
    ...pick(item),
  };
}
// side (modules, always odd so it centres) of the square cleared for a logo covering `percent` % of
// the code's area, clamped to 10..18 %
const logoPad = (percent, size) =>
  Math.max(
    3,
    2 *
      Math.round(
        (Math.sqrt(Math.max(10, Math.min(18, parseFloat(percent) || 18)) / 100) * size - 1) / 2,
      ) +
      1,
  );
// the colours of a code: `eff` the surface it sits on, `fix(c)` swaps a colour below 4:1 contrast
// for black or white (whichever reads better), the gradient (`ang` angle match, `stops` [colour,
// offset%]) when `o.fg` is a linear-gradient, `solid` the module colour and `eye` the eye colour
function colourPlan(o, anchor, bgc) {
  const eff = bgc ? host.theme.resolve(bgc, anchor) : surface(anchor),
    darkOk = contrast("#000000", eff) >= contrast("#ffffff", eff);
  const fix = (c) =>
    contrast(host.theme.resolve(c, anchor), eff) >= 4 ? c : darkOk ? "#000" : "#fff";
  const grad = /^linear-gradient\((.*)\)$/.exec(o.fg || ""),
    args = grad ? splitTopLevel(grad[1]) : [],
    ang = /^(-?[\d.]+)deg$/.exec(args[0] || ""),
    stops = grad
      ? args.slice(ang ? 1 : 0).map((s) => {
          const p = /^(.*?)\s+(-?[\d.]+)%$/.exec(s);
          return [fix(p ? p[1] : s), p ? p[2] : null];
        })
      : [];
  const solid = fix(grad ? stops[0][0] : o.fg);
  return { eff, fix, grad, ang, stops, solid, eye: o["eye-color"] ? fix(o["eye-color"]) : solid };
}
// the <defs> holding gradient `id` across the code (`size` modules) at the CSS angle of `ang`
// (180deg when absent) through `stops`
function gradientDefs(id, ang, stops, size) {
  const a = ((ang ? +ang[1] : 180) * Math.PI) / 180,
    dx = Math.sin(a),
    dy = -Math.cos(a),
    c = size / 2,
    h = (Math.abs(dx) * size) / 2 + (Math.abs(dy) * size) / 2,
    g = host.ui.svgEl("linearGradient", {
      id,
      gradientUnits: "userSpaceOnUse",
      x1: c - dx * h,
      y1: c - dy * h,
      x2: c + dx * h,
      y2: c + dy * h,
    });
  stops.forEach(([col, off], i) =>
    g.append(
      host.ui.svgEl(
        "stop",
        { offset: off ? off + "%" : `${(i / Math.max(1, stops.length - 1)) * 100}%` },
        { stopColor: col },
      ),
    ),
  );
  const defs = host.ui.svgEl("defs");
  defs.append(g);
  return defs;
}
// the cleared square (side `pad` modules at p0) and the picture inside it
const logoOverlay = (logoUrl, p0, pad, eff) => [
  host.ui.svgEl("rect", { x: p0, y: p0, width: pad, height: pad, rx: 2, ry: 2 }, { fill: eff }),
  host.ui.svgEl("image", {
    href: logoUrl,
    x: p0 + 1.2,
    y: p0 + 1.2,
    width: pad - 2.4,
    height: pad - 2.4,
    preserveAspectRatio: "xMidYMid meet",
  }),
];
// the rounded box frame around a code of side `side` modules with margin m
const boxFrame = (m, side, eye) =>
  host.ui.svgEl(
    "rect",
    {
      x: -m + 0.3,
      y: -m + 0.3,
      width: side - 0.6,
      height: side - 0.6,
      rx: 2,
      ry: 2,
      fill: "none",
      "stroke-width": 0.5,
    },
    { stroke: eye },
  );
// the caption under a framed code
function captionText(o, role, size, m, eye) {
  const t = host.ui.svgEl(
    "text",
    {
      x: size / 2,
      y: size + m + 2.2,
      "text-anchor": "middle",
      "font-size": 2.4,
      "font-family": "system-ui, sans-serif",
      "font-weight": 600,
    },
    { fill: eye },
  );
  t.textContent = o.label || (role === "audience" ? "Scan to follow" : "Remote");
  return t;
}
/**
 * Draw `text` as an SVG: `o` is a resolved style, `anchor` the element it will live in (colours
 * and the contrast guard follow its surface), `role` picks the default label, `logoUrl` the
 * picture.
 */
export function render(text, o, anchor, role = "remote", logoUrl = null) {
  const logo = o.logo !== "none" && logoUrl,
    { size, rows } = qr(text, logo ? "H" : "M"),
    m = Math.max(2, parseFloat(o.margin) || 4),
    bgc = o.bg && o.bg !== "transparent" ? o.bg : null;
  const { eff, fix, grad, ang, stops, solid, eye } = colourPlan(o, anchor, bgc),
    id = `qg${++gid}`;
  const lab = o.frame === "label" ? LABEL_HEIGHT : 0,
    side = size + 2 * m,
    svg = host.ui.svgEl("svg", {
      viewBox: `${-m} ${-m} ${side} ${side + lab}`,
      role: "img",
      "aria-label": "QR code",
    });
  svg.dataset.qrStyle = `${o.style} ${o.eye}`;
  svg.dataset.guard = [o.fg, o["eye-color"]].some((c) => c && fix(c) !== c) ? "adjusted" : "";
  if (bgc)
    svg.append(
      host.ui.svgEl("rect", { x: -m, y: -m, width: side, height: side + lab }, { fill: bgc }),
    );
  if (grad) svg.append(gradientDefs(id, ang, stops, size));
  const // side of the cleared square in the middle, in modules
    pad = logo ? logoPad(o["logo-size"], size) : 0,
    p0 = (size - pad) / 2;
  const { eyes, mods } = shapes(
    rows,
    (x, y) => !!logo && x >= p0 && x < p0 + pad && y >= p0 && y < p0 + pad,
  );
  svg.append(
    host.ui.svgEl("path", { d: marks(mods, o.style) }, { fill: grad ? `url(#${id})` : solid }),
    host.ui.svgEl(
      "path",
      { d: eyes.map(([x, y]) => eyePath(o.eye, x, y)).join(""), "fill-rule": "evenodd" },
      { fill: eye },
    ),
  );
  if (logo) svg.append(...logoOverlay(logoUrl, p0, pad, eff));
  if (o.frame === "box") svg.append(boxFrame(m, side, eye));
  if (lab) svg.append(captionText(o, role, size, m, eye));
  return svg;
}
// --- the `{qr}` item: a placeholder in Edit mode, the live code while presenting when that sharing
// is on. share.js sets `urls` and calls refreshQr.
/**
 * The share links {remote, audience} (null when not sharing); set by share.js, read when drawing
 * live codes.
 */
export const urls = { remote: null, audience: null };
/**
 * Which share role an item is drawn as: the phone remote by default, the audience for `:for:
 * audience` and for a `:url:` item (a link people scan, so it gets the audience caption).
 */
export const qrRole = (opts) => (opts.for === "audience" || opts.url ? "audience" : "remote");
/**
 * The address an item encodes: its own `:url:`, else the share link of its role (null while that
 * sharing is off).
 */
export const qrAddress = (opts) => opts.url || urls[qrRole(opts)];
/** The note a {qr} slot shows while nothing is presented (it gives the slot its size). */
export const qrPlaceholder = () =>
  Object.assign(document.createElement("div"), {
    className: "qrph",
    textContent: "QR code appears here while presenting",
  });
/** The item's options plus the deck-layer text and picture (resolved by slides.js). */
export function fillQr(slot, it) {
  slot.dataset.qr = qrRole(it.opts);
  lastSlot = slot;
  slot.append(
    qrPlaceholder(),
    Object.assign(document.createElement("div"), { className: "qrlive" }),
  );
  refreshQr();
}
/**
 * Fallback style sources {deck, opts, logo} for windows without {qr} slots: the presenter window
 * (index.js fills it from the deck).
 */
export const ambient = {};
/**
 * The code for `url` in the resolved style of the last `{qr}` item (the cockpit shows the same
 * look); `anchor` is where it will be attached.
 */
export function renderFor(url, role, anchor, slot = lastSlot) {
  const c = slot ? { deck: slot.qrDeck, opts: slot.qrOpts, logo: slot.logoImage } : ambient;
  return render(url, resolveStyle(anchor, c.deck, c.opts), anchor, role, c.logo);
}
/**
 * Redraw the live code of every {qr} slot from `urls`, or show the placeholder when that sharing
 * is off.
 */
export function refreshQr() {
  // the slots carry `qrOpts`, `qrDeck` and `logoImage` (set by slides.js), unknown to the DOM types
  for (const s of /** @type {NodeListOf<any>} */ (document.querySelectorAll(".slot[data-qr]"))) {
    const u = qrAddress(s.qrOpts),
      live = s.querySelector(".qrlive");
    s.toggleAttribute("data-live", !!u);
    live?.replaceChildren();
    if (u && live) live.append(renderFor(u, s.dataset.qr, live, s));
  }
}
