// Theme application: the template's tokens go to the stage only (never the app chrome, which only
// takes the template's accent through appearance.js); the stage size comes back. The slides
// service builds the theme (themeFor); a template that runs code is built only after the user
// trusts it (trustedTheme, the host's trust question). Called from deckdoc.js;
// getTheme/themeLogo/stageHex are read by export.js, slides.js, format.js and panes.js. The
// stage's tokens become the Deck's set of the host's token set (tokens.js).
// The deck's own `theme:` overrides of the template (parseCustom, customText) are merged over the
// template's tokens in applyTheme, so every reader of the stage follows them.
// Writes <style id=theme-vars>, <style id=theme-fonts>, <style id=native-css> and CSS custom
// properties on <html>.
import { host } from "./host.js";
import { STAGE } from "./deckstate.js";
// the template as the service built it, and the theme in force: the same with the deck's overrides
// merged over its tokens
let logoFactor = 1,
  template = null,
  theme = null,
  // the overrides as tokens (`--accent1`: "#00AE9D"), for layoutLook to put above a layout's own
  overrides = {};

/**
 * The mode a template is built in: the deck's `template_mode`, else the app's own (light or dark),
 * so a web theme with both looks shows the one the app is in.
 */
export const templateMode = (m) => m.template_mode || (host.theme.look().dark ? "dark" : "light");

// how long a theme build runs before the stage says it is applying one (a cached theme is quicker)
const APPLYING_DELAY_MS = 400;

/**
 * The slides service's theme reply for the theme keys (`template`, `template_mode`,
 * `template_python`) of front matter `m` of the deck at workspace path `path`. A slow build (a web
 * theme's import takes seconds) shows "Applying the template…" on the stage meanwhile. `rebuild`
 * asks for a fresh build of a web theme instead of its cached copy.
 */
export async function themeFor(m, path, rebuild = false) {
  const line = document.getElementById("loading"),
    slow = setTimeout(() => {
      line.textContent = "Applying the template…";
      line.hidden = false;
    }, APPLYING_DELAY_MS);
  try {
    return await host.api("theme", {
      path,
      template: m.template || "",
      mode: templateMode(m),
      python: m.template_python || "",
      rebuild,
    });
  } finally {
    clearTimeout(slow);
    line.hidden = true;
  }
}

/**
 * Ask the service, for the web template of front matter `m`, whether its site changed since the
 * cached theme was built: `{changed: false}`, or `{changed: true, theme}` once it was built again.
 * Only a web address has a site to check; any other template answers `{changed: false}`.
 */
export async function themeCheck(m, path) {
  if (!/^https?:\/\//i.test(m.template || "")) return { changed: false };
  return host.api("theme_check", { path, template: m.template, mode: templateMode(m) });
}

/**
 * Theme reply `r` of front matter `m` of the deck at `path` after the trust question: a template
 * that runs code is asked about (once per run of the service: a "Not now" is remembered there),
 * and when trusted its theme is fetched again, afresh when `rebuild` asked for that. Declined, the
 * reply stays, with a notice.
 */
export async function trustedTheme(r, m, path, rebuild = false) {
  const u = r.theme_untrusted;
  if (!u) return r;
  host.toast("theme: untrusted template, showing the default theme");
  const none = { ...r, theme_error: "untrusted template (not trusted: nothing was run)" };
  if (u.declined) return none;
  const trusted = await host.ui.trust({
    title: "Trust this deck?",
    lead: "This deck builds its theme by running code on this Mac: ",
    command: u.command,
  });
  const answer = { path, template: u.template, python: m.template_python || "" };
  await host.api("trust", trusted ? answer : { ...answer, decline: true });
  return trusted ? themeFor(m, path, rebuild) : none;
}

// --- the deck's `theme:` key: overrides of the template, written by hand or by Design > Customize

/** Deck `theme:` member -> the template token it overrides. */
const MEMBERS = {
  brand: "--dk2",
  accent: "--accent1",
  background: "--bg",
  text: "--fg",
  code_bg: "--code-bg",
  heading_font: "--font-head",
  body_font: "--font-body",
};
/** The members in the order they are written, `logo_size` (percent of the template logo) last. */
export const CUSTOM_MEMBERS = [...Object.keys(MEMBERS), "logo_size"];
const LOGO_SIZE = { min: 10, max: 200 };
const isColour = (v) => host.ui.colour.isHex6(v),
  // a font name safe to put in CSS: the service's check (themes/pptx.rs font_ok)
  isFont = (v) => /^[\p{L}\p{N}_ .+-]{1,64}$/u.test(v),
  isLogoSize = (v) => /^\d+$/.test(v) && +v >= LOGO_SIZE.min && +v <= LOGO_SIZE.max;
const VALID = {
  brand: isColour,
  accent: isColour,
  background: isColour,
  text: isColour,
  code_bg: isColour,
  heading_font: isFont,
  body_font: isFont,
  logo_size: isLogoSize,
};
const MEMBER = /([\w-]+)\s*:\s*("[^"]*"|[^,}]*)/g;

/**
 * The overrides in the `theme:` front matter value `value` (`{accent: "#00AE9D", logo_size: 60}`):
 * `members` by name with their value as written, and `ignored`, the `name: value` of every member
 * that is unknown or invalid (a colour is #rrggbb, a font passes the service's name check, the logo
 * size is a whole number of percent in range).
 */
export function parseCustom(value) {
  const members = {},
    ignored = [];
  for (const [, name, raw] of (value || "").matchAll(MEMBER)) {
    const v = raw.trim().replace(/^"(.*)"$/, "$1");
    if (VALID[name]?.(v)) members[name] = v;
    else ignored.push(`${name}: ${v}`);
  }
  return { members, ignored };
}

/** The `theme:` front matter value of `members` ({name: value}), or null when there is none. */
export function customText(members) {
  const parts = CUSTOM_MEMBERS.filter((name) => members[name] != null).map((name) =>
    name === "logo_size" ? `${name}: ${members[name]}` : `${name}: "${members[name]}"`,
  );
  return parts.length ? `{${parts.join(", ")}}` : null;
}

/** The deck's `logo_size` as a factor (1 without it): the theme's own logo frame scales by it. */
export const logoScale = () => logoFactor;

/** The theme currently applied, the deck's overrides included (null = built-in look). */
export const getTheme = () => theme;

/** The template as built, without the deck's overrides (null = built-in look). */
export const getTemplate = () => template;

/** URL of a theme asset file (the host serves them under assets.base). */
export const themeAsset = (file) => host.url(`${theme.assets.base}${encodeURIComponent(file)}`);
/** The theme's own logo (used when the deck sets none), or "". */
export const themeLogo = () =>
  theme?.assets?.base && theme.assets.logo ? themeAsset(theme.assets.logo) : "";

/**
 * The stage's colour token `name` as #rrggbb, resolved for the mode in force (the tokens may be
 * light-dark() pairs), or "" when the stage has no such token.
 */
export const stageHex = (name) =>
  host.theme.read(document.getElementById("stage"), [name])[name] ?? "";

/**
 * Hand the host the Deck's token set: the host's tokens and the template's, as the stage computes
 * them; called after a theme is applied and again when the mode or look changes.
 */
function setDeckTokens() {
  const stage = document.getElementById("stage");
  if (stage)
    host.theme.set(
      host.theme.read(stage, [...host.theme.names, ...Object.keys(theme?.tokens ?? {})]),
    );
}

/** Keep the Deck's token set current with the mode and look; called once the host has started. */
export function initTheme() {
  document.addEventListener("skyde-appearance", setDeckTokens);
}

// WCAG relative luminance of a #rrggbb colour (the formula lives in a11y.js)
const luminance = (colour) => host.ui.colour.lum(host.ui.colour.parseHex(colour));
// a colour between the slide background and foreground, `pct` percent towards the foreground
// foreground luminance below which the text is dark, so the dark-on-light code colours are used
const DARK_FOREGROUND = 0.4;
const mix = (pct) => `color-mix(in srgb, var(--bg) ${100 - pct}%, var(--fg) ${pct}%)`;
// code-highlight colours for a theme that gives no --hl-* tokens: the root's follow the editor's
// mode, so a template slide, which has its own background, takes the pair that suits it
const LIGHT_ON_DARK = {
  "--hl-keyword": "#ff9a6c",
  "--hl-string": "#8fd672",
  "--hl-number": "#ffc66d",
  "--hl-comment": "#98a6b5",
  "--hl-func": "#6cc4ff",
  "--hl-type": "#24cbe5",
};
const DARK_ON_LIGHT = {
  "--hl-keyword": "#b3340a",
  "--hl-string": "#2a6e12",
  "--hl-number": "#8a5300",
  "--hl-comment": "#5b6673",
  "--hl-func": "#0b5c99",
  "--hl-type": "#0a6b78",
};

/**
 * The colour tokens that follow from the text colour `fg` (#rrggbb) on the background in force:
 * text, muted, surface and border shades mixed with `--bg`, and the code colours that read on it,
 * the `--hl-*` the theme's `tokens` give winning.
 */
function readable(fg, tokens) {
  const dark = host.ui.colour.isHex6(fg) && luminance(fg) < DARK_FOREGROUND;
  return {
    "--text": "var(--fg)",
    "--text-2": "var(--fg)",
    "--muted": "color-mix(in srgb, var(--fg) 60%, var(--bg))",
    "--surface": mix(8),
    "--surface-2": mix(16),
    "--border": mix(30),
    "--gauge-track": "var(--surface-2)",
    ...(dark ? DARK_ON_LIGHT : LIGHT_ON_DARK),
    ...Object.fromEntries(Object.entries(tokens).filter(([n]) => n.startsWith("--hl-"))),
  };
}

/**
 * Give slide element `el` the colours of its template layout when they are not the theme's: the
 * layout's `--bg` and `--fg` (a template's cover and content layouts may differ) and the shades
 * that follow from them. The deck's `theme:` background and text win over the layout's. A slide's
 * own `text` key wins over them, so it is not called then.
 */
export function layoutLook(el, own) {
  if (!theme) return;
  const tokens = theme.tokens,
    bg = overrides["--bg"] || own?.["--bg"] || tokens["--bg"],
    fg = overrides["--fg"] || own?.["--fg"] || tokens["--fg"];
  // the layout's picture would hide the deck's background: it goes, as for a slide's own background
  if (overrides["--bg"] && el.dataset.bg === undefined) {
    el.dataset.bg = "";
    el.style.background = bg;
  }
  if (bg === tokens["--bg"] && fg === tokens["--fg"]) return;
  const vars = { ...(bg && { "--bg": bg }), ...(fg && { "--fg": fg }), ...readable(fg, tokens) };
  for (const [name, value] of Object.entries(vars)) el.style.setProperty(name, value);
}

// how far apart a colour's strongest and weakest channels are (0..1) for it to count as a colour,
// not a grey
const BRAND_CHROMA = 0.1;
/**
 * The template's brand colour: the first of its dark colours (`dk1`, `dk2`) that is a dark colour
 * rather than black, white or a grey (a template's `dk1` is most often black, a corporate one's is
 * its navy),
 * else its first accent; null without either.
 */
function brandOf(tokens) {
  const coloured = (hex) => {
    const [r, g, b] = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255),
      high = Math.max(r, g, b),
      low = Math.min(r, g, b);
    return high - low >= BRAND_CHROMA && (high + low) / 2 <= 0.5;
  };
  const dark = [tokens["--dk1"], tokens["--dk2"]].find((hex) => hex && coloured(hex));
  return dark || tokens["--accent1"] || null;
}

/**
 * Apply a theme (null = built-in look): sets the stage size variables, fonts, the token
 * stylesheet and the docs-native CSS. `custom` is the deck's `theme:` value, merged over the
 * template's tokens (it has no effect without a template); what it holds that is invalid is
 * named in a toast. Returns {stage: {w, h}}.
 */
export function applyTheme(t, custom) {
  template = t;
  const { members, ignored } = parseCustom(t ? custom : "");
  logoFactor = members.logo_size ? members.logo_size / 100 : 1;
  if (ignored.length) host.toast(`theme: ignored ${ignored.join(", ")}`);
  overrides = Object.fromEntries(
    Object.entries(MEMBERS)
      .filter(([name]) => members[name])
      .map(([name, token]) => [token, members[name]]),
  );
  theme = t && { ...t, tokens: { ...t.tokens, ...overrides } };
  // the docs' own CSS (scoped to .docs-native by the importer), inlined so its url()s can carry the
  // token (a <link> could not)
  let nat = document.getElementById("native-css");
  if (!t?.native) nat?.remove();
  else {
    if (!nat) {
      nat = document.createElement("style");
      nat.id = "native-css";
      document.head.append(nat);
    }
    delete nat.dataset.ready;
    fetch(themeAsset(t.native.css))
      .then((r) => r.text())
      .then((css) => {
        nat.textContent = css.replace(
          /url\((["']?)(\/plugins\/slides\/api\/theme_asset\/[^)"']+)\1\)/g,
          (m, q, u) => `url("${host.url(u)}")`,
        );
        // the title slide's link uses the docs' primary button when there is one
        document.documentElement.toggleAttribute("data-nbtn", css.includes(".btn-primary"));
        // the docs' page colour: stage and letterbox
        const probe = Object.assign(document.createElement("div"), { className: "docs-native" });
        for (const [a, v] of Object.entries(t.native.html_attrs || {}))
          if (a !== "class") probe.setAttribute(a, v);
        document.body.append(probe);
        document.documentElement.style.setProperty(
          "--canvas-slide",
          getComputedStyle(probe).backgroundColor,
        );
        probe.remove();
        nat.dataset.ready = "1";
        nat.dispatchEvent(new Event("ready"));
      })
      .catch((e) => console.warn(`native theme stylesheet not applied: ${e.message}`));
  }
  const tokens = theme?.tokens || {},
    root = document.documentElement.style;
  const stage = { w: t?.stage?.w || STAGE.w, h: t?.stage?.h || STAGE.h };
  root.setProperty("--stage-w", stage.w + "px");
  root.setProperty("--stage-h", stage.h + "px");
  root.setProperty("--stage-ar", `${stage.w} / ${stage.h}`);
  let style = document.getElementById("theme-vars");
  if (!style) {
    style = document.createElement("style");
    style.id = "theme-vars";
    document.head.append(style);
  }
  let faces = document.getElementById("theme-fonts");
  if (!faces) {
    faces = document.createElement("style");
    faces.id = "theme-fonts";
    document.head.append(faces);
  }
  faces.textContent = !t?.assets?.base
    ? ""
    : (t.assets.fonts || [])
        .map(
          (f) =>
            `@font-face { font-family: "${f.family}"; font-weight: ${f.weight || 400}; ` +
            `font-style: ${f.style || "normal"}; font-display: swap; ` +
            `src: url("${themeAsset(f.file)}"); }`,
        )
        .join("\n");
  // presenting letterboxes in the slide background; in Edit mode the app's own background shows
  const bg = tokens["--bg"];
  bg ? root.setProperty("--canvas-slide", bg) : root.removeProperty("--canvas-slide");
  // the app wears the brand colour the deck names, else the template's
  host.theme.accent(overrides["--dk2"] || brandOf(tokens));
  if (!t) {
    style.textContent = "";
    setDeckTokens();
    return { stage };
  }
  const vars = {
    // the macro theme's slide look (headline weight, colour, face, corner) is for decks without a
    // template: a template's slides keep the plain look unless its tokens say otherwise
    "--title-weight": "700",
    "--title-stretch": "100%",
    "--title-color": "initial", // a template headline takes the slide text colour
    "--exhibit-radius": "14px",
    "--font": "Arial, Helvetica, sans-serif",
    ...tokens,
    "--fg": tokens["--fg"] || "#ffffff",
    "--bg": tokens["--bg"] || "#000000",
  };
  if (tokens["--font-body"]) vars["--font"] = `"${tokens["--font-body"]}", Arial, sans-serif`;
  if (tokens["--font-head"]) vars["--font-head"] = `"${tokens["--font-head"]}", sans-serif`;
  if (tokens["--font-code"])
    vars["--font-code"] = `"${tokens["--font-code"]}", ui-monospace, Menlo, monospace`;
  if (tokens["--accent1"]) vars["--accent"] = tokens["--accent1"];
  if (tokens["--accent2"]) vars["--accent-2"] = tokens["--accent2"];
  Object.assign(vars, readable(vars["--fg"], tokens));
  style.textContent = `#stage, .pv-frame { ${Object.entries(vars)
    .map(([n, v]) => `${n}: ${v};`)
    .join(" ")} }`;
  setDeckTokens();
  return { stage };
}

/** Apply the deck's `theme:` value `custom` over the template already on the stage. */
export const restyle = (custom) => applyTheme(template, custom);
