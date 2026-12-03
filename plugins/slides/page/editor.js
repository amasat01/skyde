// Edit mode (the default): select / drag / resize / snap / nudge on the stage, inline text, insert,
// clipboard, key handling, wiring of the toolbar and slide panel. Every change is a text -> text
// function from edit.js handed to app.edit() (deckdoc.js edit); the slide is then rebuilt from the
// new source, so the DOM state kept here (selection `sel`, the drag in progress, the inline
// textarea `editArea`) is re-applied by restore() after each render. Items are addressed by key
// (deck.js itemId); rects are in percent of the stage. `app` is the hook object index.js passes
// to init(). The state, selection, gestures and clipboard live in editcore.js, which the feature
// modules import; this file wires those to the feature modules (it imports them, they never import
// it). Imported by index.js, keys.js and nav.js.
import { PX_PER_PCT_Y, boxParts, boxSlot, overlaySlot } from "./slides.js";
import { initCanvas } from "./canvas.js";
import { host } from "./host.js";
import * as E from "./edit.js";
import { GAUGES_OVERLAY, gaugesOf } from "./deck.js";
import { menuKey } from "./present.js";
import {
  appearItems,
  arrangeItems,
  cellStyleItems,
  group,
  setCellStyle,
  ungroup,
} from "./arrange.js";
import { findClose, findGo, findOpen, findReplace, findRun } from "./find.js";
import {
  apply,
  bgAll,
  bgKeys,
  colourKey,
  colourPanel,
  dragIn,
  fmtAlign,
  fmtApply,
  fmtOpacity,
  fmtPos,
  initPaneGrip,
  fmtBuild,
  fmtSync,
  formatPaneOpen,
  setFormatPane,
  gradientStops,
  hsv,
  mode,
  openPanel,
  paint,
  panel,
  picker,
  previewOpacity,
  showPos,
  stop,
  tab,
  target,
  hexToHsv,
  secItems,
  setGaugesLook,
} from "./format.js";
import { syncCustomize } from "./customize.js";
import { enterTemplateEdit, leaveTemplateEdit, syncTemplateEdit } from "./templateedit.js";
import { firstDeck } from "./deckdoc.js";
import { addImage, insert, uploadImage } from "./insert.js";
import { closeMenu, context, delAt, dupAt, layoutSub, menu, newAt } from "./menus.js";
import { a11y, cmAdd, cmLoad, cmOpen, cmShow, layouts, notes, outline, pins } from "./panes.js";
import { $, D, adopt, root, stage } from "./deckstate.js";
import {
  DEFAULT,
  INSERT_CONTENT,
  SHAPES,
  rectOf,
  app,
  attach,
  bgItem,
  cancelConnector,
  clipboard,
  connecting,
  cropKey,
  dbl,
  deleteSelection,
  copy,
  done,
  down,
  duplicateSelection,
  editing,
  folded,
  forgetStaleState,
  leaveCrop,
  move,
  initPasteboard,
  pbSync,
  pbToggle,
  point,
  round1,
  rect,
  sel,
  select,
  setRects,
  startConnector,
  editArea,
  ui,
  pointerUp,
  cancel,
  drag,
  boxUnder,
  isTemplatePiece,
  tplLayout,
  keyOf,
  union,
  frame,
} from "./editcore.js";

// where Escape belongs to the field: it must not close the format pane
const FIELDS = "input, select, textarea, .cm-editor, dialog";
/** Returns true when the key was consumed. */
export function editorKey(e) {
  if (!editing()) return false;
  if (!$("menu").hidden) {
    // Up / Down / Home / End / Esc in the open menu; Right opens a submenu, Left closes it
    const f = /** @type {HTMLElement | null} */ (document.activeElement),
      sub =
        f?.nextElementSibling?.classList.contains("sub") &&
        /** @type {HTMLElement} */ (f.nextElementSibling),
      submenu = /** @type {HTMLElement | null} */ (f?.closest?.(".sub"));
    if (e.key === "ArrowRight" && sub) {
      sub.hidden = false;
      sub.querySelector("button:not(:disabled)")?.focus();
      e.preventDefault();
      return true;
    }
    if (e.key === "ArrowLeft" && submenu) {
      submenu.hidden = true;
      /** @type {HTMLElement} */ (submenu.previousElementSibling).focus();
      e.preventDefault();
      return true;
    }
    if (menuKey(e, $("menu"), closeMenu)) return true;
  }
  if ((e.metaKey || e.ctrlKey) && e.code === "KeyF") {
    e.preventDefault();
    // a file tab has its own panel, the Deck the #find bar
    if (!host.editor.find()) findOpen(e.altKey);
    return true;
  }
  if (e.target.matches?.("#find input") && (e.key === "Escape" || e.key === "Enter")) {
    e.preventDefault();
    if (e.key === "Escape") findClose();
    else if (e.target.id === "find-r") findReplace(false);
    else findGo(e.shiftKey ? -1 : 1);
    return true;
  }
  if (!$("fmt-panel").hidden && colourKey(e)) return true;
  if (e.target === editArea) {
    const f =
      (e.metaKey || e.ctrlKey) && { b: "bold", i: "italic", u: "underline" }[e.key.toLowerCase()];
    if (f) {
      e.preventDefault();
      fmtApply(f);
      return true;
    }
    if (e.key !== "Escape" && (e.key !== "Enter" || e.shiftKey)) return false;
    e.preventDefault();
    if (e.key === "Escape" && editArea.kind === "box") cancel();
    else done();
    return true;
  }
  if (/** @type {Element} */ (e.target).closest?.(".cm-editor, input, select, textarea, dialog"))
    return false;
  const mod = e.metaKey || e.ctrlKey,
    c = e.key.toLowerCase();
  if (connecting && e.key === "Escape") {
    cancelConnector();
    return true;
  }
  if (e.shiftKey && !mod && !e.altKey && c === "p") {
    e.preventDefault();
    pbToggle();
    return true;
  }
  if (mod && c === "z") {
    e.preventDefault();
    e.shiftKey ? app.redo() : app.undo();
    return true;
  }
  if (mod && !e.altKey && sel.length && (c === "d" || c === "g")) {
    e.preventDefault();
    if (c === "d") duplicateSelection();
    else if (e.shiftKey) ungroup();
    else if (sel.length > 1) group();
    return true;
  }
  if (e.key === "Escape" && tplLayout()) {
    leaveTemplateEdit();
    return true;
  }
  if (
    e.key === "Escape" &&
    !sel.length &&
    formatPaneOpen() &&
    !(/** @type {Element} */ (e.target).closest?.(FIELDS))
  ) {
    setFormatPane(false);
    return true;
  }
  if (!sel.length || mod || e.altKey) return false;
  if (cropKey && (e.key === "Escape" || e.key === "Enter")) {
    leaveCrop();
    select(sel);
  } else if (e.key === "Escape") select(null);
  else if (e.key === "Delete" || e.key === "Backspace") deleteSelection();
  else {
    const d = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[
      e.key
    ];
    if (!d) return false;
    const step = e.shiftKey ? 1 : 0.1;
    setRects(
      sel.map((k) => {
        const r = rectOf(k);
        return [
          k,
          {
            x: round1(r.x + d[0] * step),
            y: round1(r.y + d[1] * step),
            w: round1(r.w),
            h: round1(r.h),
          },
        ];
      }),
      `nudge:${app.cur()}:${sel}`,
    );
  }
  e.preventDefault();
  return true;
}

// where a layout box lies on the stage, as a rect in percent
const boxRect = (unit) => union(boxParts(unit).map(rect));
// Lay a slot over each layout box of the slide on the stage (what slides.js marks `data-box`),
// after the previous ones: the editor selects, moves and resizes them as it does blocks. They
// come first in the slide, the title's after the body's, so items and the title lie over them.
function drawBoxSlots() {
  const slide = stage.querySelector(".slide");
  if (!slide) return;
  slide.querySelectorAll(":scope > .lbox").forEach((s) => s.remove());
  const inMode = !!tplLayout();
  for (const unit of [...slide.querySelectorAll("[data-box]")].reverse()) {
    // a template piece is locked outside Edit template, like a slide master
    if (isTemplatePiece(unit) && !inMode) {
      unit.title = "Part of the template: double-click to edit";
      continue;
    }
    unit.removeAttribute("title");
    const r = boxRect(unit),
      s = boxSlot(unit.dataset.box);
    if (r.w <= 0 || r.h <= 0) continue;
    frame(s, r);
    slide.prepend(s);
  }
}
// The slot over the deck's gauges overlay, at the rectangle of the `gauges:` key; not drawn while a
// template is edited (the overlay belongs to the deck, not to a layout)
function drawOverlaySlot() {
  const slide = stage.querySelector(".slide"),
    { rect: r } = gaugesOf(app.deck().meta.gauges);
  if (!slide || !r || tplLayout()) return;
  const s = overlaySlot();
  frame(s, r);
  slide.append(s);
}
// right-click on a layout box: its own menu
function boxMenu(e) {
  const slot = e.target.closest(".slot")?.matches(".lbox")
    ? e.target.closest(".slot")
    : !e.target.closest(".slot") && boxUnder(e.target);
  if (!slot || !editing() || editArea) return;
  e.preventDefault();
  e.stopImmediatePropagation(); // the item menu of menus.js is not for boxes
  if (!sel.includes(keyOf(slot))) select(keyOf(slot));
  if (slot.item.type === "overlay") {
    menu([{ label: "Remove the gauges overlay", run: deleteSelection }], e.clientX, e.clientY);
    $("menu").dataset.for = "";
    return;
  }
  const role = slot.item.role,
    cur = app.cur(),
    slide = app.deck().slides[cur],
    layout = tplLayout();
  menu(
    [
      ...(layout ? [{ label: "Copy", run: copy }] : []),
      {
        label: layout ? "Reset to template" : "Reset to layout",
        off: !(layout ? slide.template[role] : slide.boxes[role]),
        run: () =>
          app.edit((t) =>
            layout ? E.setTemplate(t, layout, role, null) : E.setBox(t, cur, role, null),
          ),
      },
    ],
    e.clientX,
    e.clientY,
  );
  $("menu").dataset.for = "";
}

/**
 * After every render of the stage: restore the selection, refresh the panel, layout and output
 * pickers.
 */
export function restore() {
  if (!app.deck()) return;
  forgetStaleState();
  pbSync();
  drawBoxSlots();
  drawOverlaySlot();
  syncTemplateEdit();
  select(sel);
  layouts();
  if (host.panels.shown("slides")) panel();
  if (host.panels.shown("outline")) outline();
  fmtBuild();
  if (!$("find").hidden) findRun(true);
  if (host.panels.shown("a11y")) a11y();
  pins();
  if (host.panels.shown("comments")) cmShow();
  for (const s of stage.querySelectorAll(".slot"))
    // a grip tab needs 20 px above the box
    if (s.querySelector(":scope > .grip")) s.classList.toggle("low", rect(s).y * PX_PER_PCT_Y < 22);
  $("lay").value = app.deck().slides[app.cur()]?.layout;
  notes();
  $("pick").replaceChildren(
    new Option("Output", ""),
    ...app
      .deck()
      .cells.map((c) => c.id)
      .filter((v, i, a) => a.indexOf(v) === i)
      .map((id) => new Option(id)),
  );
}
// Format-bar buttons that do one fixed thing. The keys are the button ids in index.html (the #fmt
// region: <div id="fmt" ...>); the other buttons are keyed by data-m / data-a / data-t / data-tx /
// data-c / data-f.
const BAR_ACTIONS = {
  "gr-a": (b) => selectGradientStop(b),
  "gr-b": (b) => selectGradientStop(b),
  "gr-ok": () =>
    apply(`linear-gradient(${gradientStops.ang}deg, ${gradientStops.a[0]}, ${gradientStops.b[0]})`),
  "fmt-bg": () => openPanel("bg"),
  "bg-pick": () => $("bg-file").click(),
  "bg-all": () => bgAll(),
  "bg-reset": () => apply(""),
  "fmt-color": () => openPanel("color"),
  "fmt-fill": () => openPanel("fill"),
  "fmt-line": () => openPanel("stroke"),
  // Automatic: no colour for text/background, no fill/outline for shapes
  "fmt-auto": () => apply(/^(color|bg)$/.test(target) ? "" : "none"),
  "fmt-more": () => picker(true),
  "pk-ok": () => pickerOk(),
  "pk-cancel": () => colourPanel(false),
  "pk-eye": () => pickWithEyeDropper(),
};
// the gradient's two stops are buttons gr-a and gr-b: choose which one the next colour edits
function selectGradientStop(b) {
  gradientStops.at = b.id.slice(3);
  tab("grad");
}
// the picker's OK: a gradient stop takes the colour, otherwise it is applied to the target
function pickerOk() {
  if (mode === "grad") {
    stop($("pk-hex").value, $("pk-hex").value);
    picker(false);
  } else apply($("pk-hex").value);
}
function pickWithEyeDropper() {
  new EyeDropper().open().then(
    (r) => paint(hexToHsv(r.sRGBHex)),
    () => {},
  );
}
// the Arrange / Appear / Cell-style buttons toggle the one floating menu (data-m names which)
function toggleBarMenu(b) {
  const r = b.getBoundingClientRect(),
    isOpen = !$("menu").hidden && $("menu").dataset.for === b.dataset.m;
  if (isOpen) return closeMenu();
  menu(
    { arr: arrangeItems, app: appearItems, cell: cellStyleItems }[b.dataset.m](),
    r.left,
    r.bottom + 4,
  );
  $("menu").dataset.for = b.dataset.m;
}
// the single click handler of the format bar: dispatch on the clicked button's data attributes,
// then its id
function formatBarClick(e) {
  const b = /** @type {Element} */ (e.target).closest("button");
  if (!b) return;
  if (b.dataset.m) return toggleBarMenu(b);
  if (b.dataset.a) return fmtAlign(b.dataset.a, b.dataset.v);
  if (b.dataset.t) return tab(b.dataset.t);
  const action = BAR_ACTIONS[b.id];
  if (action) return action(b);
  if (b.dataset.tx)
    return bgKeys({
      text: app.deck().slides[app.cur()].meta.text === b.dataset.tx ? null : b.dataset.tx,
    });
  if (b.dataset.c) {
    // a colour swatch: becomes the active gradient stop, or is applied
    if (mode === "grad") stop(b.dataset.c, b.dataset.s);
    else apply(b.dataset.c);
    return;
  }
  if (b.dataset.f?.startsWith("size")) {
    // size+ / size-: one point step of the displayed size (the stored value is doubled: half-point
    // units)
    const step = b.dataset.f === "size+" ? 1 : -1;
    return fmtApply(
      "size",
      String(Math.max(2, (parseFloat($("fmt-size").value) || 22) + step) * 2),
    );
  }
  if (b.dataset.f) fmtApply(b.dataset.f);
}

/**
 * The Insert tab's Shape command: the shape kinds, the connector tool and the icon picker as one
 * floating menu under `control`, the ribbon button pressed.
 */
export function shapeMenu(control) {
  const r = control.getBoundingClientRect();
  menu(
    [
      ...SHAPES.map(([label, a]) => ({
        label,
        run: () =>
          insert(
            "shape",
            "",
            /^(line|arrow)$/.test(a)
              ? { x: 35, y: 50, w: 25, h: 0 }
              : { x: 35, y: 35, w: 20, h: 20 },
            `kind=${a}`,
          ),
      })),
      {
        label: "Connector (click two items)",
        run: () => {
          startConnector();
        },
      },
      "-",
      {
        label: "Icon\u2026",
        run: () =>
          host.ui.picker(control, (name) =>
            insert("icon", "", { x: 46, y: 40, w: 8, h: 14.2 }, `name=${name}`),
          ),
      },
    ],
    r.left,
    r.bottom + 4,
  );
  $("menu").dataset.for = "";
}

// Right-click on a thumbnail or section header: slide commands (new, duplicate, delete, move,
// sections, background, layout) for that slide.
function thumbMenu(e) {
  const th = /** @type {Element} */ (e.target).closest(".th, .sec");
  if (!th) return;
  e.preventDefault();
  const i = +th.dataset.i,
    n = app.count(),
    mv = (j) => app.edit((t) => E.moveSlide(t, i, j), true, j);
  if (i !== app.cur()) app.show(i);
  menu(
    [
      { label: "New slide after", run: () => newAt(i, "default") },
      { label: "Duplicate", run: () => dupAt(i) },
      { label: "Delete", run: () => delAt(i), off: n < 2 },
      { label: "Move up", run: () => mv(i - 1), off: i === 0 },
      { label: "Move down", run: () => mv(i + 1), off: i === n - 1 },
      "-",
      ...secItems(i),
      "-",
      bgItem,
      { label: "Layout", sub: layoutSub(i) },
    ],
    e.clientX,
    e.clientY,
  );
}

// pointer gestures, clipboard, image drop, the insert buttons and the output picker.
function wireStage() {
  document.addEventListener("pointerdown", down, true);
  document.addEventListener("pointermove", move);
  document.addEventListener("pointerup", pointerUp);
  stage.addEventListener("dblclick", dbl);
  stage.addEventListener("dragover", (e) => e.preventDefault());
  stage.addEventListener("drop", (e) => {
    e.preventDefault();
    addImage(e.dataTransfer.files[0], point(e));
  });
  for (const ev of ["copy", "cut", "paste"]) document.addEventListener(ev, clipboard);
  $("file-in").onchange = () => {
    addImage($("file-in").files[0]);
    $("file-in").value = "";
  };
  $("pick").onchange = () => {
    if ($("pick").value) insert("output", $("pick").value);
    $("pick").value = "";
  };
}

// the format bar: its clicks, the colour picker, the shape and background controls.
function wireFormatBar() {
  // the pane and its colour panel keep the focus where it is (a text box being edited), except
  // in fields
  for (const part of [$("fmt"), $("fmt-panel")]) {
    part.onmousedown = (e) => {
      if (!(/** @type {Element} */ (e.target).closest("select, input"))) e.preventDefault();
    };
    part.onclick = formatBarClick;
  }
  $("fmt-x").onclick = () => setFormatPane(false);
  initPaneGrip();
  initPasteboard();
  fmtSync();
  dragIn($("pk-sv"), (x, y) => paint([hsv[0], x, 1 - y]));
  dragIn($("pk-hue"), (x) => paint([Math.min(359.9, x * 360), hsv[1], hsv[2]]));
  $("pk-hex").oninput = () => {
    if (host.ui.colour.isHex6($("pk-hex").value)) paint(hexToHsv($("pk-hex").value), true);
  };
  $("pk-eye").hidden = !window.EyeDropper;
  $("fmt-w").onchange = () => fmtApply("width", $("fmt-w").value);
  $("fmt-op").onchange = () =>
    fmtOpacity($("fmt-op").value === "" ? 100 : Math.max(0, Math.min(100, +$("fmt-op").value)));
  $("fmt-op-range").oninput = () => previewOpacity(+$("fmt-op-range").value);
  $("fmt-op-range").onchange = () => fmtOpacity(+$("fmt-op-range").value);
  for (const k of ["x", "y", "w", "h", "r"])
    $(`fmt-pos-${k}`).onchange = () =>
      fmtPos(k, $(`fmt-pos-${k}`).value === "" ? NaN : +$(`fmt-pos-${k}`).value);
  document.addEventListener("skyde-drag", showPos);
  $("bg-path").onchange = () => bgKeys({ background: $("bg-path").value.trim() || null });
  $("bg-size").onchange = () =>
    bgKeys({ "background-size": $("bg-size").value === "cover" ? null : $("bg-size").value });
  const bgFile = async (f) => {
    const p = await uploadImage(f);
    if (p) bgKeys({ background: p });
  };
  $("bg-file").onchange = () => {
    bgFile($("bg-file").files[0]);
    $("bg-file").value = "";
  };
  $("fmt-panel").ondragover = (e) => e.preventDefault();
  $("fmt-panel").ondrop = (e) => {
    e.preventDefault();
    bgFile(e.dataTransfer.files[0]);
  };
  $("gr-ang").onchange = () => {
    gradientStops.ang = $("gr-ang").value;
    tab("grad");
  };
  $("fmt-size").onchange = () => {
    const v = parseFloat($("fmt-size").value);
    if (v >= 2) fmtApply("size", String(Math.round(v * 2)));
  };
  $("fmt-font").onchange = () => fmtApply("font", $("fmt-font").value);
  $("fmt-size-default").onclick = () => fmtApply("size", "");
  $("fmt-gauges-style").onchange = () => setGaugesLook({ style: $("fmt-gauges-style").value });
  $("fmt-gauges-size").onchange = () =>
    setGaugesLook({ size: Number.parseFloat($("fmt-gauges-size").value) || null });
  $("fmt-code-size").onchange = () =>
    setCellStyle({ "code-size": $("fmt-code-size").value || null });
}

// what the Comments panel opens on when it next draws: item `k`'s comments, its field focused
let commentsOn = {};

/** Open the Comments panel on item `k`'s comments, focusing the new-comment field when `focus`. */
function openComments(k, focus) {
  commentsOn = { k, focus };
  host.panels.open("comments");
}

/** Show the deck's panel element `id` in the host's `box` and fill it from the deck as it is. */
function fillPanel(box, id, draw) {
  adopt(box, id);
  if (app.deck()) draw(); // restore() fills the panels once the deck is loaded
}

/** The deck's side panels (manifest `panels`), drawn by the host each time one shows. */
/** The Insert tab's item commands: an item of `kind` on this slide; an image asks for its file. */
export function insertKind(kind) {
  if (kind === "image") $("file-in").click();
  else insert(kind, INSERT_CONTENT[kind] ?? "");
}

/**
 * Insert > Gauges overlay: write the deck's `gauges:` key with the default band and switch the
 * overlay on, then select it; when the deck has the key already, just select it.
 */
export function insertOverlay() {
  if (!gaugesOf(app.deck().meta.gauges).rect) {
    D.overlay = true;
    app.edit((t) => E.setGauges(t, { rect: DEFAULT.overlay }));
  }
  select(GAUGES_OVERLAY);
}

/** Show or hide the speaker notes pane (the context key `slides.notes` marks its toggle). */
export function toggleNotes() {
  host.context.set("slides.notes", root.classList.toggle("notes-off") === false);
}

export const sidePanels = {
  slides: (box) => fillPanel(box, "thumbs", panel),
  outline: (box) => fillPanel(box, "outline", outline),
  comments: (box) =>
    fillPanel(box, "comments", () => {
      cmOpen(commentsOn.k, commentsOn.focus);
      commentsOn = {};
    }),
  a11y: (box) => fillPanel(box, "a11y", a11y),
};

// slide-level commands: context menus, layout, duplicate/delete, find, accessibility and comments
// panels.
function wireSlideCommands() {
  const cur = () => app.cur();
  // a picture that finishes loading changes the size of the box it is in
  stage.addEventListener(
    "load",
    () => {
      if (!drag && !editArea) {
        drawBoxSlots();
        select(sel);
      }
    },
    true,
  );
  stage.addEventListener("contextmenu", boxMenu);
  stage.addEventListener("contextmenu", context);
  $("new").onchange = () => {
    const l = $("new").value;
    $("new").value = "";
    if (l) newAt(cur(), l);
  };
  $("lay").onchange = () => app.edit((t) => E.setLayout(t, cur(), $("lay").value));
  const findInput = $("find-q");
  findInput.oninput = () => findRun();
  $("find-prev").onclick = () => findGo(-1);
  $("find-next").onclick = () => findGo(1);
  $("find-one").onclick = () => findReplace(false);
  $("find-all").onclick = () => findReplace(true);
  $("find-x").onclick = findClose;
  $("cm-new").onchange = () => {
    const k = sel[0] || $("cm-new").dataset.k,
      t = $("cm-new").value;
    if (!k) return app.toast("Select an item to comment on");
    if (t.trim()) cmAdd(k, t);
    $("cm-new").value = "";
  };
  // the comments belong to the deck, so they are read once its path is known
  firstDeck.then(cmLoad).then(pins);
  $("thumbs").oncontextmenu = thumbMenu;
  document.addEventListener(
    "pointerdown",
    (e) => {
      if (!(/** @type {Element} */ (e.target).closest("#menu, #fmt [data-m]"))) closeMenu();
    },
    true,
  );
  $("menu").onmousedown = (e) => e.preventDefault();
}

// speaker notes and the thumbnail panel (select, fold sections, drag to reorder).
function wireSlidePanel() {
  let dragFrom = -1; // slide index being dragged in the panel
  const cur = () => app.cur();
  const nt = $("notes-ed");
  nt.oninput = notes;
  nt.onchange = () => app.edit((t) => E.setNotes(t, cur(), nt.value));
  const box = $("thumbs"),
    idx = (e) => /** @type {Element} */ (e.target).closest(".th")?.dataset.i;
  box.onclick = (e) => {
    const h = /** @type {Element} */ (e.target).closest(".sec");
    if (h) {
      folded.has(h.dataset.n) ? folded.delete(h.dataset.n) : folded.add(h.dataset.n);
      return panel();
    }
    const i = idx(e);
    if (i !== undefined) app.show(+i);
  };
  box.ondragstart = (e) => {
    dragFrom = +idx(e);
    e.dataTransfer.setData("text/plain", String(dragFrom));
  };
  box.ondragover = (e) => e.preventDefault();
  box.ondrop = (e) => {
    e.preventDefault();
    const to = idx(e);
    if (to !== undefined && +to !== dragFrom)
      app.edit((t) => E.moveSlide(t, dragFrom, +to), true, +to);
  };
}

/**
 * Wire the stage, the insert group and the panel. app: {deck, text, cur, count, codes, show,
 * edit, undo, redo, toast, confirm}.
 */
export function init(a, stageEl) {
  // Steps: stage gestures; format bar; slide commands and side panels; notes and thumbnails.
  // Each step below is a function above this one.
  attach(a, stageEl);
  Object.assign(ui, {
    syncFormat: () => {
      fmtSync();
      syncCustomize();
    },
    openPanel,
    editTemplatePiece: (role) => {
      enterTemplateEdit();
      select("box:" + role);
    },
    addImage,
    insert,
    closeMenu,
    openComments,
  });
  root.classList.add("editing");
  initCanvas();
  wireStage();
  wireFormatBar();
  wireSlideCommands();
  wireSlidePanel();
}
