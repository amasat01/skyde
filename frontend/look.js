// The colour roles of the two macro themes, as the custom properties chrome.css declares. Glass
// keeps its hand-made values in chrome.css and only takes an accent from here; Expressive is
// computed from a seed colour with Google's tonal-spot scheme (vendor/material-colors.js). Both
// give light-dark() pairs, so a mode change needs no recomputation. applyLook writes a look on
// <html>; the editor (appearance.js) and the phone pages (share.js) both use it.
import { MIN, isHex6, parseHex, ratio, toHex } from "./colour.js";
import {
  Hct,
  MaterialDynamicColors,
  SchemeTonalSpot,
  argbFromHex,
  hexFromArgb,
} from "./vendor/material-colors.js";

/** The seed of Expressive when neither the deck's template nor the user gives one. */
export const DEFAULT_SEED = "#058DC7";
// the chrome's dark text on Glass, and the opaque pane colours its accent text must stand out
// from; ACCENT_TEXT_MIN adds a margin over WCAG AA for the accent's glow under a translucent pane
const INK = "#1d1d1f";
const GLASS_PANE = { light: "#fafbfd", dark: "#23262d" };
const ACCENT_TEXT_MIN = 5.5;
const STEP = 0.06;

const channels = (hex) => parseHex(hex);
// `hex` moved `t` (0-1) of the way to `to`
const towards = (hex, to, t) => {
  const [a, b] = [channels(hex), channels(to)];
  return toHex(a.map((v, i) => v + (b[i] - v) * t));
};
const contrast = (a, b) => ratio(channels(a), channels(b));

/** `hex` moved towards black or white, as little as needed, until it reads on `ground` as text. */
function legible(hex, ground, min) {
  const target = contrast("#ffffff", ground) > contrast("#000000", ground) ? "#ffffff" : "#000000";
  for (let t = 0; t <= 1; t += STEP) {
    const c = towards(hex, target, t);
    if (contrast(c, ground) >= min) return c;
  }
  return target;
}

/**
 * Glass accent tokens for `hex` (any #rrggbb): the fill, the text colour on it (dark when the
 * fill is light enough for it, else white on a fill darkened until it reads), and the accent as
 * text on the pane fill in each mode. Every pair reaches WCAG AA.
 */
function glassTokens(hex) {
  if (!isHex6(hex)) return {};
  let fill = hex,
    on = "#ffffff";
  if (contrast(INK, hex) >= MIN) on = INK;
  else while (contrast("#ffffff", fill) < MIN) fill = towards(fill, "#000000", STEP);
  return {
    "--chrome-accent": fill,
    "--chrome-on-accent": on,
    "--chrome-accent-text":
      `light-dark(${legible(hex, GLASS_PANE.light, ACCENT_TEXT_MIN)}, ` +
      `${legible(hex, GLASS_PANE.dark, ACCENT_TEXT_MIN)})`,
  };
}

// the roles Expressive uses, by the custom property they set
const CHROME_ROLES = {
  "--chrome-canvas": "surfaceDim",
  "--chrome-bg": "surfaceContainer",
  "--chrome-surface": "surfaceContainerHigh",
  "--chrome-line": "outlineVariant",
  "--chrome-text": "onSurface",
  "--chrome-muted": "onSurfaceVariant",
  "--chrome-accent": "primary",
  "--chrome-on-accent": "onPrimary",
  "--chrome-accent-text": "primary",
  "--chrome-button": "secondaryContainer",
  "--chrome-button-text": "onSecondaryContainer",
  "--chrome-selected": "primaryContainer",
  "--chrome-on-selected": "onPrimaryContainer",
  "--chrome-track": "surfaceContainerHighest",
  "--chrome-tab-on": "primary",
  "--chrome-tab-on-text": "onPrimary",
  "--bg": "surfaceContainerLow",
  "--surface": "surfaceContainer",
  "--surface-2": "surfaceContainerHighest",
  "--border": "outlineVariant",
  "--text": "onSurface",
  "--text-2": "onSurface",
  "--muted": "onSurfaceVariant",
  "--accent": "primary",
  "--on-accent": "onPrimary",
  "--accent-2": "tertiary",
  "--title-color": "primary",
  "--hl-keyword": "primary",
  "--hl-string": "tertiary",
  "--hl-number": "secondary",
  "--hl-comment": "onSurfaceVariant",
  "--hl-func": "primary",
  "--hl-type": "tertiary",
};
// Expressive panes have no outline and no tinted edge: the colours alone separate them
const NO_EDGE = { "--chrome-edge": "transparent", "--chrome-button-line": "transparent" };

/**
 * The tonal-spot palette of `seed` (#rrggbb) as the custom properties of Expressive, each a
 * light-dark() pair.
 */
function expressiveTokens(seed) {
  const source = Hct.fromInt(argbFromHex(isHex6(seed) ? seed : DEFAULT_SEED));
  const scheme = [false, true].map((dark) => new SchemeTonalSpot(source, dark, 0));
  const role = (name, i) => hexFromArgb(MaterialDynamicColors[name].getArgb(scheme[i]));
  const tokens = { ...NO_EDGE };
  for (const [prop, name] of Object.entries(CHROME_ROLES))
    tokens[prop] = `light-dark(${role(name, 0)}, ${role(name, 1)})`;
  return tokens;
}

/** The theme of the device: Apple platforms get Glass, every other one Expressive. */
export const deviceTheme = () =>
  /Mac|iPhone|iPad|iPod/.test(navigator.platform) ? "glass" : "expressive";

let applied = []; // the custom properties the last applyLook set on <html>

/**
 * Write a look on `root` (<html>): data-theme, data-mode, data-material (Glass: tinted, clear or
 * opaque) and the accent tokens. `look` is {theme: "glass" | "expressive", mode: "system" |
 * "light" | "dark", material, accent (#rrggbb or null: Glass's own blue), seed (Expressive)}.
 */
export function applyLook(root, { theme, mode, material, accent, seed }) {
  root.dataset.theme = theme;
  root.dataset.mode = mode;
  if (theme === "glass") root.dataset.material = material;
  else delete root.dataset.material;
  const tokens = theme === "glass" ? glassTokens(accent) : expressiveTokens(seed);
  for (const name of applied) root.style.removeProperty(name);
  for (const [name, value] of Object.entries(tokens)) root.style.setProperty(name, value);
  applied = Object.keys(tokens);
}
