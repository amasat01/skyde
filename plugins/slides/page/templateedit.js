// Edit template (Design > Edit template): the stage shows the current slide's layout with its
// pieces (title, body, left, right, footer, number, logo) selectable like layout boxes. What is
// moved, resized or hidden is written to the deck's `template_<layout>` front matter key and holds
// for every slide on that layout. The gestures are the editor's (editcore.js routes them here while
// `tpl-editing` is on the deck root); this module owns the mode, its bar (layout list, title slot,
// hidden pieces, Done) and the report of keys the template cannot take.
import { host } from "./host.js";
import { root } from "./deckstate.js";
import { app, editing, select, tplLayout } from "./editcore.js";
import { beginTemplateHistory, endTemplateHistory, redraw } from "./deckdoc.js";
import { setFormatPane } from "./format.js";
import { setTemplate } from "./edit.js";
import { layoutKey, templateOf } from "./deck.js";
import { LAYOUTS, themeLayout } from "./slides.js";
import { getTheme } from "./theme.js";

let bar = null;

/** The layout names a slide can write that the template has: its own and its aliases. */
export function layoutNames() {
  const theme = getTheme();
  if (!theme) return [...LAYOUTS];
  const names = [...Object.keys(theme.layouts || {}), ...Object.keys(theme.aliases || {})];
  return [...new Set(names)].filter((n) => themeLayout(n));
}

/**
 * Toast what the deck's `template_<layout>` keys and its slides' `style:` keys hold that cannot
 * be taken: a key whose layout the template lacks, and the members that are unknown or invalid.
 * The keys stay as written.
 */
export function reportTemplate(meta, slides = []) {
  const known = new Set(layoutNames().map(layoutKey)),
    said = [
      ...Object.entries(templateOf(meta)).flatMap(([key, entry]) =>
        !known.has(key)
          ? [`template_${key}: the template has no layout ${key}`]
          : entry.ignored
            ? [`template_${key}: ignored ${entry.ignored.join(", ")}`]
            : [],
      ),
      ...slides.flatMap((slide, i) =>
        slide.style.ignored
          ? [`slide ${i + 1} style: ignored ${slide.style.ignored.join(", ")}`]
          : [],
      ),
    ];
  // one toast: a later one would replace an earlier
  if (said.length) host.toast(said.join("; "));
}

const element = (tag, props, ...kids) => {
  const e = Object.assign(document.createElement(tag), props);
  e.append(...kids);
  return e;
};

// the bar's elements: built once, filled by syncTemplateEdit
function build() {
  const layouts = element("select", { id: "tpl-layout", title: "Layout to edit" }),
    slot = element("select", {
      id: "tpl-slot",
      title: "The template placeholder that holds the title",
    }),
    hidden = element("span", { id: "tpl-hidden" }),
    done = element("button", { type: "button", id: "tpl-done", textContent: "Done" });
  layouts.onchange = () => {
    const at = app.deck().slides.findIndex((s) => layoutKey(s.layout) === layouts.value);
    if (at >= 0) app.show(at);
  };
  slot.onchange = () =>
    app.edit((t) => setTemplate(t, tplLayout(), "title_slot", slot.value || null));
  done.onclick = leaveTemplateEdit;
  bar = element(
    "div",
    { id: "tpl-bar", className: "tpl-bar", hidden: true },
    element("b", { textContent: "Edit template" }),
    layouts,
    slot,
    hidden,
    done,
  );
  root.append(bar);
}

/**
 * Refresh the bar for the current slide (called after every render of the stage): the layouts the
 * template has with the number of slides on each, the title slots of the shown layout, and a
 * button for every piece the template hides there.
 */
export function syncTemplateEdit() {
  if (!bar) return;
  const layout = tplLayout();
  bar.hidden = !layout;
  if (!layout) return;
  const slides = app.deck().slides,
    here = layoutKey(layout),
    names = [...new Set([...layoutNames(), layout])];
  bar.querySelector("#tpl-layout").replaceChildren(
    ...names.map((name) => {
      const n = slides.filter((s) => layoutKey(s.layout) === layoutKey(name)).length;
      return Object.assign(new Option(`${name} (${n})`, layoutKey(name)), { disabled: !n });
    }),
  );
  bar.querySelector("#tpl-layout").value = here;
  const slots = themeLayout(layout)?.slots || [],
    pick = bar.querySelector("#tpl-slot"),
    entry = /** @type {Record<string, any>} */ (templateOf(app.deck().meta)[here] || {});
  pick.hidden = !slots.length;
  pick.replaceChildren(
    new Option("Title slot: the template's own", ""),
    ...slots.map((s) => new Option(s.name)),
  );
  pick.value = entry.title_slot || "";
  bar.querySelector("#tpl-hidden").replaceChildren(
    ...Object.keys(entry)
      .filter((piece) => entry[piece] === "hidden")
      .map((piece) =>
        element("button", {
          type: "button",
          textContent: `Show ${piece}`,
          onclick: () => app.edit((t) => setTemplate(t, layout, piece, null)),
        }),
      ),
  );
}

/** Leave Edit template: its undo history closes (the edits stay in the deck). */
export function leaveTemplateEdit() {
  if (!root.classList.contains("tpl-editing")) return;
  root.classList.remove("tpl-editing");
  endTemplateHistory();
  redraw();
  syncTemplateEdit();
}

/** Enter Edit template with nothing selected and the format pane open; a fresh undo history. */
export function enterTemplateEdit() {
  if (root.classList.contains("tpl-editing") || !editing()) return;
  if (!bar) build();
  select(null);
  beginTemplateHistory();
  root.classList.add("tpl-editing");
  setFormatPane(true);
  redraw();
  syncTemplateEdit();
}

/** Design > Edit template: enter the mode, or leave it when it is on. */
export const toggleTemplateEdit = () =>
  root.classList.contains("tpl-editing") ? leaveTemplateEdit() : enterTemplateEdit();
