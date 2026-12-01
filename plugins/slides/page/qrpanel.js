// "QR style..." panel for a selected {qr} item: a live preview, module and eye swatches, colours,
// logo, frame, "Use as deck default" and "Reset to theme". Opened lazily from menus.js (dynamic
// import); each change is one undo step via app.edit. The preview uses qrstyle.js render with a
// sample URL, never the real share link. Reads D.deckPath.
import { base64Of } from "./deckblob.js";
import { parse, itemId, parseAttrs, formatAttrs } from "./deck.js";
import { setAttrs, setSlideKeys } from "./edit.js";
import { D } from "./deckstate.js";
import { host } from "./host.js";
import { openColour } from "./format.js";
import { STYLES, EYES, eyePath, marks } from "./qr.js";
import { render, resolveStyle } from "./qrstyle.js";
// the {qr} attributes this panel controls; SAMPLE: placeholder address drawn in the preview
const KEYS = "style eye fg eye-color bg logo logo-size frame label margin".split(" "),
  SAMPLE = "https://192.168.1.20:8443/r#preview";
// a small inline <svg> for a swatch button: one path, filled with currentColor
const sv = (d, vb) => {
  const s = host.ui.svgEl("svg", { viewBox: vb });
  s.append(host.ui.svgEl("path", { d, fill: "currentColor", "fill-rule": "evenodd" }));
  return s;
};
// a labelled row of the panel body
const qpRow = (parent, label) => {
  const r = host.ui.el("div", "qp-row", null, parent);
  host.ui.el("span", "", label, r);
  return r;
};
// a row of icon buttons, one per value of the attribute `key`; `icon(v)` draws a button
function swatchRow(body, set, label, key, list, icon) {
  const r = qpRow(body, label);
  for (const v of list) {
    const b = host.ui.el("button", "qp-sw", null, r);
    b.dataset.v = v;
    b.title = v;
    b.append(icon(v));
    b.onclick = () => set({ [key]: v });
  }
}
// a button opening the editor's colour panel (theme grid, standard colours, picker, Gradient tab
// for the module colour) for attribute `key`
function colourButton(body, set, label, key) {
  const b = host.ui.el("button", "qp-col", null, qpRow(body, label));
  b.dataset.k = key;
  b.type = "button";
  b.onclick = () =>
    openColour(b, (v) => set({ [key]: v || null }), { gradient: key === "fg", auto: "Theme" });
  return b;
}
// the Logo row (none / deck / uploaded file) and the logo size slider; returns the two controls
function logoControls(body, set, app) {
  const lg = qpRow(body, "Logo"),
    select = host.ui.el("select", "", null, lg);
  for (const v of ["none", "deck"]) select.add(new Option(v === "deck" ? "Deck logo" : "None", v));
  select.add(new Option("File", "file"));
  const file = host.ui.el("input", "", null, lg);
  file.type = "file";
  file.accept = "image/*";
  file.hidden = true;
  select.onchange = () =>
    select.value === "file"
      ? file.click()
      : set({ logo: select.value === "none" ? null : select.value });
  file.onchange = async () => {
    const f = file.files[0];
    if (!f) return;
    try {
      const b = await host.api("asset", {
        path: D.deckPath,
        name: f.name,
        bytes: await base64Of(f),
      });
      set({ logo: b.path });
    } catch (e) {
      app.toast(e.message || "Upload failed");
    }
  };
  const size = host.ui.el("input", "", null, qpRow(body, "Logo size"));
  size.type = "range";
  size.min = 10;
  size.max = 18;
  size.onchange = () => set({ "logo-size": size.value });
  return { select, size };
}
// the Frame, Label and Margin rows; returns the three controls
function frameControls(body, set) {
  const frame = host.ui.el("select", "", null, qpRow(body, "Frame"));
  for (const v of ["none", "box", "label"]) frame.add(new Option(v, v));
  frame.onchange = () => set({ frame: frame.value === "none" ? null : frame.value });
  const label = host.ui.el("input", "", null, qpRow(body, "Label"));
  label.placeholder = "Scan to follow";
  label.onchange = () => set({ label: label.value.trim() || null });
  const margin = host.ui.el("input", "", null, qpRow(body, "Margin"));
  margin.type = "number";
  margin.min = 2;
  margin.max = 8;
  margin.onchange = () => set({ margin: Math.max(2, +margin.value || 4) });
  return { frame, label, margin };
}
// the "Use as deck default" and "Reset to theme" buttons
function actionRow(body, { app, item, deck, set, draw }) {
  const acts = host.ui.el("div", "qp-row", null, body);
  host.ui.el("button", "", "Use as deck default", acts).onclick = () => {
    const o = Object.fromEntries(KEYS.map((k) => [k, item()[k]]).filter(([, v]) => v));
    app.edit((t) =>
      setSlideKeys(t, 0, { qr: formatAttrs({ ...parseAttrs(deck()), ...o }) || null }),
    );
    app.toast("Saved as the deck's QR default");
    draw();
  };
  host.ui.el("button", "", "Reset to theme", acts).onclick = () => {
    set(Object.fromEntries(KEYS.map((k) => [k, null])));
  };
}
/**
 * Open the panel for item `id` of the current slide. `app` is the editor's app (edit, text, cur,
 * toast).
 */
export function qrPanel(app, id) {
  const i = app.cur(),
    box = host.ui.el("div", "qrpanel"),
    item = () =>
      Object.values(parse(app.text()).slides[i].regions)
        .flat()
        .find((x) => x.type === "qr" && itemId(x) === id)?.opts || {};
  const head = host.ui.el("div", "qp-head", "QR style", box);
  host.ui.el("button", "", "×", head).onclick = () => box.close();
  const prev = host.ui.el("div", "pv-frame qp-prev", null, box),
    body = host.ui.el("div", "qp-body", null, box);
  const deck = () => parse(app.text()).meta.qr || "";
  const set = (kv) => {
    app.edit((t) => setAttrs(t, i, id, kv));
    draw();
  };
  const dots = [
    [0, 0],
    [2, 0],
    [1, 1],
    [0, 2],
    [2, 2],
  ];
  swatchRow(body, set, "Modules", "style", STYLES, (s) => sv(marks(dots, s), "0 0 3 3"));
  swatchRow(body, set, "Eyes", "eye", EYES, (e) => sv(eyePath(e, 0, 0), "0 0 7 7"));
  const ctl = {
    fg: colourButton(body, set, "Colour", "fg"),
    "eye-color": colourButton(body, set, "Eye colour", "eye-color"),
    bg: colourButton(body, set, "Background", "bg"),
  };
  const { select, size } = logoControls(body, set, app),
    { frame, label, margin } = frameControls(body, set);
  actionRow(body, { app, item, deck, set, draw });
  // repaint the preview and bring every control in line with the item's options
  function draw() {
    const o = item(),
      r = resolveStyle(prev, deck(), o);
    prev.replaceChildren();
    prev.append(
      render(
        SAMPLE,
        r,
        prev,
        o.for,
        o.logo && o.logo !== "none"
          ? document.querySelector(".slot[data-qr]")?.logoImage || null
          : null,
      ),
    );
    for (const b of box.querySelectorAll(".qp-sw"))
      b.setAttribute("aria-pressed", [r.style, r.eye].includes(b.dataset.v));
    for (const [k, c] of Object.entries(ctl)) {
      c.style.setProperty("--sw", o[k] || "");
      c.toggleAttribute("data-empty", !o[k]);
      c.title = o[k] || "theme";
    }
    select.value = !o.logo || o.logo === "none" ? "none" : o.logo === "deck" ? "deck" : "none";
    size.value = o["logo-size"] || 18;
    frame.value = o.frame || "none";
    label.value = o.label || "";
    margin.value = o.margin || 4;
  }
  host.ui.floatPanel(box);
  draw();
}
