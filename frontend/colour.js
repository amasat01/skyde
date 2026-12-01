// Colour arithmetic shared by the editor, the share pages and tools: WCAG contrast, #rrggbb
// parsing and writing. Pure; imports nothing, because the share process serves this file.
// sRGB channel (0-255) to linear light, per WCAG
const linear = (v) => ((v /= 255) <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4);
/**
 * Relative luminance (WCAG) of an [r, g, b] colour, channels 0-255. Used by contrast checks and
 * theme.js.
 * @param {number[]} rgb
 */
export const lum = ([r, g, b]) => 0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b);
/** WCAG contrast ratio of two [r, g, b] colours. */
export const ratio = (a, b) => {
  const [x, y] = [lum(a), lum(b)].sort((p, q) => q - p);
  return (x + 0.05) / (y + 0.05);
};
/** Minimum acceptable text contrast ratio (WCAG AA for normal text). */
export const MIN = 4.5;
/** True for a literal #rrggbb colour. */
export const isHex6 = (s) => /^#[0-9a-f]{6}$/i.test(s || "");
/** [r, g, b] of a literal #rgb / #rrggbb colour, else null. */
export const parseHex = (s) => {
  const m = /^#([0-9a-f]{3}|[0-9a-f]{6})$/i.exec(s || "");
  const h = m && (m[1].length === 3 ? [...m[1]].map((c) => c + c).join("") : m[1]);
  return h ? [0, 2, 4].map((i) => parseInt(h.slice(i, i + 2), 16)) : null;
};
/** "#rrggbb" of an [r, g, b] colour (channels 0-255, rounded). */
export const toHex = (rgb) =>
  "#" + rgb.map((v) => Math.round(v).toString(16).padStart(2, "0")).join("");
