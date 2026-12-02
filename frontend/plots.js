// Plot theming: builds a matplotlib rcParams snippet from the host's token set (tokens.js), sent
// with the `setup` op (silent, no cell). Called from runtime.js when the kernel becomes ready.
// Pure; reads only the token set passed in.
import { isHex6, parseHex, toHex } from "./colour.js";

// blend two #rrggbb colours; p is the weight of `a` (0..1)
const mix = (a, b, p) => toHex(parseHex(a).map((x, i) => x * p + parseHex(b)[i] * (1 - p)));

/**
 * Colours for the snippet from a token set (name -> #rrggbb, font tokens as family lists): the
 * template's accents `--accent1..6` when it has any, else the two accents every set has.
 */
export function plotTokens(k) {
  const fg = k["--fg"] || k["--text"] || "#ffffff",
    bg = k["--bg"] || "#000000";
  const accents = [1, 2, 3, 4, 5, 6].map((i) => k[`--accent${i}`]).filter(isHex6);
  return {
    fg,
    muted: isHex6(fg) && isHex6(bg) ? mix(fg, bg, 0.4) : fg,
    accents: accents.length ? accents : [k["--accent"], k["--accent-2"]].filter(isHex6),
    font: k["--font-body"] || "",
  };
}

/**
 * The pictures' panel numbers when nothing says otherwise: base opacity [%], corner radius and
 * soft edge [px of a 1400 px wide picture].
 */
export const PANEL = { opacity: 92.5, radius: 22, soft: 28 };

/** The panel numbers in force: the defaults with the finite numbers of `own` laid over them. */
export function panelLook(own = {}) {
  const out = { ...PANEL };
  for (const key of Object.keys(PANEL)) if (Number.isFinite(own[key])) out[key] = own[key];
  return out;
}

/**
 * Python source: transparent figures, text/axes/ticks in the foreground colour, muted grid, the
 * accent colour cycle, the body font when installed; with a `ratio` above 1, figures drawn at that
 * many pixels per pixel they show (the inline backend's own 72 dpi times the ratio). The kernel
 * also gets the `panel` numbers in its environment as JSON (`SKYDE_PANEL`) for libraries that draw
 * their own pictures.
 */
export function plotSetup({ fg, muted, accents, font, ratio = 1, panel = PANEL }) {
  const json = JSON.stringify; // Python accepts JSON strings/lists as literals
  return (
    `import os as _o\n_o.environ["SKYDE_PANEL"] = ${json(JSON.stringify(panel))}\n` +
    `try:\n    import matplotlib as _m\n    from cycler import cycler as _c\n` +
    `    _m.rcParams.update({"figure.facecolor": "none", "axes.facecolor": "none", ` +
    `"savefig.facecolor": "none", "savefig.transparent": True,\n` +
    `        "text.color": ${json(fg)}, "axes.labelcolor": ${json(fg)}, ` +
    `"axes.edgecolor": ${json(fg)}, "xtick.color": ${json(fg)}, "ytick.color": ${json(fg)}, ` +
    `"grid.color": ${json(muted)}` +
    (accents.length ? `, "axes.prop_cycle": _c(color=${json(accents)})` : "") +
    (ratio > 1 ? `, "figure.dpi": ${72 * ratio}` : "") +
    `})\n` +
    (font
      ? `    from matplotlib import font_manager as _f\n` +
        `    if ${json(font)} in {_x.name for _x in _f.fontManager.ttflist}:` +
        `  # only a font the kernel's host has: no findfont warnings\n` +
        `        _m.rcParams["font.family"] = [${json(font)}, "sans-serif"]\n`
      : "") +
    `except ImportError:\n    pass\n`
  );
}
