// "Diagram style..." panel: the Mermaid options of one diagram box (block attributes) with a live
// preview; "Use as deck default" and "Reset to theme" are one undo step each. Opened from the item
// context menu in menus.js as a floating panel (popover.js); the preview is rendered by rich.js
// renderDiagram. No S state.
import * as E from "./edit.js";
import { host } from "./host.js";
import { MERMAID_KEYS, renderDiagram } from "./rich.js";
// [attribute, label, options list or input type]; an empty value means "theme default" and removes
// the attribute
/** @type {[string, string, string | string[]][]} */
const FIELDS = [
  ["look", "Look", ["", "classic", "handDrawn"]],
  ["curve", "Curve", ["", "basis", "linear", "step"]],
  ["palette", "Palette", ["", "mono", "accents"]],
  ["fit", "Fit", ["", "contain", "natural"]],
  ["radius", "Radius (px)", "number"],
  ["line", "Line (px)", "number"],
  ["font", "Font", "text"],
];
// the attributes as a `key=value` string, the form of the deck's `mermaid:` key
const text = (o) =>
  MERMAID_KEYS.filter((k) => o[k] != null && o[k] !== "")
    .map((k) => `${k}=${/\s/.test(o[k]) ? `"${o[k]}"` : o[k]}`)
    .join(" ");
/**
 * Open the panel for a diagram block. `app` is the editor's app (cur, edit); `item` the parsed
 * block (id, text, opts). Each field change is written to the block at once (one undo step) and the
 * preview redraws.
 */
export function diagramStyle(app, item) {
  const id = item.id,
    cur = app.cur(),
    src = (/```mermaid\n([\s\S]*?)```/.exec(item.text) || [, ""])[1],
    box = host.ui.h("div", { id: "mmstyle", role: "dialog", ariaLabel: "Diagram style" }),
    pv = host.ui.h("div", { className: "mermaid mmd-pv" }),
    /** @type {Record<string, HTMLInputElement | HTMLSelectElement>} */
    ctl = {};
  let own = Object.fromEntries(
    MERMAID_KEYS.filter((k) => item.opts[k] != null).map((k) => [k, item.opts[k]]),
  );
  const paint = () => {
    for (const [k, , t] of FIELDS) ctl[k].value = own[k] ?? "";
    renderDiagram(pv, src, own);
  };
  const grid = host.ui.h("div", { className: "ms-grid" });
  for (const [k, label, t] of FIELDS) {
    const c = (ctl[k] = Array.isArray(t)
      ? host.ui.h(
          "select",
          {},
          ...t.map((v) => host.ui.h("option", { value: v, textContent: v || "theme default" })),
        )
      : host.ui.h("input", { type: t, placeholder: "theme default", min: 0 }));
    c.ariaLabel = label;
    c.onchange = () => {
      const v = c.value.trim();
      if (v === "") delete own[k];
      else own[k] = v;
      app.edit((x) => E.setAttrs(x, cur, id, { [k]: v === "" ? null : v }));
      paint();
    };
    grid.append(host.ui.h("label", {}, label), c);
  }
  const clear = Object.fromEntries(MERMAID_KEYS.map((k) => [k, null]));
  box.append(
    host.ui.h("b", { textContent: "Diagram style" }),
    pv,
    grid,
    host.ui.h(
      "div",
      { className: "ms-bar" },
      host.ui.h("button", {
        type: "button",
        textContent: "Use as deck default",
        onclick: () => {
          const s = text(own);
          own = {};
          app.edit((x) => E.setSlideKeys(E.setAttrs(x, cur, id, clear), 0, { mermaid: s || null }));
          paint();
        },
      }),
      host.ui.h("button", {
        type: "button",
        textContent: "Reset to theme",
        onclick: () => {
          own = {};
          app.edit((x) => E.setSlideKeys(E.setAttrs(x, cur, id, clear), 0, { mermaid: null }));
          paint();
        },
      }),
      host.ui.h("span", { className: "tg-sp" }),
      host.ui.h("button", { type: "button", textContent: "Close", onclick: () => box.close() }),
    ),
  );
  host.ui.floatPanel(box);
  paint();
}
