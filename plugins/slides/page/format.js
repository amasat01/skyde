// Format bar (#fmt), colour panel and the slide panel (thumbnails, sections). The bar follows the
// selection in Edit mode: whole-box attributes for a selected text box or shape, markup around the
// editor's selection while typing (edit.js wrapSelection). Imported by editor.js, arrange.js,
// menus.js, panes.js and qrpanel.js. Every change is one app.edit (one undo step). Module state:
// panel target/mode, the `gradientStops`, picker `hsv`.
import { drawOpacity, preview, shape } from "./slides.js";
import {
  GAUGES_OVERLAY,
  REGIONS,
  TEXT_PIECES,
  gaugesOf,
  layoutKey,
  opacityOf,
  sectionsOf,
  styleOf,
  templateOf,
} from "./deck.js";
import * as E from "./edit.js";
import { getTheme, stageHex } from "./theme.js";
import { host } from "./host.js";
import { CODE_SIZES, cellKeys } from "./arrange.js";
import {
  SHAPE,
  app,
  done,
  editing,
  folded,
  rectOf,
  sel,
  select,
  slotOf,
  stage,
  editArea,
  pieceOf,
  tplLayout,
} from "./editcore.js";
import { $, D, ptPerPct } from "./deckstate.js";
import { askText } from "./insert.js";

// --- the format bar (#fmt): whole-box attributes when a text box is selected (or the editor has no
// selection), markup around the editor's selection
const FAMILIES = [
  "Helvetica Neue",
  "Arial",
  "Georgia",
  "Times New Roman",
  "Courier New",
  "Menlo",
  "Verdana",
  "Trebuchet MS",
  "Gill Sans",
  "Avenir",
  "Palatino",
  "Futura",
  "Optima",
  "Baskerville",
];
// whether a font family is installed: text measured in it differs from each generic fallback (the
// classic canvas width probe; there is no font-list API)
const installed = (f) => {
  const c = document.createElement("canvas").getContext("2d"),
    w = (font) => ((c.font = font), c.measureText("mmmmwwlli").width);
  return ["monospace", "serif", "sans-serif"].some(
    (g) => w(`72px "${f}", ${g}`) !== w(`72px ${g}`),
  );
};
/**
 * The text boxes (shapes too) a text control applies to: the box being edited, else the selected
 * blocks.
 */
export const boxes = () =>
  // the text boxes (shapes too) a text control applies to
  editArea
    ? [editArea.box].filter(Boolean)
    : sel.map(slotOf).filter((s) => s.dataset.block !== undefined);
/** The selected boxes that are shapes. */
export const shapes = () => boxes().filter((s) => s.item.shape);

/**
 * Rebuild the font list and colour grid when the theme's fonts or colours changed (compared by a
 * signature, so this is cheap to call often).
 */
export function fmtBuild() {
  // font list and the colour grid follow the theme
  const t = getTheme()?.tokens || {},
    cs = getComputedStyle(stage),
    sig = JSON.stringify([t["--font-head"], t["--font-body"], ...TOKENS.map((n) => t[n])]);
  if ($("fmt").dataset.sig === sig) return;
  $("fmt").dataset.sig = sig;
  const opt = (label, v, face) =>
    Object.assign(new Option(label, v), { style: face ? `font-family: ${face}` : "" });
  $("fmt-font").replaceChildren(
    opt("Theme", ""),
    ...(cs.getPropertyValue("--font-head").trim()
      ? [opt(t["--font-head"] || "Theme heading", "var(--font-head)", "var(--font-head)")]
      : []),
    opt(t["--font-body"] || "Theme body", "var(--font)", "var(--font)"),
    ...["Inter", "Roboto Mono", "Mulish", "Nixie One"].map((f) => opt(f, f, `"${f}"`)),
    ...FAMILIES.filter(installed).map((f) => opt(f, f, `"${f}"`)),
  );
  colourGrid();
}
// The colour panel: theme grid (base, 3 tints, 2 shades per token), PowerPoint's standard row,
// Automatic, and a continuous picker.
const TOKENS = [
  "--bg",
  "--fg",
  "--accent1",
  "--accent2",
  "--accent3",
  "--accent4",
  "--accent5",
  "--accent6",
];
const ROWS = [
  ["", 100, ""],
  ["lighter 80 %", 20, "white"],
  ["lighter 60 %", 40, "white"],
  ["lighter 40 %", 60, "white"],
  ["darker 25 %", 75, "black"],
  ["darker 50 %", 50, "black"],
];
// the tint/shade rows for a theme colour: a very light colour only gets darker steps, a very dark
// one only lighter steps
const rowsFor = (v) => {
  // PowerPoint's rule: a very light base only gets darker steps, a very dark one only lighter steps
  const c = document.createElement("canvas").getContext("2d");
  c.fillStyle = v;
  const [r, g, b] = [1, 3, 5]
      .map((i) => parseInt(String(c.fillStyle).slice(i, i + 2), 16) / 255)
      .map((x) => (x <= 0.03928 ? x / 12.92 : ((x + 0.055) / 1.055) ** 2.4)),
    L = 0.2126 * r + 0.7152 * g + 0.0722 * b;
  if (L > 0.8)
    return [ROWS[0], ...[5, 15, 25, 35, 50].map((n) => [`darker ${n} %`, 100 - n, "black"])];
  if (L < 0.05)
    return [ROWS[0], ...[50, 35, 25, 15, 5].map((n) => [`lighter ${n} %`, 100 - n, "white"])];
  return ROWS;
};
const STD = [
  ["Dark red", "c00000"],
  ["Red", "ff0000"],
  ["Orange", "ffc000"],
  ["Yellow", "ffff00"],
  ["Light green", "92d050"],
  ["Green", "00b050"],
  ["Light blue", "00b0f0"],
  ["Blue", "0070c0"],
  ["Dark blue", "002060"],
  ["Purple", "7030a0"],
];
// add a colour swatch button: `c` is the value written (a var()/color-mix so it follows the theme),
// `shown` the resolved colour drawn
const swatch = (parent, c, title, shown) => {
  const b = Object.assign(document.createElement("button"), {
    type: "button",
    className: "sw",
    title,
  });
  b.dataset.s = shown || c;
  b.style.background = shown || c;
  b.dataset.c = c;
  parent.append(b);
};
// human name of a theme colour token for the swatch tooltips
function tokenLabel(token) {
  if (token === "--bg") return "Background";
  if (token === "--fg") return "Text";
  return `Accent ${token.slice(8)}`;
}
function colourGrid() {
  // swatches show resolved colours (the bar is outside #stage); they write values that follow the
  // theme
  const g = $("fmt-theme"),
    std = $("fmt-std");
  g.replaceChildren();
  std.replaceChildren();
  for (const n of TOKENS) {
    const v = stageHex(n),
      name = tokenLabel(n);
    if (!v) continue;
    for (const [label, p, o] of rowsFor(v))
      swatch(
        g,
        p === 100 ? `var(${n})` : `color-mix(in srgb, var(${n}) ${p}%, ${o})`,
        label ? `${name}, ${label}` : name,
        p === 100 ? v : `color-mix(in srgb, ${v} ${p}%, ${o})`,
      );
  }
  for (const [name, hex] of STD) swatch(std, "#" + hex, name);
}
/**
 * Panel state (live bindings): `target` the attribute the panel writes (color, fill, stroke, bg,
 * qr), `mode` the solid/grad/img tab, `gradientStops` the gradient stops [written value, shown
 * value] and angle.
 */
export let target = "color",
  mode = "solid",
  // the attribute the panel writes; solid or gradient tab; gradient stops [written, shown]
  gradientStops = { a: ["#ff0000", "#ff0000"], b: ["#0000ff", "#0000ff"], ang: "90", at: "a" };
/**
 * Open or close the colour panel, optionally switching its `target`; configures tabs and the
 * Automatic button for that target.
 */
export function colourPanel(on, t) {
  if (t) target = t;
  $("fmt-panel").hidden = !on;
  $("fmt-color").setAttribute("aria-expanded", String(on));
  if (on) {
    picker(false);
    $("fmt-tabs").hidden = !(/^(color|bg)$/.test(target) || custom?.gradient);
    /** @type {HTMLElement} */ ($("fmt-tabs").lastElementChild).hidden = $("fmt-bgx").hidden =
      target !== "bg";
    $("fmt-auto").textContent = {
      qr: custom?.auto,
      color: textPieces().length ? "Default" : "Automatic",
      fill: "No fill",
      stroke: "No outline",
      bg: "Reset to theme",
    }[target];
    tab("solid");
    if (target === "bg") bgSync();
    if (!custom) {
      anchor = $(ANCHORS[target]);
      placePanel();
    }
  }
}
// the pane button each target's panel opens from (a custom caller gives its own anchor)
const ANCHORS = { color: "fmt-color", fill: "fmt-fill", stroke: "fmt-line", bg: "fmt-bg" };
let anchor = null; // the element the open colour panel is placed against
/**
 * Put the colour panel on screen: beside the format pane, level with its anchor, or under a custom
 * caller's anchor. Called when the panel opens and when its content changes size.
 */
function placePanel() {
  const panel = $("fmt-panel"),
    a = anchor.getBoundingClientRect(),
    ribbon = $("top").getBoundingClientRect().bottom;
  if (custom) {
    Object.assign(panel.style, {
      left: Math.max(8, Math.min(a.left, innerWidth - panel.offsetWidth - 8)) + "px",
      right: "auto",
      top: a.bottom + 4 + "px",
    });
    return;
  }
  Object.assign(panel.style, {
    left: "",
    right: innerWidth - $("fmt").getBoundingClientRect().left + PANEL_GAP_PX + "px",
    top:
      Math.max(
        ribbon + PANEL_GAP_PX,
        Math.min(a.top, innerHeight - panel.offsetHeight - PANEL_GAP_PX),
      ) + "px",
  });
}
const PANEL_GAP_PX = 8; // between the colour panel and the pane, and to the window edge
/**
 * Set slide frontmatter keys (background, background-size, text) on the current slide: one undo
 * step each.
 */
// the slide's own background and text colour: one undo step each
export const bgKeys = (kv) => app.edit((t) => E.setSlideKeys(t, app.cur(), kv));
let custom = null; // another module's use of the panel: {onPick, gradient, auto}
const closeCustom = () => {
  custom = null;
  colourPanel(false);
};
/**
 * Open the colour panel (theme grid, standard colours, picker, and a Gradient tab when allowed)
 * below `anchor`; `onPick(value)` gets a colour, a linear-gradient, or "" for the automatic
 * choice (labelled `auto`).
 */
export function openColour(anchorEl, onPick, { gradient = false, auto = "Theme" } = {}) {
  custom = { onPick, gradient, auto };
  anchor = anchorEl;
  tab("solid");
  colourPanel(true, "qr");
  placePanel();
  document.addEventListener(
    "pointerdown",
    (e) => {
      if (!(/** @type {Element} */ (e.target).closest("#fmt-panel"))) closeCustom();
    },
    { capture: true, once: true },
  );
}
/**
 * Write the panel's colour `v` to its target (a custom caller's onPick, the slide background, or
 * the selection). The background panel stays open.
 */
export function apply(v) {
  // write the panel's colour to its target (the background panel stays open)
  if (custom) {
    const c = custom;
    closeCustom();
    return c.onPick(v === "none" ? "" : v);
  }
  if (target === "bg")
    return bgKeys(
      v ? { background: v } : { background: null, "background-size": null, text: null },
    );
  fmtApply(target, v);
  colourPanel(false);
}
/** Copy this slide's background, image size and text colour to every slide. */
export function bgAll() {
  // this slide's background, image size and text colour on every slide
  const m = app.deck().slides[app.cur()].meta,
    kv = {
      background: m.background ?? null,
      "background-size": m["background-size"] ?? null,
      text: m.text ?? null,
    };
  app.edit((t) =>
    Array.from({ length: app.count() }).reduce((t, _, i) => E.setSlideKeys(t, i, kv), t),
  );
}
// show the current slide's background settings in the background tab controls
function bgSync() {
  const m = app.deck().slides[app.cur()].meta,
    v = m.background || "";
  if (document.activeElement !== $("bg-path"))
    $("bg-path").value = v && !CSS.supports("background", v) ? v : "";
  $("bg-size").value = m["background-size"] || "cover";
  for (const b of $("fmt-bgx").querySelectorAll("[data-tx]"))
    b.setAttribute("aria-pressed", String(m.text === b.dataset.tx));
}
/** Toggle the colour panel for `t` (the panel closes when it is already open for that target). */
export const openPanel = (t) => {
  setFormatPane(true);
  colourPanel($("fmt-panel").hidden || target !== t, t);
};
/** Switch the panel tab (solid | grad | img) and redraw the gradient preview. */
export function tab(t) {
  mode = t;
  $("fmt-main").dataset.tab = t;
  $("fmt-img").hidden = t !== "img";
  $("fmt-grad").hidden = t !== "grad";
  for (const b of /** @type {HTMLCollectionOf<HTMLElement>} */ ($("fmt-tabs").children))
    b.setAttribute("aria-pressed", String(b.dataset.t === t));
  $("gr-prev").style.background =
    `linear-gradient(${gradientStops.ang}deg, ${gradientStops.a[1]}, ${gradientStops.b[1]})`;
  $("gr-ang").value = gradientStops.ang;
  for (const s of "ab") {
    $("gr-" + s).style.background = gradientStops[s][1];
    $("gr-" + s).setAttribute("aria-pressed", String(gradientStops.at === s));
  }
}
/** Set the active gradient stop to a colour, then move to the other stop. */
export const stop = (c, shown) => {
  gradientStops[gradientStops.at] = [c, shown];
  gradientStops.at = "b";
  tab("grad");
};
/** The picker's colour as [hue 0-360, saturation 0-1, value 0-1]; hsvToHex()/hexToHsv() convert. */
export let hsv = [0, 1, 1];
/** [h, s, v] -> "#rrggbb". */
export const hsvToHex = ([h, s, v]) =>
  host.ui.colour.toHex(
    [5, 3, 1].map((n) => {
      const k = (n + h / 60) % 6;
      return 255 * (v - v * s * Math.max(0, Math.min(k, 4 - k, 1)));
    }),
  );
/** "#rrggbb" -> [h, s, v]. */
export const hexToHsv = (x) => {
  const [r, g, b] = [1, 3, 5].map((i) => parseInt(x.slice(i, i + 2), 16) / 255),
    M = Math.max(r, g, b),
    d = M - Math.min(r, g, b);
  let hue = 0; // degrees; 0 for greys
  if (d) {
    if (M === r) hue = ((g - b) / d + 6) % 6;
    else if (M === g) hue = (b - r) / d + 2;
    else hue = (r - g) / d + 4;
    hue *= 60;
  }
  return [hue, M ? d / M : 0, M];
};
/**
 * Show colour `c` (hsv) in the picker; `fromHex` leaves the hex field alone while the user types
 * in it.
 */
export function paint(c, fromHex) {
  // c = [h, s, v]
  hsv = c;
  const x = hsvToHex(c);
  $("pk-sv").style.background =
    `linear-gradient(to top, #000, transparent), ` +
    `linear-gradient(to right, #fff, hsl(${c[0]} 100% 50%))`;
  Object.assign(/** @type {HTMLElement} */ ($("pk-sv").firstElementChild).style, {
    left: c[1] * 100 + "%",
    top: (1 - c[2]) * 100 + "%",
  });
  /** @type {HTMLElement} */ ($("pk-hue").firstElementChild).style.left = c[0] / 3.6 + "%";
  $("pk-prev").style.background = x;
  if (!fromHex) $("pk-hex").value = x;
}
/** Show or hide the colour picker view, starting from the selection's current colour. */
export function picker(on) {
  $("fmt-pick").hidden = !on;
  $("fmt-main").hidden = on;
  if (!on) return;
  const n = boxes()[0]?.querySelector(".block") || editArea,
    m = n && getComputedStyle(n).color.match(/\d+/g);
  paint(m ? hexToHsv(host.ui.colour.toHex(m.slice(0, 3).map(Number))) : [0, 1, 1]);
  $("pk-sv").focus();
  placePanel();
}
/**
 * Make `el` a drag surface: fn(x, y) gets the pointer position as 0..1 fractions of its box,
 * while dragging.
 */
export const dragIn = (el, fn) => {
  el.onpointerdown = (e) => {
    el.setPointerCapture(e.pointerId);
    const at = (ev) => {
      const r = el.getBoundingClientRect(),
        k = (v) => Math.max(0, Math.min(1, v));
      fn(k((ev.clientX - r.left) / r.width), k((ev.clientY - r.top) / r.height));
    };
    at(e);
    el.onpointermove = at;
    el.onpointerup = () => {
      el.onpointermove = el.onpointerup = null;
    };
  };
};
/**
 * Keys while the panel is open: Esc closes it, arrows move in the grid and in the picker, Enter
 * in the hex field applies.
 */
export function colourKey(e) {
  if (e.key === "Escape") {
    colourPanel(false);
    e.preventDefault();
    return true;
  }
  const t = e.target,
    k = { ArrowLeft: -1, ArrowRight: 1, ArrowUp: -1, ArrowDown: 1 }[e.key],
    big = e.shiftKey ? 5 : 1;
  if (t.id === "pk-hex" && e.key === "Enter") {
    $("pk-ok").click();
    e.preventDefault();
    return true;
  }
  if (!k || !t.closest?.("#fmt-panel")) return false;
  if (t.id === "pk-sv")
    paint([
      hsv[0],
      Math.max(
        0,
        Math.min(
          1,
          hsv[1] + (e.key.includes("Left") || e.key.includes("Right") ? k * 0.02 * big : 0),
        ),
      ),
      Math.max(
        0,
        Math.min(1, hsv[2] - (e.key.includes("Up") || e.key.includes("Down") ? k * 0.02 * big : 0)),
      ),
    ]);
  else if (t.id === "pk-hue") paint([(hsv[0] + k * 2 * big + 360) % 360, hsv[1], hsv[2]]);
  else if (t.classList.contains("sw")) {
    const all = [...t.parentNode.children],
      horiz = e.key.includes("Left") || e.key.includes("Right");
    all[all.indexOf(t) + k * (horiz && t.parentNode.id === "fmt-theme" ? ROWS.length : 1)]?.focus();
  } else return false;
  e.preventDefault();
  return true;
}
const PANE_CLOSED_KEY = "format-pane-closed";
let paneOpen = true; // the user's choice, kept per device (initPaneGrip reads it)
/** True while the format pane is open: the user's choice, never the selection's. */
export const formatPaneOpen = () => paneOpen;
// The pane's width: the grip it shares with the slide panel (grip.js), kept per browser; `--pane-w`
// is the default.
const PANE_WIDTH_KEY = "format-pane-width",
  PANE_MIN = 200,
  PANE_MAX = 520;
// show width `w` on the pane and the grip, clamped to its limits; `keep` remembers it, and null
// goes back to the default
function setPaneWidth(w, keep = true) {
  if (w == null) $("fmt").style.removeProperty("--pane-w");
  else
    $("fmt").style.setProperty(
      "--pane-w",
      Math.max(PANE_MIN, Math.min(PANE_MAX, Math.round(w))) + "px",
    );
  $("fmt-grip").setAttribute(
    "aria-valuenow",
    String(Math.round($("fmt").getBoundingClientRect().width)),
  );
  if (keep)
    host.store.set(
      PANE_WIDTH_KEY,
      w == null ? "" : String(parseInt($("fmt").style.getPropertyValue("--pane-w"))),
    );
}
// what the shared grip needs to know about this pane
const paneGrip = {
  side: -1, // the grip is on the pane's left edge
  width: () => $("fmt").getBoundingClientRect().width,
  set: setPaneWidth,
  limits: () => ({ min: PANE_MIN, max: PANE_MAX }),
  reset: () => setPaneWidth(null),
};
/** The keys of the pane's grip (see grip.js) for the key router. True when the key was used. */
export function paneKey(e) {
  if (e.target.id !== "fmt-grip" || !host.ui.gripKey(e, paneGrip)) return false;
  e.preventDefault();
  return true;
}
/** Apply what this browser keeps for the pane (open or closed, its width); wire its grip. */
export function initPaneGrip() {
  paneOpen = host.store.get(PANE_CLOSED_KEY) !== "1";
  const grip = $("fmt-grip"),
    kept = parseInt(host.store.get(PANE_WIDTH_KEY));
  grip.setAttribute("aria-valuemin", String(PANE_MIN));
  grip.setAttribute("aria-valuemax", String(PANE_MAX));
  if (kept) setPaneWidth(kept, false);
  host.ui.wireGrip(grip, paneGrip);
}

/** Open or close the format pane, remember the choice and tell the ribbon (`skyde-format-pane`). */
export function setFormatPane(open) {
  paneOpen = open;
  host.store.set(PANE_CLOSED_KEY, open ? "" : "1");
  fmtSync();
  document.dispatchEvent(new Event("skyde-format-pane"));
}
/**
 * Show or hide the format pane for the current selection, and reflect its attributes in the
 * controls. Called after every selection or edit change.
 */
export function fmtSync() {
  const bar = $("fmt"),
    bs = boxes(),
    sh = shapes(),
    node = bs[0]?.querySelector(".block"),
    tpl = !!tplLayout(),
    tp = textPieces(),
    bg = !sel.length && !editArea && !tpl,
    on = editing() && paneOpen;
  bar.hidden = !on;
  // Edit template: the Theme settings with nothing selected, the text style of a selected piece
  $("fmt-custom").hidden = !(tpl && !sel.length);
  $("fmt-text").classList.toggle("tpl-piece", !!tp.length);
  $("fmt-grip").hidden = !on;
  if (!on) return colourPanel(false);
  $("fmt-text").hidden = !(editArea || bs.length || tp.length);
  $("fmt-shape").hidden = !sh.length;
  // the gauges overlay is a deck key: it has a rectangle and a look, no opacity, order or turn
  const overlay = sel.includes(GAUGES_OVERLAY);
  $("fmt-gauges").hidden = !(overlay && sel.length === 1);
  if (!$("fmt-gauges").hidden) gaugesSync();
  $("fmt-opacity").hidden = !sel.length || tpl || overlay;
  $("fmt-pos").hidden = !sel.length;
  $("fmt-pos-r").parentElement.hidden = overlay;
  $("fmt-arr").hidden = !sel.length || tpl || overlay;
  $("fmt-cellb").hidden = !cellKeys().length;
  $("fmt-codesize").hidden = !cellKeys().length;
  if (cellKeys().length) codeSizeSync(slotOf(cellKeys()[0]));
  $("fmt-bgb").hidden = !bg;
  if (!$("fmt-panel").hidden && target === "bg") bgSync();
  const at =
      editArea ||
      node ||
      (tp.length && stage.querySelector(`.slide [data-box="${tp[0]}"]`)) ||
      stage.querySelector(".multi") ||
      slotOf(sel[0]) ||
      stage,
    o = tp.length
      ? {
          ...pieceLook(tp[0]),
          bold: String(parseInt(getComputedStyle(at).fontWeight) >= 600),
        }
      : bs[0]?.item.opts || {};
  if (!$("fmt-text").hidden) {
    for (const b of /** @type {NodeListOf<HTMLButtonElement>} */ (
      bar.querySelectorAll("[data-f]")
    )) {
      const f = b.dataset.f;
      b.setAttribute("aria-pressed", String(!editArea && o[f] === "true"));
      b.disabled = !editArea && (f === "sub" || f === "sup");
    }
    for (const b of bar.querySelectorAll("[data-a]"))
      b.setAttribute("aria-pressed", String(o[b.dataset.a] === b.dataset.v));
    $("fmt-size").value = String(Math.round(parseFloat(getComputedStyle(at).fontSize) * 5) / 10);
    // a piece's own size can be taken back; unset, the button names the size it is drawn at
    const set = tp.length && styleLayer()[`${tp[0]}_size`] !== undefined;
    $("fmt-size-default").textContent = set ? "Default" : `Default (${$("fmt-size").value})`;
    /** @type {HTMLButtonElement} */ ($("fmt-size-default")).disabled = !set;
    $("fmt-font").value = [...$("fmt-font").options].some((x) => x.value === o.font) ? o.font : "";
    $("fmt-color").style.setProperty("--c", getComputedStyle(at).color);
  }
  if (sel.length) {
    if (!previewing) showOpacity(opacityOf(slotOf(sel[0]).item.opts.opacity) ?? 100);
    showPos();
  }
  if (sh.length) {
    $("fmt-w").value = o.width || "3";
    $("fmt-fill").hidden = /^(line|arrow|connector)$/.test(o.kind);
  }
}
// Show the style and dial size the deck's `gauges` key holds, leaving a field being typed in alone
function gaugesSync() {
  const { style, size } = gaugesOf(app.deck().meta.gauges);
  $("fmt-gauges-style").value = style;
  if ($("fmt-gauges-size") !== document.activeElement)
    $("fmt-gauges-size").value = String(size ?? "");
}
/** Set the gauges overlay's `style` or `size` (null: the style's own) in the deck's key. */
export const setGaugesLook = (change) => app.edit((t) => E.setGauges(t, change));
// Show the code size of cell slot `slot`: its own `code-size` when it has one, else "Default" with
// the size the code is drawn at
function codeSizeSync(slot) {
  const own = slot.item.opts["code-size"],
    code = slot.querySelector(".cm-editor, pre.static"),
    drawn = code ? Math.round(parseFloat(getComputedStyle(code).fontSize)) : 0,
    sizes = own && !CODE_SIZES.includes(own) ? [...CODE_SIZES, own] : CODE_SIZES;
  $("fmt-code-size").replaceChildren(
    new Option(!own && drawn ? `Default (${drawn} px)` : "Default", ""),
    ...sizes.map((v) => new Option(`${v} px`, v)),
  );
  $("fmt-code-size").value = own || "";
}
// The selected text pieces whose style the pane sets: the layout's text pieces while Edit template
// is on, else the slide's text regions (not while their text is edited inline: that styles the
// selected text).
const textPieces = () =>
  sel
    .map(pieceOf)
    .filter((p) => p && (tplLayout() ? TEXT_PIECES : editArea ? [] : REGIONS).includes(p));
// the members the deck gives text pieces now: the layout's template key in Edit template, else the
// current slide's `style:` key
const styleLayer = () =>
  tplLayout()
    ? templateOf(app.deck().meta)[layoutKey(tplLayout())] || {}
    : styleOf(app.deck().slides[app.cur()].meta.style);
/**
 * Set the text style `f` (size, color, font; bold flips) of the selected pieces `pieces` in the
 * layout's template key, one undo step.
 */
function pieceStyle(pieces, f, v) {
  const layout = tplLayout(),
    cur = app.cur();
  if (!["size", "color", "font", "bold", "align", "valign"].includes(f)) return;
  const own = styleLayer(),
    value = {
      size: +v > 0 ? +v : null,
      // the colour panel gives #rrggbb, or a theme colour as var(); none is Default
      color: !v ? null : host.ui.colour.isHex6(v) ? v : host.theme.resolve(v, $("stage")),
      font: themeFontName(v) || null,
    }[f];
  app.edit((t) =>
    pieces.reduce((t, piece) => {
      const bold = getComputedStyle(stage.querySelector(`.slide [data-box="${piece}"]`)).fontWeight,
        member = `${piece}_${f}`;
      // One rule for every member: a value that is null is removed (the layer below shows
      // again). A toggle pressed while its member is set removes it (an alignment only when it
      // is the one pressed); pressed while unset, it writes what changes the drawing.
      const pressed = f === "bold" ? !(parseInt(bold) >= 600) : v,
        to = ["bold", "align", "valign"].includes(f)
          ? own[member] !== undefined && (f === "bold" || own[member] === v)
            ? null
            : pressed
          : value;
      return layout ? E.setTemplate(t, layout, member, to) : E.setStyle(t, cur, member, to);
    }, t),
  );
}
// the font and the alignments the deck gives text piece `piece` (as the pane's controls hold them)
const pieceLook = (piece) => {
  const own = styleLayer();
  return {
    font: fontOption(own[`${piece}_font`]),
    align: own[`${piece}_align`],
    valign: own[`${piece}_valign`],
  };
};
// A font option of the pane as the name a `<piece>_font` member holds: the theme's own fonts are
// listed as CSS variables, which a deck key cannot carry, so they become the font's name.
const themeFontName = (v) => {
  const tokens = getTheme()?.tokens || {};
  return v === "var(--font-head)"
    ? tokens["--font-head"]
    : v === "var(--font)"
      ? tokens["--font-body"]
      : v;
};
// The option of the pane's font list that a piece's font name is (the inverse of themeFontName).
const fontOption = (name) => {
  const tokens = getTheme()?.tokens || {};
  return name && name === tokens["--font-head"]
    ? "var(--font-head)"
    : name && name === tokens["--font-body"]
      ? "var(--font)"
      : name;
};
// attributes that carry a value; the others (bold, italic, ...) are on/off toggles
const VALUE_KEYS = new Set(["size", "color", "font", "fill", "stroke", "width"]);
/**
 * Apply format control `f` with value `v`: markup around a non-empty editor selection, else the
 * attribute on every selected box/shape (toggles flip), one undo step.
 */
export function fmtApply(f, v) {
  const tp = textPieces();
  if (tp.length) return pieceStyle(tp, f, v);
  // text controls act on every text box of the selection, shape controls on its shapes, all as one
  // undo step
  if (editArea && editArea.selectionStart !== editArea.selectionEnd && !SHAPE[f]) {
    const r = E.wrapSelection(editArea.value, editArea.selectionStart, editArea.selectionEnd, f, v);
    editArea.value = r.md;
    editArea.fit();
    editArea.focus();
    editArea.setSelectionRange(r.s, r.e);
    return;
  }
  const bs = SHAPE[f] ? shapes() : boxes();
  if (!bs.length || f === "sub" || f === "sup") return;
  const ids = bs.map((s) => s.item.id),
    on = bs[0].item.opts[f];
  if (editArea) done(); // an empty selection formats the whole box: commit the text first
  app.edit((t) =>
    ids.reduce(
      (t, id) =>
        E.setAttrs(t, app.cur(), id, { [f]: VALUE_KEYS.has(f) ? v || null : on ? null : true }),
      t,
    ),
  );
  select(ids);
}

// a slider drag shows its value before the deck has it: a re-sync meanwhile (a picture that
// finishes loading re-selects) must not put the deck's value back under the pointer
let previewing = false;
// show an opacity in the pane's two controls
const showOpacity = (v) => {
  $("fmt-op").value = v;
  $("fmt-op-range").value = v;
};
/**
 * Write opacity `v` (0..100; 100 is the default and removes the attribute) on every selected item,
 * one undo step.
 */
export function fmtOpacity(v) {
  previewing = false;
  const keys = [...sel];
  app.edit((t) =>
    keys.reduce((t, k) => E.setAttrs(t, app.cur(), k, { opacity: v >= 100 ? null : String(v) }), t),
  );
  select(keys);
}
/** While the slider drags: draw opacity `v` on the selected items without touching the deck. */
export function previewOpacity(v) {
  previewing = true;
  showOpacity(v);
  for (const k of sel) {
    const s = slotOf(k);
    drawOpacity(s, v >= 100 ? null : v);
    // a shape fades its fill, which its own SVG carries
    for (const e of s.querySelectorAll("svg > *")) e.style.fillOpacity = v / 100;
  }
}

// Position and size in points, on the same centred axes as the rulers: the pane's fields show the
// first selected item (the live box while it is dragged); a field the user is typing in is left
/** Refresh the Position and size fields from the first selected item. */
export function showPos() {
  if (!sel.length) return;
  const r = rectOf(sel[0]),
    pt = ptPerPct(),
    v = {
      x: (r.x - 50) * pt.x,
      y: (r.y - 50) * pt.y,
      w: r.w * pt.x,
      h: r.h * pt.y,
      r: parseFloat(slotOf(sel[0]).item.opts.rotate) || 0,
    };
  for (const [k, n] of Object.entries(v)) {
    const input = $(`fmt-pos-${k}`);
    if (input !== document.activeElement) input.value = n.toFixed(1);
  }
}
/**
 * Set field `k` (x y w h in points on the rulers' axes, or r: rotation in degrees) to `value` on
 * every selected item, one undo step.
 */
export function fmtPos(k, value) {
  const keys = [...sel],
    pt = ptPerPct();
  if (Number.isNaN(value)) return showPos();
  app.edit((t) =>
    keys.reduce((t, key) => {
      if (k === "r") return E.setAttrs(t, app.cur(), key, { rotate: value ? String(value) : null });
      const r = { ...rectOf(key) };
      if (k === "x" || k === "y") r[k] = 50 + value / pt[k];
      else r[k] = Math.max(0, value / pt[k === "w" ? "x" : "y"]);
      return E.setRect(t, app.cur(), key, r);
    }, t),
  );
  select(keys);
}

/**
 * Alignment is a whole-box property (also while editing); clicking the pressed value goes back
 * to the theme's.
 */
export function fmtAlign(k, v) {
  const tp = textPieces();
  if (tp.length) return pieceStyle(tp, k, v);
  const bs = boxes();
  if (!bs.length) return;
  const ids = bs.map((s) => s.item.id),
    on = bs[0].item.opts[k] === v;
  if (editArea) done();
  app.edit((t) => ids.reduce((t, id) => E.setAttrs(t, app.cur(), id, { [k]: on ? null : v }), t));
  select(ids);
}

// --- the slide panel: thumbnails (the presenter's static preview), click to go, drag to reorder,
// layout picker Thumbnails live in closed shadow roots: the same CSS applies, but document queries
// (`.slide`, `.cell`) only ever see the stage.
// The page's stylesheets as copied into the thumbnails, and the theme generation they were copied
// at: a theme reload rewrites the theme's <style> elements, so the copy is made again.
let sheets,
  sheetsGen = -1;
const css = () => {
  const n = document.getElementById("native-css");
  if (n && !n.dataset.ready) {
    n.addEventListener("ready", panel, { once: true });
    return [];
  } // the docs CSS is still loading
  if (sheetsGen !== D.themeGen) [sheets, sheetsGen] = [null, D.themeGen];
  return (sheets ||= [...document.styleSheets].map((s) => {
    const c = new CSSStyleSheet();
    c.replaceSync(
      [...s.cssRules]
        .filter((r) => r.type !== CSSRule.FONT_FACE_RULE)
        .map((r) => r.cssText)
        .join("\n"),
    );
    return c;
  }));
};
/** Scale each thumbnail's slide to its frame's width now (nothing while the panel is hidden). */
function fitThumbs(box) {
  for (const th of box.querySelectorAll(".th")) {
    const frame = /** @type {HTMLElement} */ (th.firstChild),
      pv = /** @type {HTMLElement | null} */ (frame.root?.firstChild?.firstChild);
    if (pv?.offsetWidth && frame.clientWidth)
      pv.style.transform = `scale(${frame.clientWidth / pv.offsetWidth})`;
  }
}
const watched = new WeakSet();
/** Rescale the thumbnails whenever the panel changes width or is shown after being hidden. */
function watchThumbs(box) {
  if (watched.has(box)) return;
  watched.add(box);
  new ResizeObserver(() => fitThumbs(box)).observe(box);
}
/**
 * Redraw the slide panel: one thumbnail per slide (a static preview in a shadow root, rebuilt
 * only when its source changes), section headers, folded sections hidden.
 */
export function panel() {
  const d = app.deck(),
    box = $("thumbs"),
    n = d.slides.length,
    cur = app.cur(),
    codes = app.codes(),
    secs = sectionsOf(d.slides);
  box.querySelectorAll(".sec").forEach((e) => e.remove());
  while (box.children.length > n) box.lastChild.remove();
  d.slides.forEach((s, i) => {
    /** @type {HTMLElement} */
    let th = /** @type {HTMLElement} */ (box.children[i]);
    if (!th) {
      th = box.appendChild(Object.assign(document.createElement("div"), { draggable: true }));
      const tb = Object.assign(document.createElement("div"), { className: "tb" });
      tb.root = tb.attachShadow({ mode: "closed" });
      th.append(tb, Object.assign(document.createElement("span"), { className: "n" }));
    }
    const root = /** @type {HTMLElement} */ (th.firstChild).root,
      sh = css(),
      src =
        d.text.slice(s.span.h, s.span.e) +
        "\0" +
        i +
        "\0" +
        n +
        "\0" +
        JSON.stringify(app.titles().sections) +
        "\0" +
        D.themeGen;
    // a new copy after a theme reload replaces the old one (the first sheet tells them apart)
    const adopted = root.adoptedStyleSheets;
    if (adopted.length !== sh.length || adopted[0] !== sh[0]) root.adoptedStyleSheets = sh;
    if (th.dataset.src !== src || i === cur) {
      th.dataset.src = src;
      const t = Object.assign(document.createElement("div"), { className: "pv-frame thumb" });
      t.append(preview(s, codes, i, n, app.titles()));
      root.replaceChildren(t);
    }
    th.className = "th" + (i === cur ? " cur" : "") + (s.meta.hide === "true" ? " dim" : "");
    th.dataset.i = i;
    th.lastChild.textContent = i + 1;
    th.hidden = folded.has(secAt(i)?.name);
  });
  fitThumbs(box);
  watchThumbs(box);
  const ths = [...box.children];
  for (const s of secs) {
    const h = Object.assign(document.createElement("div"), {
      className: "sec",
      textContent: (folded.has(s.name) ? "\u25b8 " : "\u25be ") + s.name,
    });
    h.dataset.i = s.i;
    h.dataset.n = s.name;
    box.insertBefore(h, ths[s.i]);
  }
  box.querySelectorAll(".th")[cur]?.scrollIntoView?.({ block: "nearest" });
}
// the section slide i belongs to (the last section starting at or before it)
const secAt = (i) =>
  sectionsOf(app.deck().slides)
    .filter((s) => s.i <= i)
    .pop(); // the section slide i belongs to
/** Menu items to add, rename or remove the section at slide i. */
export const secItems = (i) => {
  const s = secAt(i),
    set = (at, v) => app.edit((t) => E.setSlideKeys(t, at, { section: v }));
  return [
    {
      label: "Add section here\u2026",
      run: () => askText("Section name").then((v) => v && set(i, v)),
    },
    {
      label: "Rename section",
      off: !s,
      run: () => askText("Section name", s.name).then((v) => v && set(s.i, v)),
    },
    { label: "Remove section", off: !s, run: () => set(s.i, null) },
  ];
};
