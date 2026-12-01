// The slides Open page: the decks the slides service lists (the open one marked), New deck, and
// the deck's file name that opens the page. Opening another deck is the host's (host.workspace
// .open); the deck reloads in place when the host announces a change of the open folder (the page
// keeps its kernel and connection). A workspace shows its own folder's decks in the Explorer, so
// the list is for a plain start: the decks of the open deck's folder, none while nothing is open;
// New deck creates in the open folder either way. Wired by index.js
// with app = {toast, confirm, dirty, reload}. Listens to the document event skyde-backstage-page
// (the Open page was shown).
import { host } from "./host.js";
import { $, adopt, D } from "./deckstate.js";
import { listTemplates, TEMPLATE_PANEL } from "./templates.js";

let app;
// a plain <button type=button> with a click handler
const btn = (txt, fn) =>
  Object.assign(host.ui.el("button", "", txt), { type: "button", onclick: fn });

// list the decks of a plain start (the service lists the open folder); the open one is marked
// aria-current. A workspace lists its decks in the Explorer instead.
async function openList() {
  const box = $("open-list");
  box.hidden = !!D.workspace;
  if (D.workspace) return;
  const current = D.deckPath,
    { decks } = await host.api("decks", {});
  box.replaceChildren(
    ...decks.map((d) => {
      const b = btn(d, () => switchTo(d));
      if (d === current) b.setAttribute("aria-current", "true");
      return b;
    }),
  );
}

// the New page's template choice: the select holds None, the listed templates and a last entry for
// a path or web address typed into the input beside it
const templateSelect = () => /** @type {HTMLSelectElement} */ ($("new-template"));
const templateOther = () => /** @type {HTMLInputElement} */ ($("new-template-other"));
const otherChosen = () => templateSelect().selectedIndex === templateSelect().options.length - 1;
const chosenTemplate = () =>
  otherChosen() ? templateOther().value.trim() : templateSelect().value;

// the text of a new deck: its title, after the `template` key when one is chosen
const newDeckText = (path, spec) =>
  `${spec ? `---\ntemplate: ${spec}\n---\n` : ""}# ${path.replace(/\.md$/, "")}\n`;

// open (or with `create`, first write a one-line deck that must not exist yet) a deck; asks first
// when there are unsaved edits; the host's change of the open folder reloads the deck
function switchTo(path, create) {
  const go = async () => {
    try {
      if (create)
        await host.documents.create(path, newDeckText(path, chosenTemplate())).catch((e) => {
          throw e.conflict ? new Error(`${path} already exists`) : e;
        });
      host.backstage.close();
      await host.workspace.open(path);
    } catch (e) {
      app.toast(e.message, { level: "error" });
    }
  };
  if (app.dirty()) app.confirm("The open deck has unsaved changes. Switch anyway?", go);
  else go();
}

/** Wire the New and Open pages and the reload on a folder change; `a`: index.js's hooks. */
export function init(a) {
  app = a;
  host.workspace.on("change", () => app.reload());
  $("file").onclick = () => host.backstage.open("open");
  $("new-go").onclick = () => {
    const n = $("new-name").value.trim();
    if (n) switchTo(n.endsWith(".md") ? n : n + ".md", true);
  };
  templateSelect().onchange = async () => {
    templateOther().hidden = !otherChosen();
    // in the app window the last entry opens Finder first; the field keeps what it chose
    if (otherChosen() && host.files.pick && !templateOther().value)
      templateOther().value = await host.files.pick(TEMPLATE_PANEL).catch((e) => {
        app.toast(e.message, { level: "error" });
        return "";
      });
  };
  $("open-browse").hidden = !host.files.pick;
  $("open-browse").onclick = () =>
    host.files
      .pick({ kind: "file", title: "Open a deck", extensions: ["md"] })
      .then((path) => path && switchTo(path))
      .catch((e) => app.toast(e.message, { level: "error" }));
}

/** Draw the New page (manifest `backstage` "new") in the host's `box`: name and template. */
export function drawNewPage(box) {
  adopt(box, "bs-new");
  const select = templateSelect(),
    option = (value, label) => Object.assign(document.createElement("option"), { value, label });
  templateOther().hidden = true;
  listTemplates()
    .then((listed) => {
      select.replaceChildren(
        option("", "None"),
        ...listed.map((t) => option(t, t)),
        option("", "Browse\u2026 (path or web address)"),
      );
    })
    .catch((err) => app.toast(err.message, { level: "error" }));
}

/** Draw the Open page (manifest `backstage` "open") in the host's `box`: the folder's decks. */
export function drawOpenPage(box) {
  adopt(box, "bs-open");
  openList().catch((err) => app.toast(err.message, { level: "error" }));
}
