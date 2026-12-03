// Context menus and slide menu entries of the editor: the right-click menu on items and on the
// empty slide, and the one floating menu() used by the Arrange/Appear buttons and the slide panel.
// Imported by editor.js and format.js. Builds item lists from the editor's selection (sel) and
// routes every command through app.edit (one undo step). No S state.
import { $, root } from "./deckstate.js";
import { host } from "./host.js";
import { parse } from "./deck.js";
import * as E from "./edit.js";
import { diagramStyle } from "./diagramstyle.js";
import {
  CAP,
  appearItems,
  arrangeItems,
  cellKeys,
  cellStyleItems,
  group,
  showItem,
  tag,
  ungroup,
} from "./arrange.js";
import {
  app,
  bgItem,
  clip,
  copy,
  cut,
  deleteSelection,
  done,
  duplicateSelection,
  editing,
  expandToGroups,
  groupOf,
  keyOf,
  pasteClip,
  sel,
  select,
  slotOf,
  editArea,
  toClipboard,
  top,
  ui,
} from "./editcore.js";
import { boxes, openPanel, shapes } from "./format.js";
import { addWeb } from "./insert.js";
import { layoutNames, notes } from "./panes.js";

// --- the Edit-mode right-click menu: one builder over the commands above
/** The modifier shown in shortcut hints: the Command glyph on a Mac, else "Ctrl+". */
export const MOD = /Mac/.test(navigator.platform) ? "\u2318" : "Ctrl+";
/**
 * Which Format panel the selection takes: shapes -> fill, text boxes -> color, cells -> cell
 * style menu, else null.
 */
function formatKind() {
  if (shapes().length) return "fill";
  if (boxes().length) return "color";
  if (cellKeys().length) return "cell";
  return null;
}
/** Format…: the cell-style menu for cells, otherwise the matching format panel. */
export function openFormat() {
  const kind = formatKind(),
    b = $("fmt-cellb").getBoundingClientRect();
  if (kind === "cell") menu(cellStyleItems(), b.left, b.bottom + 4);
  else if (kind) openPanel(kind);
}
/** Submenu items for choosing slide i's layout (the current one is ticked). */
export const layoutSub = (i) =>
  layoutNames.map((l) => ({
    label: l,
    on: l === app.deck().slides[i].layout,
    run: () => app.edit((t) => E.setLayout(t, i, l), false, i),
  }));
/**
 * Slide operations used by the slide panel and menus: insert a slide after i with layout l /
 * duplicate slide i; both select the new slide.
 */
export const newAt = (i, l) => app.edit((t) => E.addSlide(t, i + 1, l), true, i + 1),
  dupAt = (i) => app.edit((t) => E.duplicateSlide(t, i), true, i + 1);
/** Delete slide i after a confirmation, selecting its neighbour. */
export const delAt = (i) =>
  app.confirm("Delete this slide?", () =>
    app.edit((t) => E.deleteSlide(t, i), true, Math.min(i, app.count() - 2)),
  );
// the Markdown source of slide i (separator head to end), for Copy slide as Markdown
const slideMd = (i) => {
  const sl = parse(app.text()).slides[i];
  return app.text().slice(sl.span.h, sl.span.e);
};
// the menu for a right-clicked item or selection: {label, run, key?, off?, on?, sub?}, "-" for a
// separator. Entries that do not apply are disabled or left out.
function itemItems() {
  const a = (label, run, o) => ({ label, run, ...o }),
    cellIds = cellKeys(),
    never = new Set(
      app
        .deck()
        .cells.filter((c) => c.opts.run === "never")
        .map((c) => c.id),
    ),
    runnable = cellIds.filter((k) => !never.has(k)),
    outputKeys = sel.filter((k) => slotOf(k).dataset.output !== undefined);
  return [
    a("Cut", cut, { key: MOD + "X" }),
    a("Copy", copy, { key: MOD + "C" }),
    a("Paste", pasteClip, { key: MOD + "V", off: !clip }),
    a("Duplicate", duplicateSelection, { key: MOD + "D" }),
    a("Delete", deleteSelection, { key: "\u232b" }),
    "-",
    { label: "Arrange", sub: arrangeItems(false) },
    a("Group", group, { key: MOD + "G", off: sel.length < 2 }),
    a("Ungroup", ungroup, { key: "\u21e7" + MOD + "G", off: !sel.some(groupOf) }),
    { label: "Appear", sub: appearItems(false) },
    "-",
    a("Format\u2026", openFormat, { off: !formatKind() }),
    ...(sel.length === 1 && /```mermaid/.test(slotOf(sel[0]).item?.text || "")
      ? [a("Diagram style\u2026", () => diagramStyle(app, slotOf(sel[0]).item))]
      : []),
    a("Add comment\u2026", () => ui.openComments(sel[0], true), {
      off: sel.length !== 1,
    }),
    ...(sel.some((k) => "conn" in slotOf(k).dataset)
      ? [
          {
            label: "Route",
            sub: ["straight", "elbow"].map((v) => ({
              label: CAP(v),
              on: sel.every((k) => (slotOf(k).item.opts.route || "straight") === v),
              run: () => tag({ route: v === "straight" ? null : v }),
            })),
          },
        ]
      : []),
    a("Copy as Markdown", () => toClipboard(E.copyItems(app.text(), app.cur(), sel))),
    ...(cellIds.length
      ? [
          "-",
          ...(runnable.length ? [a("Run", () => runnable.forEach((k) => app.runCell(k)))] : []),
          ...(runnable.includes(cellIds[0])
            ? [a("Run this and below", () => app.runFrom(cellIds[0]))]
            : []),
          a("Clear output", () => cellIds.forEach((k) => app.clearCell(k))),
          showItem(),
          { label: "Cell style", sub: cellStyleItems() },
        ]
      : []),
    ...(sel.length === 1 && slotOf(sel[0]).dataset.qr !== undefined
      ? [a("QR style\u2026", () => import("./qrpanel.js").then((m) => m.qrPanel(app, sel[0])))]
      : []),
    ...(outputKeys.length
      ? ["-", a("Run cell", () => outputKeys.forEach((k) => app.runCell(slotOf(k).dataset.output)))]
      : []),
  ];
}
// the menu for a right-click on the empty slide
const slideItems = () => [
  { label: "Paste", key: MOD + "V", off: !clip, run: pasteClip },
  "-",
  bgItem,
  { label: "Layout", sub: layoutSub(app.cur()) },
  { label: "Insert web item\u2026", run: addWeb },
  { label: "New slide after", run: () => newAt(app.cur(), "default") },
  { label: "Copy slide as Markdown", run: () => toClipboard(slideMd(app.cur())) },
  {
    label: "Speaker notes",
    run: () => {
      root.classList.remove("notes-off");
      host.context.set("slides.notes", true);
      $("notes-ed").focus();
    },
  },
];
/** contextmenu handler of the Edit-mode stage. */
export function context(e) {
  // right-click: an item (selected first unless it already is, so a multi-selection keeps acting as
  // one) or the empty slide
  if (!editing() || editArea) return;
  e.preventDefault();
  const slot = e.target.closest(".slot");
  if (slot) {
    if (!sel.includes(keyOf(slot))) select(expandToGroups([keyOf(slot)]));
    menu(itemItems(), e.clientX, e.clientY);
  } else {
    select(null);
    menu(slideItems(), e.clientX, e.clientY);
  }
  $("menu").dataset.for = "";
}

// --- menus: one floating list for the Arrange / Appear buttons and the slide panel's right-click
/** Hide the floating menu. */
export const closeMenu = () => {
  $("menu").hidden = true;
};
/**
 * Show the floating menu at (x, y), kept inside the window. `items`: [{label, run, key?, on?, off?,
 * sub?: items}] or "-" separators. Submenus open on hover or click inside the same list (so they
 * scroll with it); running an item closes the menu and ends any text edit first.
 */
export function menu(items, x, y) {
  const m = $("menu"),
    fit = () => {
      const top = Math.max(4, Math.min(y, innerHeight - m.offsetHeight - 4));
      Object.assign(m.style, {
        left: Math.max(4, Math.min(x, innerWidth - m.offsetWidth - 4)) + "px",
        top: top + "px",
        maxHeight: innerHeight - top - 4 + "px",
      });
    },
    build = (it) => {
      // on screen once; opened submenus scroll inside it
      if (it === "-") return document.createElement("hr");
      const b = Object.assign(document.createElement("button"), {
        type: "button",
        textContent: it.label,
        disabled: !!it.off,
      });
      b.classList.toggle("on", !!it.on);
      if (it.key || it.sub)
        b.append(
          Object.assign(document.createElement("span"), {
            className: "k",
            textContent: it.key || "\u25b8",
          }),
        ); // shortcut hint, or the submenu arrow
      // A submenu opens when the pointer moves onto its item, and the others close. On movement,
      // not mouseenter: when the list scrolls under a resting pointer the browser re-hovers
      // whatever item lands there, and that must not close the submenu being scrolled to.
      b.onmousemove = () => {
        for (const o of m.querySelectorAll(".sub"))
          o.hidden = !o.contains(b) && o !== b.nextElementSibling;
      };
      if (!it.sub) {
        b.onclick = () => {
          closeMenu();
          if (editArea) done();
          it.run();
        };
        return b;
      }
      const sub = Object.assign(document.createElement("div"), { className: "sub", hidden: true });
      sub.append(...it.sub.flatMap(build));
      b.onclick = () => {
        sub.hidden = false;
      };
      return [b, sub];
    };
  m.replaceChildren(...items.flatMap(build));
  m.hidden = false;
  fit();
}
