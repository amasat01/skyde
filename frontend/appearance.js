// Appearance: which macro theme (Glass or Expressive), which mode (System, Light, Dark), which code
// font and which accent the chrome and the default slide look wear, and the Settings page that sets
// them. Choices are per device (localStorage, `skyde.` keys). The result is written on <html>:
// data-theme (the theme in force), data-mode (the mode choice), data-material (Glass: tinted, clear
// or opaque) and custom properties for the accent; chrome.css does the rest. Inputs besides the
// choices: the open document's template accent (setDocumentAccent), and the Mac's glass setting,
// transparency setting and accent from the host's `appearance` event.
import { openBackstage } from "./backstage.js";
import { applyLook, deviceTheme, DEFAULT_SEED } from "./look.js";
import { api } from "./net.js";
import { $, store } from "./state.js";

const THEMES = ["device", "glass", "expressive"];
const MODES = ["system", "light", "dark"];
// The code font: a family name, set on <html> as `--font-code-user` (the deck's code reads it
// before the theme's `--font-code`), or THEME_FONT, which leaves the theme's own code font in
// force. The families offered are the app's list (`/api/app/fonts`, native/crates/app/src/
// fonts.rs); a browser tab cannot list fonts and offers the default and the current choice.
const THEME_FONT = "theme";
const DEFAULT_CODE_FONT = "Menlo";
const pick = (v, allowed, fallback) => (allowed.includes(v) ? v : fallback);
const prefs = {
  theme: pick(store.get("theme"), THEMES, "device"),
  mode: pick(store.get("mode"), MODES, "system"),
  codeFont: store.get("code-font") || DEFAULT_CODE_FONT,
  glassAccent: store.get("glass-accent") || "mac", // "mac" or a #rrggbb
  seed: store.get("seed") || DEFAULT_SEED,
};
const mac = { glass: null, reduce_transparency: null, accent: null }; // the `appearance` event
let documentAccent = null; // the open document's template accent, else null
const root = document.documentElement;
const reduced = matchMedia("(prefers-reduced-transparency: reduce)");
const dark = matchMedia("(prefers-color-scheme: dark)");

/** The look the choices and inputs add up to, as applyLook takes it. */
function resolveLook() {
  const theme = prefs.theme === "device" ? deviceTheme() : prefs.theme;
  const material =
    (mac.reduce_transparency ?? reduced.matches) ? "opaque" : (mac.glass ?? "tinted");
  const glassAccent = prefs.glassAccent === "mac" ? mac.accent : prefs.glassAccent;
  return {
    theme,
    mode: prefs.mode,
    material,
    accent: documentAccent ?? glassAccent,
    seed: documentAccent ?? prefs.seed,
  };
}

/**
 * The look in force: {theme, mode, material, accent, seed} as applyLook takes it, plus `dark`,
 * whether the mode resolves to dark on this device.
 */
export function look() {
  const resolved = resolveLook();
  return {
    ...resolved,
    dark: resolved.mode === "dark" || (resolved.mode === "system" && dark.matches),
  };
}

/** Apply the look, then tell the modules that depend on it (plot colours, the shared slide). */
function apply() {
  applyLook(root, resolveLook());
  if (prefs.codeFont === THEME_FONT) root.style.removeProperty("--font-code-user");
  else root.style.setProperty("--font-code-user", `"${prefs.codeFont}", monospace`);
  document.dispatchEvent(new Event("skyde-appearance"));
}

/**
 * The open document's template accent (a #rrggbb) or null: it becomes the chrome's accent on Glass
 * and the seed on Expressive, over the user's defaults.
 */
export function setDocumentAccent(hex) {
  documentAccent = hex;
  apply();
  syncPanel();
}

/** The host's `appearance` event: {glass, reduce_transparency, accent}, each null if unknown. */
export function setMacAppearance(ev) {
  Object.assign(mac, {
    glass: ev.glass,
    reduce_transparency: ev.reduce_transparency,
    accent: ev.accent,
  });
  apply();
}

// Lensing: an SVG filter that bends the backdrop at the pane's edges, used only where the browser
// accepts an SVG filter in backdrop-filter. Two displacement maps (x in red, y in green; 128 =
// no shift) are gradients that leave the middle of a pane flat.
function addLens() {
  if (!CSS.supports("backdrop-filter", "url(#skyde-lens)")) return;
  const map = (channel, from, to) => {
    const edge = (v) => (channel === "r" ? `rgb(${v},128,128)` : `rgb(128,${v},128)`);
    const svg =
      `<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100"><linearGradient id="g" ` +
      (channel === "r" ? 'x2="1" y2="0"' : 'x2="0" y2="1"') +
      `><stop offset="0" stop-color="${edge(from)}"/>` +
      `<stop offset=".12" stop-color="${edge(128)}"/>` +
      `<stop offset=".88" stop-color="${edge(128)}"/><stop offset="1" stop-color="${edge(to)}"/>` +
      `</linearGradient><rect width="100" height="100" fill="url(#g)"/></svg>`;
    return `data:image/svg+xml,${encodeURIComponent(svg)}`;
  };
  const holder = document.createElement("div");
  holder.innerHTML =
    `<svg width="0" height="0" style="position:absolute" aria-hidden="true">` +
    `<filter id="skyde-lens" primitiveUnits="objectBoundingBox" x="0" y="0" width="1" height="1" ` +
    `color-interpolation-filters="sRGB">` +
    `<feImage href="${map("r", 176, 80)}" x="0" y="0" width="1" height="1" ` +
    `preserveAspectRatio="none" result="mx"/>` +
    `<feImage href="${map("g", 176, 80)}" x="0" y="0" width="1" height="1" ` +
    `preserveAspectRatio="none" result="my"/>` +
    `<feDisplacementMap in="SourceGraphic" in2="mx" scale="0.06" xChannelSelector="R" ` +
    `yChannelSelector="B" result="sx"/>` +
    `<feDisplacementMap in="sx" in2="my" scale="0.06" xChannelSelector="B" ` +
    `yChannelSelector="G"/></filter></svg>`;
  document.body.append(holder.firstElementChild);
  root.dataset.lens = "";
}

// --- the Settings page (the form lives in the backstage)

/**
 * Fill the Code font list: the theme's, then `mac` (the families on this Mac) and `powerpoint`
 * (PowerPoint's own, which only Office sees: the page shows a fallback, a .pptx names them). The
 * current choice is always offered, so a font that is gone stays visible as chosen.
 */
function fillCodeFonts({ mac, powerpoint }) {
  const option = (value, text = value) => Object.assign(new Option(text, value));
  const group = (label, families) => {
    const g = document.createElement("optgroup");
    g.label = label;
    g.append(...families.map((family) => option(family)));
    return g;
  };
  const known = new Set([THEME_FONT, ...mac, ...powerpoint]),
    current = known.has(prefs.codeFont) ? [] : [prefs.codeFont];
  $("ap-code-font").replaceChildren(
    option(THEME_FONT, "The theme's"),
    group("On this Mac", [...current, ...mac]),
    ...(powerpoint.length
      ? [group("PowerPoint's own (shown here in a fallback)", powerpoint)]
      : []),
  );
  $("ap-code-font").value = prefs.codeFont;
}

/** The families the app lists; in a browser tab, the default only. */
async function codeFontFamilies() {
  const fallback = { mac: [DEFAULT_CODE_FONT], powerpoint: [] };
  if (window.skydeAppWindow !== true) return fallback;
  const reply = await api("/api/app/fonts");
  if (!reply.ok) throw new Error(await reply.text());
  return reply.json();
}

/** Show the choices and the template note in the page's fields, with the look's accent. */
function syncPanel() {
  $("ap-theme").value = prefs.theme;
  $("ap-mode").value = prefs.mode;
  $("ap-code-font").value = prefs.codeFont;
  // One accent row: each look keeps its own accent, and the row shows the one in use.
  const glass = resolveLook().theme === "glass";
  $("ap-glass-accent").value = prefs.glassAccent === "mac" ? "mac" : "colour";
  $("ap-glass-accent").hidden = !glass;
  $("ap-glass-colour").value = prefs.glassAccent === "mac" ? "#0066d6" : prefs.glassAccent;
  $("ap-glass-colour").hidden = !glass || prefs.glassAccent === "mac";
  $("ap-seed").value = prefs.seed;
  $("ap-seed").hidden = glass;
  $("ap-deck").hidden = documentAccent === null;
}

/** Persist one choice and apply it. */
function choose(key, value, storeKey = key) {
  prefs[key] = value;
  store.set(storeKey, value);
  apply();
  syncPanel();
}

/**
 * Wire the gear to the Settings page and the page's fields; called once from main.js. `toast`
 * shows a font list the app could not read.
 */
export function initAppearance({ toast }) {
  $("appearance-btn").onclick = () => openBackstage("settings");
  fillCodeFonts({ mac: [DEFAULT_CODE_FONT], powerpoint: [] });
  codeFontFamilies().then(fillCodeFonts, (e) =>
    toast(`The font list could not be read: ${e.message}`, { level: "error" }),
  );
  $("ap-theme").onchange = () => choose("theme", $("ap-theme").value);
  $("ap-mode").onchange = () => choose("mode", $("ap-mode").value);
  $("ap-code-font").onchange = () => choose("codeFont", $("ap-code-font").value, "code-font");
  $("ap-glass-accent").onchange = () =>
    choose(
      "glassAccent",
      $("ap-glass-accent").value === "mac" ? "mac" : $("ap-glass-colour").value,
      "glass-accent",
    );
  $("ap-glass-colour").oninput = () =>
    choose("glassAccent", $("ap-glass-colour").value, "glass-accent");
  $("ap-seed").oninput = () => choose("seed", $("ap-seed").value);
  reduced.onchange = apply;
  dark.onchange = apply; // System mode follows the device; the dependants need to hear of it
  syncPanel();
}

// These two run at import, not in initAppearance: the look must be on <html> before the first
// paint (a later apply would flash the default look), and the lens filter has to exist for the
// panes that are drawn first.
apply();
addLens();
