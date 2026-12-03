// The Deck's ribbon commands: the handler of every command of the slides manifest's `ribbon`
// (the host draws the tabs, groups and controls), and the context keys the deck keeps for them:
// `selection.kind` (`slides.<kind>`, the item tabs follow it) and the toggles' values. Wired by
// index.js (main window only). Share, Record and Magnify work with or without a show: the share
// and the recording modules and zoom.js own the state, this file only presses them.
import { host } from "./host.js";
import { enterTemplateEdit, toggleTemplateEdit } from "./templateedit.js";
import { rebuildTemplate, reapplyTemplate } from "./deckdoc.js";
import { D, root } from "./deckstate.js";
import { appearItems } from "./arrange.js";
import { toggle as canvasToggle } from "./canvas.js";
import { setAttrs, setSlideKeys, tableMd, tables } from "./edit.js";
import {
  DEFAULT,
  app,
  bgItem,
  copy,
  cut,
  deleteSelection,
  duplicateSelection,
  pasteboardOn,
  pasteClip,
  pbToggle,
  sel,
  slotOf,
} from "./editcore.js";
import { insertKind, insertOverlay, shapeMenu, toggleNotes } from "./editor.js";
import { findOpen } from "./find.js";
import { formatPaneOpen, secItems, setFormatPane } from "./format.js";
import { addWeb, askText, insert } from "./insert.js";
import { delAt, dupAt, menu } from "./menus.js";
import { open as openPrepare } from "./prepare.js";
import { toggleRecord, recording } from "./rec.js";
import { shareItems } from "./share.js";
import { tableSizePicker } from "./tablegrid.js";
import { templateMenu } from "./templates.js";
import { zoomToggle } from "./zoom.js";

const LONE_PICTURE = /^!\[[^\]]*\]\([^)]*\)$/;

/** The kind of the one selected item, or null for none, several or a kind with no tab. */
function selectedKind() {
  if (sel.length !== 1) return null;
  const item = slotOf(sel[0]).item;
  if (item.shape) return "shape";
  if (item.type === "qr") return "qr";
  if (item.type === "cell") return "cell";
  if (item.type !== "block") return null;
  if (LONE_PICTURE.test(item.text.trim())) return "picture";
  return tables(item.text).length ? "table" : null;
}

/** Tell the host what is selected while the Deck is in front: its item tab follows. */
function followSelection() {
  if (host.context.get("view") !== "slides.edit") return;
  const kind = selectedKind();
  host.selection.set(kind ? `slides.${kind}` : "");
  markAnimations();
}

/** Open `items` as a menu under `control`, the ribbon button pressed. */
function menuUnder(control, items) {
  const r = control.getBoundingClientRect();
  menu(items, r.left, r.bottom + 4);
}

/** The id of the code cell that the selected item shows. */
const selectedCell = () => slotOf(sel[0]).dataset.for;

/** Open the table size picker under `control`; the chosen size is inserted as a Markdown table. */
function insertTable(control) {
  const r = control.getBoundingClientRect();
  tableSizePicker({ x: r.left, y: r.bottom + 4 }, (rows, columns) => {
    const head = Array.from({ length: columns }, (_, c) => `Column ${c + 1}`),
      body = Array.from({ length: rows - 1 }, () => head.map(() => ""));
    insert(
      "table",
      tableMd(
        [head, ...body],
        head.map(() => ""),
      ),
    );
  });
}

/** The menu of Insert > QR: the two share links, or a link of the user's own. */
function qrItems() {
  const link = async () => {
    const url = await askText("Address the code opens");
    if (!url) return;
    if (!/^https?:\/\//.test(url)) return app.toast("Enter an http(s) address");
    insert("qr", url, DEFAULT.qr, "url");
  };
  return [
    { label: "Phone remote", run: () => insert("qr", "remote", DEFAULT.qr, "for") },
    { label: "Audience link", run: () => insert("qr", "audience", DEFAULT.qr, "for") },
    { label: "A link\u2026", run: link },
  ];
}

const TRANSITIONS = ["morph", "fade", "push", "none"];
const currentSlide = () => app.deck().slides[app.cur()];

/**
 * Give the current slide or, with `all`, every slide the transition `name`. Morph, the default, is
 * written as no key at all. One edit, so one undo step.
 */
function setTransition(name, all) {
  const value = name === "morph" ? null : name,
    targets = all ? app.deck().slides.keys() : [app.cur()];
  app.edit((t) => [...targets].reduce((x, i) => setSlideKeys(x, i, { transition: value }), t));
}

/** The previous slide's code cells, the ones a morph can start from. */
const previousCells = () => (app.cur() > 0 ? app.deck().slides[app.cur() - 1].cells : []);

/** The menu of Animations > Morph code: the previous slide's code cells, or none. */
function morphItems() {
  const cell = currentSlide().cells.find((c) => c.id === selectedCell()),
    from = cell.opts["morph-from"],
    set = (value) => app.edit((t) => setAttrs(t, app.cur(), cell.id, { "morph-from": value }));
  return [
    { label: "None", on: !from, run: () => set(null) },
    "-",
    ...previousCells().map((c) => ({
      label: `${c.id}: ${c.code.trim().split("\n")[0]}`,
      on: from === c.id,
      run: () => set(c.id),
    })),
  ];
}

/** Design > Template: the template menu under `control`; the choice is the deck's `template`. */
function chooseTemplate(control) {
  const r = control.getBoundingClientRect(),
    current = app.deck().meta.template || "",
    // the first slide's front matter holds the deck's keys; the template the deck already has
    // leaves them as they are, so choosing it again builds it again (a site that failed, a file
    // that changed)
    set = (template) =>
      template && template === current
        ? reapplyTemplate()
        : app.edit((t) => setSlideKeys(t, 0, { template: template || null }));
  templateMenu(D.deckPath, current, set, r.left, r.bottom + 4).catch((e) =>
    app.toast(e.message, { level: "error" }),
  );
}

/** Keep the animation keys of the context: this slide's transition, and whether a morph applies. */
function markAnimations() {
  // the ribbon is wired before any deck is open
  if (host.context.get("view") !== "slides.edit" || !app.deck()) return;
  host.context.set("slides.transition", currentSlide().meta.transition || "morph");
  host.context.set("slides.morphable", selectedKind() === "cell" && previousCells().length > 0);
}

/** Keep the context keys of the toggles that the deck's own state decides. */
function markToggles() {
  const markPasteboard = () => host.context.set("slides.pasteboard", pasteboardOn),
    markPane = () => host.context.set("slides.formatPane", formatPaneOpen()),
    markRecording = () => host.context.set("slides.recording", recording());
  document.addEventListener("skyde-pasteboard", markPasteboard);
  document.addEventListener("skyde-format-pane", markPane);
  document.addEventListener("skyde-recording", markRecording);
  markPasteboard();
  markPane();
  markRecording();
  host.context.set("slides.notes", !root.classList.contains("notes-off"));
}

/**
 * Follow the selection and the toggles' state; answer the handlers of the ribbon's commands.
 * `presenter` opens the presenter window, `runAll` runs every cell of the deck, `restartAndRunAll`
 * restarts the kernel and then runs them, `clearAll` clears every cell's output.
 */
export function deckCommands({ presenter, runAll, restartAndRunAll, clearAll }) {
  document.addEventListener("skyde-selection", followSelection);
  host.context.on((key) => key === "view" && followSelection());
  followSelection();
  markToggles();
  const slide = () => app.cur();
  return {
    "slides.cut": cut,
    "slides.copy": copy,
    "slides.paste": pasteClip,
    "slides.duplicate-slide": () => dupAt(slide()),
    "slides.delete-slide": () => delAt(slide()),
    "slides.section": (control) => menuUnder(control, secItems(slide())),
    "slides.insert-text": () => insertKind("text"),
    "slides.insert-image": () => insertKind("image"),
    "slides.insert-cell": () => insertKind("cell"),
    "slides.insert-table": insertTable,
    "slides.insert-qr": (control) => menuUnder(control, qrItems()),
    "slides.shape": shapeMenu,
    "slides.insert-gauges": () => insertKind("gauges"),
    "slides.insert-gauges-overlay": insertOverlay,
    "slides.insert-media": () => insertKind("media"),
    "slides.web": addWeb,
    "slides.background": () => bgItem.run(),
    "slides.template": chooseTemplate,
    "slides.customize-theme": enterTemplateEdit,
    "slides.edit-template": toggleTemplateEdit,
    "slides.rebuild-template": rebuildTemplate,
    "slides.appear": (control) => menuUnder(control, appearItems()),
    ...Object.fromEntries(
      TRANSITIONS.map((name) => [`slides.transition-${name}`, () => setTransition(name, false)]),
    ),
    "slides.transition-all": () => setTransition(currentSlide().meta.transition || "morph", true),
    "slides.morph-from": (control) => menuUnder(control, morphItems()),
    "slides.prepare": openPrepare,
    "slides.presenter": presenter,
    "slides.share": (control) => menuUnder(control, shareItems()),
    "slides.record": () => toggleRecord(app),
    "slides.magnify": () => zoomToggle(null),
    "slides.export": () => host.backstage.open("export"),
    "slides.run-all": runAll,
    "slides.restart-run-all": restartAndRunAll,
    "slides.clear-all": clearAll,
    "slides.find": () => host.editor.find() || findOpen(false),
    "slides.replace": () => host.editor.find() || findOpen(true),
    "slides.comments": () => host.panels.open("comments"),
    "slides.a11y": () => host.panels.open("a11y"),
    "slides.notes": toggleNotes,
    "slides.pasteboard": pbToggle,
    "slides.format-pane": () => setFormatPane(!formatPaneOpen()),
    "slides.rulers": () => canvasToggle("rulers"),
    "slides.rays": () => canvasToggle("rays"),
    "slides.grid": () => canvasToggle("grid"),
    "slides.snap": () => canvasToggle("snap"),
    "slides.duplicate-item": duplicateSelection,
    "slides.delete-item": deleteSelection,
    "slides.run-cell": () => app.runCell(selectedCell()),
    "slides.clear-cell": () => app.clearCell(selectedCell()),
    "slides.qr-style": () => import("./qrpanel.js").then((m) => m.qrPanel(app, sel[0])),
  };
}
