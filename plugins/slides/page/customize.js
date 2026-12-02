// The "Theme" section of the format pane (Design > Customize): the deck's own overrides of its
// template, kept in the deck's `theme:` front matter key (theme.js parseCustom / customText). Every
// control is one undo step through app.edit; the colours use the format pane's colour panel.
// Imported by editor.js (syncCustomize, once the pane exists) and deckribbon.js (the command).
import { host } from "./host.js";
import { $ } from "./deckstate.js";
import { app } from "./editcore.js";
import { setSlideKeys } from "./edit.js";
import { fmtBuild, openColour } from "./format.js";
import { customText, getTemplate, parseCustom } from "./theme.js";

/** The colour members: [member, label, the token its colour shows when the deck sets none]. */
const COLOURS = [
  ["brand", "Brand colour", "--dk2"],
  ["accent", "Accent colour", "--accent1"],
  ["background", "Background", "--bg"],
  ["text", "Text", "--fg"],
  ["code_bg", "Code background", "--code-bg"],
];
/** The font members: [member, label, the template token that names its font]. */
const FONTS = [
  ["heading_font", "Heading font", "--font-head"],
  ["body_font", "Body font", "--font-body"],
];
const LOGO = { min: 10, max: 200, step: 5, whole: 100 };
const NO_TEMPLATE =
  "Choose a template (Design > Template) first: these settings change a template.";

/** The deck's overrides now, by member. */
const current = () => parseCustom(app.deck().meta.theme).members;

/**
 * Set member `name` to `value` (null or "" removes it: the template's value shows again) in the
 * deck's `theme:` key, one undo step. `merge` joins a run of edits (a slider drag) into one step.
 */
function setMember(name, value, merge = null) {
  const members = { ...current() };
  if (value === null || value === "") delete members[name];
  else members[name] = value;
  app.edit((t) => setSlideKeys(t, 0, { theme: customText(members) }), null, undefined, merge);
}

/** The colour `value` the colour panel gave (a #rrggbb, or a theme colour as var()) as #rrggbb. */
const hexOf = (value) =>
  host.ui.colour.isHex6(value) ? value : host.theme.resolve(value, $("stage"));

/** One row of the section: its label and the controls `build` gives it. */
function row(label, ...controls) {
  const r = Object.assign(document.createElement("div"), { className: "cu-row" }),
    l = Object.assign(document.createElement("span"), { textContent: label });
  r.append(l, ...controls);
  return r;
}

const button = (text, title, onclick) =>
  Object.assign(document.createElement("button"), {
    type: "button",
    textContent: text,
    title,
    onclick,
  });

function colourRow([name, label, token]) {
  const swatch = button("", `${label}: pick a colour`, () =>
    openColour(swatch, (v) => setMember(name, v && hexOf(v)), { auto: "Template" }),
  );
  swatch.className = "cu-swatch";
  swatch.dataset.member = name;
  const reset = button("Template", `Use the template's ${label.toLowerCase()}`, () =>
    setMember(name, null),
  );
  reset.dataset.reset = name;
  return row(label, swatch, reset);
}

function fontRow([name, label]) {
  const select = document.createElement("select");
  select.dataset.member = name;
  select.title = label;
  select.onchange = () => setMember(name, select.value);
  return row(label, select);
}

function logoRow() {
  const range = Object.assign(document.createElement("input"), {
      type: "range",
      min: LOGO.min,
      max: LOGO.max,
      step: LOGO.step,
      title: "Logo size (% of the template's)",
    }),
    shown = document.createElement("output");
  range.dataset.member = "logo_size";
  // dragging is one undo step; the number follows the thumb
  range.oninput = () => {
    shown.textContent = `${range.value} %`;
    setMember("logo_size", range.value === String(LOGO.whole) ? null : range.value, "theme-logo");
  };
  return row("Logo size", range, shown);
}

/** Fill `select` with "Template", the template's font for `token` and the pane's fonts. */
function fillFonts(select, token) {
  const own = getTemplate()?.tokens[token],
    offered = [...$("fmt-font").options]
      .map((o) => o.value)
      .filter((v) => v && !v.startsWith("var("));
  const names = [...new Set([own, ...offered].filter(Boolean))];
  // rebuilt only when the list changes: replacing the options would close an open list
  if (select.dataset.names === names.join("|")) return;
  select.dataset.names = names.join("|");
  select.replaceChildren(
    new Option("Template", ""),
    ...names.map((f) => Object.assign(new Option(f, f), { style: `font-family: "${f}"` })),
  );
}

/** Build the section's controls once, into its (empty) container. */
function build(section) {
  const note = Object.assign(document.createElement("p"), { className: "cu-note" }),
    body = Object.assign(document.createElement("div"), { className: "cu-body" }),
    reset = button("Reset to template", "Remove every override of the template", () =>
      app.edit((t) => setSlideKeys(t, 0, { theme: null })),
    );
  note.textContent = NO_TEMPLATE;
  body.append(...COLOURS.map(colourRow), ...FONTS.map(fontRow), logoRow(), reset);
  section.append(note, body);
}

/**
 * Show the deck's overrides in the section's controls: the colours as they are on the stage, the
 * fonts and logo size as the key sets them, "Template" where it sets none. Called with every
 * refresh of the format pane.
 */
export function syncCustomize() {
  const section = $("fmt-custom");
  if (section.hidden) return;
  if (!section.firstChild) build(section);
  const members = current(),
    has = !!getTemplate();
  section.querySelector(".cu-note").hidden = has;
  section.querySelector(".cu-body").hidden = !has;
  fmtBuild();
  for (const [name, , token] of COLOURS) {
    // a token the template leaves out has no colour to show
    const given = getComputedStyle($("stage")).getPropertyValue(token).trim(),
      hex = given ? host.theme.resolve(`var(${token})`, $("stage")) : "";
    section.querySelector(`.cu-swatch[data-member=${name}]`).style.background = hex;
    /** @type {HTMLButtonElement} */ (section.querySelector(`[data-reset=${name}]`)).disabled =
      !members[name];
  }
  for (const [name, , token] of FONTS) {
    const select = /** @type {HTMLSelectElement} */ (
      section.querySelector(`select[data-member=${name}]`)
    );
    fillFonts(select, token);
    select.value = members[name] ?? "";
  }
  const size = /** @type {HTMLInputElement} */ (
    section.querySelector("input[data-member=logo_size]")
  );
  size.value = members.logo_size ?? String(LOGO.whole);
  size.nextElementSibling.textContent = `${size.value} %`;
}
