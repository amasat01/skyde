// The File backstage's "Restore previous version" page: the previous versions the host kept of
// the file in front (the deck, or a code tab's file), newest first, each with its time, size and
// first line. Restore puts a version's text into the open document as one undoable edit; it never
// writes the file itself, so the next save writes it and keeps what it replaces as a version.
// Wired by main.js (main window only); the host's `versions` and `version` events arrive here.
import { closeBackstage } from "./backstage.js";
import { restoreText } from "./codeedit.js";
import { held } from "./docstore.js";
import { el } from "./dom.js";
import { WORKSPACE } from "./files.js";
import { $ } from "./state.js";
import * as views from "./views.js";

let app; // hooks from main.js: {send, toast}
let shown = null; // the file whose versions the page lists: {root, path, target?}
let asked = null; // the version whose text was requested: {id, time}

/** The workspace file the front tab shows (a code tab is its own source), or null. */
function frontFile() {
  const tab = views.active(),
    at = tab && (tab.viewId === "code" ? /** @type {any} */ (tab) : tab.source);
  return at?.root === WORKSPACE ? { root: at.root, path: at.path } : null;
}

const bytes = (n) => (n < 1024 ? `${n} B` : `${(n / 1024).toFixed(1)} KB`);

/** Fill the page for the file in front: ask the host for its versions. */
function open() {
  shown = frontFile();
  $("rs-list").replaceChildren();
  $("rs-note").textContent = shown
    ? `Previous versions of ${shown.path}`
    : "Bring a file of the workspace to the front to see its previous versions.";
  if (shown) app.send({ op: "list_versions", path: shown.path });
}

/** Draw the versions the host listed. */
function draw(rows) {
  $("rs-list").replaceChildren(
    ...rows.map((v) => {
      const row = el("div", "ver-row"),
        when = new Date(v.time).toLocaleString([], { dateStyle: "short", timeStyle: "medium" }),
        line = Object.assign(el("span", "", v.preview || "(empty)"), { title: v.preview });
      row.append(
        line,
        el("small", "", when),
        el("small", "", bytes(v.size)),
        Object.assign(el("button", "", "Restore"), {
          type: "button",
          onclick: () => {
            asked = { id: v.id, time: when };
            app.send({ op: "read_version", path: shown.path, id: v.id });
          },
        }),
      );
      return row;
    }),
  );
  if (!rows.length)
    $("rs-note").textContent =
      `${shown.path} has no previous version yet: a save that replaces its content keeps one.`;
}

/** Put `text` into the document of `file` as one undoable edit; the user's next save writes it. */
async function put(file, text) {
  const doc = await held(file);
  if (!doc) return restoreText(file, text);
  try {
    doc.edit(() => doc.codec.parse(text), "Restore previous version");
    return true;
  } finally {
    doc.close();
  }
}

/** The host's answers: the list of versions, then the text of the one chosen. */
export function event(ev) {
  if (!shown || ev.path !== shown.path) return;
  if (ev.ev === "versions") return draw(ev.versions);
  if (ev.id !== asked?.id) return;
  const { time } = asked;
  asked = null;
  put(shown, ev.text).then(
    (done) => {
      if (!done) return app.toast(`${ev.path} is not open: open it to restore a version`);
      closeBackstage();
      app.toast(`Restored the version of ${time}; Undo takes it back, saving keeps it`);
    },
    (e) => app.toast(e.message, { level: "error" }),
  );
}

/** Wire the page: it fills itself whenever the backstage opens on it. */
export function init(hooks) {
  app = hooks;
  document.addEventListener("skyde-backstage-page", ({ detail }) => detail === "restore" && open());
}
