// A small grid editor for one Markdown table (Edit mode, double-click on a table). Opened by
// editor.js as a floating panel (popover.js); apply(rows, align) writes the result back through the
// app's edit path (one undo step). No S state.
import { host } from "./host.js";
// column alignment cycles default -> left -> center -> right; MARK is the glyph on the header
// button
const NEXT = { "": "left", left: "center", center: "right", right: "" },
  MARK = { "": "≡", left: "⇤", center: "↔", right: "⇥" };
// a plain button of the grid
const tgButton = (props) => host.ui.h("button", { type: "button", ...props });
// the header row: one button per column cycling its alignment; `edit(change)` returns a click
// handler that runs `change` and redraws
const alignRow = (align, edit) =>
  host.ui.h(
    "tr",
    {},
    host.ui.h("th"),
    ...align.map((a, c) =>
      host.ui.h(
        "th",
        {},
        tgButton({
          textContent: MARK[a],
          title: `Align: ${a || "default"}`,
          onclick: edit(() => (align[c] = NEXT[a])),
        }),
      ),
    ),
  );
// the footer row: one button per column removing it (disabled for the last column)
const removeColumnRow = (rows, align, edit) =>
  host.ui.h(
    "tr",
    {},
    host.ui.h("th"),
    ...align.map((_, c) =>
      host.ui.h(
        "th",
        {},
        tgButton({
          textContent: "−",
          title: "Remove column",
          disabled: align.length < 2,
          onclick: edit(() => {
            align.splice(c, 1);
            rows.forEach((r) => r.splice(c, 1));
          }),
        }),
      ),
    ),
  );
// one table row: its remove button (disabled for the last row) and one text box per cell
const bodyRow = (rows, i, edit) =>
  host.ui.h(
    "tr",
    {},
    host.ui.h(
      "th",
      {},
      tgButton({
        textContent: "−",
        title: "Remove row",
        disabled: rows.length < 2,
        onclick: edit(() => rows.splice(i, 1)),
      }),
    ),
    ...rows[i].map((v, c) =>
      host.ui.h(
        "td",
        {},
        host.ui.h("input", {
          value: v,
          dataset: { r: i, c },
          ariaLabel: `Row ${i + 1}, column ${c + 1}`,
        }),
      ),
    ),
  );
// the bottom bar: add row / column, Cancel and Apply
const actionBar = (rows, align, edit, done) => [
  tgButton({ textContent: "+ Row", onclick: edit(() => rows.push(align.map(() => ""))) }),
  tgButton({
    textContent: "+ Column",
    onclick: edit(() => {
      align.push("");
      rows.forEach((r) => r.push(""));
    }),
  }),
  host.ui.h("span", { className: "tg-sp" }),
  tgButton({ textContent: "Cancel", onclick: () => done(false) }),
  tgButton({ className: "tg-ok", textContent: "Apply", onclick: () => done(true) }),
];
/**
 * Open the table grid editor near the point `at` {x, y}.
 * @param {{rows: string[][], align: string[]}} table cells by row, and per-column alignment ("",
 * left, center, right); copied, never mutated @param {(rows: string[][], align: string[]) => void}
 * apply called with the edited table when the user presses Apply
 */
export function tableGrid({ rows, align }, at, apply) {
  rows = rows.map((r) => [...r]);
  align = [...align];
  const box = host.ui.h("div", { id: "tblgrid", role: "dialog", ariaLabel: "Table" }),
    grid = host.ui.h("table"),
    bar = host.ui.h("div", { className: "tg-bar" });
  // copy the text boxes back into `rows` before any structural change redraws the grid, so typing
  // is never lost
  const keep = () => {
    for (const [r, c, v] of [...grid.querySelectorAll("input")].map((i) => [
      +i.dataset.r,
      +i.dataset.c,
      i.value,
    ]))
      rows[r][c] = v;
  };
  // a click handler that keeps the typed text, applies `change` to rows/align and redraws
  const edit = (change) => () => {
    keep();
    change();
    draw();
  };
  const draw = () =>
    grid.replaceChildren(
      alignRow(align, edit),
      ...rows.map((_, i) => bodyRow(rows, i, edit)),
      removeColumnRow(rows, align, edit),
    );
  const done = (ok) => {
    if (ok) {
      keep();
      apply(rows, align);
    }
    box.remove();
  };
  bar.append(...actionBar(rows, align, edit, done));
  box.append(grid, bar);
  // Enter in a cell applies the grid, as the Apply button does
  const keys = (e) => {
    if (e.key !== "Enter" || !(e.target instanceof HTMLInputElement)) return false;
    done(true);
    return true;
  };
  host.ui.floatPanel(box, { at, w: 480, h: 320, close: () => done(false), keys });
  draw();
  box.querySelector("input").focus();
}
// the size picker offers up to this many rows and columns
const PICK_ROWS = 6,
  PICK_COLS = 8;
/**
 * Open a size picker near the point `at` {x, y}: a grid of squares where the one pointed at (or
 * focused) names the table's size. `pick(rows, columns)` is called with the clicked size.
 */
export function tableSizePicker(at, pick) {
  const box = host.ui.h("div", { id: "tblsize", role: "dialog", ariaLabel: "Table size" }),
    label = host.ui.h("div", { className: "ts-label", textContent: "Pick a size" }),
    grid = host.ui.h("div", { className: "ts-grid" });
  // paint the squares up to (r, c) and say the size
  const light = (r, c) => {
    for (const q of grid.children) q.classList.toggle("on", +q.dataset.r <= r && +q.dataset.c <= c);
    label.textContent = `${r + 1} rows × ${c + 1} columns`;
  };
  for (let r = 0; r < PICK_ROWS; r++)
    for (let c = 0; c < PICK_COLS; c++)
      grid.append(
        tgButton({
          className: "ts-cell",
          dataset: { r, c },
          ariaLabel: `${r + 1} rows by ${c + 1} columns`,
          onpointerenter: () => light(r, c),
          onfocus: () => light(r, c),
          onclick: () => {
            box.close();
            pick(r + 1, c + 1);
          },
        }),
      );
  box.append(grid, label);
  host.ui.floatPanel(box, { at, w: 240, h: 200, outside: true });
}
