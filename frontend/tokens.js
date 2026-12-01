// The host's token set: the theme tokens (CSS custom property name -> value, colours as #rrggbb,
// font tokens as family lists) that the host's own renderers draw with (the terminal, the plot
// theming of the kernel) and that `host.theme.tokens()` answers. The plugin of the active view
// sets its own with `host.theme.set(tokens)`; while the active view's plugin has set none, the host
// defaults hold: the app chrome's tokens. Switching the view restores the set of the view shown,
// and every change of the set in force is announced as `skyde-tokens` on document. Read by
// plugins.js, terminal.js and runtime.js; theme.js sets the Deck's.
import { toHex } from "./colour.js";
import { context } from "./views.js";

/** The tokens the host's renderers read; a plugin's set may hold more. */
export const HOST_TOKENS = [
  "--bg",
  "--fg",
  "--text",
  "--accent",
  "--accent-2",
  "--border",
  "--font-code",
];

const sets = new Map(); // plugin id -> the token set it gave
let inForce = ""; // JSON of the set last announced

/**
 * `css` (a token, var(), color-mix, a name) as the browser computes it; `host` carries the tokens
 * the expression refers to (default: the page body).
 */
export const resolveColour = (css, host = document.body) => {
  const e = host.appendChild(Object.assign(document.createElement("i"), { style: `color:${css}` })),
    c = getComputedStyle(e).color;
  e.remove();
  return c;
};

/** Any CSS colour as #rrggbb. */
export const hexOf = (css) => {
  const c = Object.assign(document.createElement("canvas"), { width: 1, height: 1 }).getContext(
    "2d",
    { willReadFrequently: true },
  );
  c.fillStyle = "#000";
  c.fillStyle = css;
  c.fillRect(0, 0, 1, 1);
  return toHex([...c.getImageData(0, 0, 1, 1).data].slice(0, 3));
};

/**
 * The tokens `names` as element `el` computes them, for the mode in force (a token may be a
 * light-dark() pair): a font token (`--font...`, a family list) as written, any other as #rrggbb;
 * a name `el` does not carry is left out.
 */
export function readTokens(el, names) {
  const style = getComputedStyle(el),
    read = {};
  for (const name of new Set(names)) {
    const raw = style.getPropertyValue(name).trim();
    if (raw) read[name] = name.startsWith("--font") ? raw : hexOf(resolveColour(raw, el));
  }
  return read;
}

/** The plugin whose view is active (the first segment of `view`), or "" for a code tab. */
const activePlugin = () => {
  const view = context.get("view") ?? "";
  return view.includes(".") ? view.split(".")[0] : "";
};

/** The token set in force: the active view's plugin's, else the host defaults. */
export const tokens = () =>
  sets.has(activePlugin())
    ? { ...sets.get(activePlugin()) }
    : readTokens(document.documentElement, HOST_TOKENS);

/** Announce `skyde-tokens` when the set in force differs from the one last announced. */
function announce() {
  const now = JSON.stringify(tokens());
  if (now === inForce) return;
  inForce = now;
  document.dispatchEvent(new Event("skyde-tokens"));
}

/** Set plugin `plugin`'s token set (null: back to the host defaults). */
export function setTokens(plugin, set) {
  if (set) sets.set(plugin, { ...set });
  else sets.delete(plugin);
  announce();
}

context.on((key) => key === "view" && announce());
document.addEventListener("skyde-appearance", announce); // the defaults follow the mode and look
