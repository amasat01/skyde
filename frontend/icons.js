// Icons: Lucide (ISC licence), one JSON of SVG paths fetched on first use (vendor/icons.json).
// Provides icon nodes and the icon picker to plugin pages through the host's UI kit (`host.ui`,
// plugins.js). Pure DOM; no S state. Unknown names render a dashed placeholder box so a typo
// is visible.
import { floatPanel } from "./popover.js";
import { svgEl } from "./dom.js";
// the icon library promise: {i: name -> svg inner markup, t: name -> search tags}
let lib;
const load = () =>
  (lib ||= fetch(new URL("./vendor/icons.json", import.meta.url)).then((r) => r.json()));
/**
 * The inline SVG of an icon block's attributes (name, width = stroke width); filled when the set
 * has loaded.
 */
export function iconNode(o) {
  const s = svgEl("svg", {
    viewBox: "0 0 24 24",
    fill: "none",
    stroke: "currentColor",
    "stroke-width": parseFloat(o.width) > 0 ? parseFloat(o.width) : 2,
    "stroke-linecap": "round",
    "stroke-linejoin": "round",
  });
  load()
    .then((l) => {
      s.innerHTML =
        l.i[o.name] ?? '<rect x="3" y="3" width="18" height="18" rx="2" stroke-dasharray="3 3"/>';
      s.dataset.name = o.name || "";
    })
    .catch((e) => console.warn(`icon set not loaded: ${e.message}`));
  return s;
}
/**
 * Resolves when the icon set has loaded, so an iconNode made before this call is filled in (its own
 * fill runs first: it was chained on the same promise earlier).
 */
export const iconsLoaded = () => load().catch(() => {});
/**
 * Searchable picker under `anchor`; pick(name) on a click, Escape or an outside click closes it.
 */
export async function picker(anchor, pick) {
  const l = await load(),
    box = Object.assign(document.createElement("div"), {
      id: "icon-picker",
      role: "dialog",
      ariaLabel: "Icons",
    }),
    q = Object.assign(document.createElement("input"), {
      type: "search",
      placeholder: "Search icons",
      ariaLabel: "Search icons",
    }),
    grid = document.createElement("div");
  const names = Object.keys(l.i),
    show = () => {
      const w = q.value.trim().toLowerCase().split(/\s+/).filter(Boolean);
      grid.replaceChildren(
        ...names
          .filter((n) => w.every((x) => n.includes(x) || l.t[n].includes(x)))
          .slice(0, 96)
          .map((n) => {
            const b = Object.assign(document.createElement("button"), {
              type: "button",
              title: n,
              ariaLabel: n,
            });
            b.dataset.name = n;
            b.append(iconNode({ name: n }));
            return b;
          }),
      );
    };
  q.oninput = show;
  grid.onclick = (e) => {
    const n = /** @type {Element} */ (e.target).closest("button")?.dataset.name;
    if (n) {
      box.close();
      pick(n);
    }
  };
  const r = anchor.getBoundingClientRect();
  box.append(q, grid);
  floatPanel(box, { at: { x: r.left, y: r.bottom + 4 }, w: 400, outside: true });
  show();
  q.focus();
}
