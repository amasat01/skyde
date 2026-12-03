// The open folder as the host holds it and the workspace's own pages. `read` answers the host's
// /api/open (workspace, moved, open); a change of the open folder made on this page is announced
// to the host's modules (the document event skyde-workspace) and to the plugins (`on`, behind
// host.workspace.on("change")). The pages: Save version (button, Cmd+Shift+S; every unsaved
// document is written first, a version being the workspace's state), Versions (open read-only,
// restore), New / Open workspace and bundle open, "Make a workspace" from a plain start, the
// notice that the folder moved into a workspace, and the kernel-folder choice. Wired by main.js
// with app = {toast, confirm}; plugins.js answers host.workspace from it. Listens to the document
// events skyde-backstage-page, skyde-backstage-closed, skyde-view, skyde-save-version and
// skyde-presenting (the show starts: a dirty workspace becomes a version in the background).
import { closeBackstage, fileInMenuBar } from "./backstage.js";
import * as docstore from "./docstore.js";
import { el } from "./dom.js";
import { api } from "./net.js";
import { $, S } from "./state.js";
import * as views from "./views.js";

let app;
/** The plugins' listeners of a change of the open folder. */
const listeners = new Set();

// a plain <button type=button> with a click handler
const btn = (txt, fn) => Object.assign(el("button", "", txt), { type: "button", onclick: fn });
// the message of a refusal body: `{error}` when the host sends JSON, else the plain text
const refusal = (text) => {
  try {
    return JSON.parse(text).error ?? text;
  } catch {
    return text;
  }
};
// authenticated fetch that returns parsed JSON and throws Error(message) on a non-2xx reply
const json = async (path, init) => {
  const r = await api(path, init);
  if (!r.ok) throw new Error(refusal(await r.text()) || String(r.status));
  return r.json();
};
// JSON body request (POST)
const post = (path, body) =>
  json(path, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(body),
  });

/**
 * The open folder as the host answers it: {workspace ({id, kernel_cwd}, null: no workspace),
 * moved (the folder a plain start was made into, else null), open (the open documents' paths)}.
 */
export async function read() {
  const reply = await api("/api/open");
  if (!reply.ok) throw new Error(`the open folder could not be read: ${await reply.text()}`);
  const answer = await reply.json();
  S.workspace = answer.workspace;
  S.moved = answer.moved;
  return { workspace: answer.workspace, moved: answer.moved, open: answer.open };
}

/**
 * Ask the app window's Finder panel for a path: `{kind, title, extensions?, name?}` as
 * `POST /api/app/pick` takes it (docs/PROTOCOL.md). Resolves to the path, or "" when the user
 * cancelled.
 */
export async function pick(request) {
  const reply = await api("/api/app/pick", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(request),
  });
  if (!reply.ok) throw new Error(refusal(await reply.text()) || String(reply.status));
  return reply.status === 204 ? "" : (await reply.json()).path;
}

/** Call `fn(answer)` (the `read` answer) after each change of the open folder; returns off. */
export function on(fn) {
  listeners.add(fn);
  return () => listeners.delete(fn);
}

/** Read the open folder again, redraw the workspace pages, tell the host modules and plugins. */
async function announce() {
  const answer = await read();
  showWorkspace(answer);
  document.dispatchEvent(new Event("skyde-workspace"));
  for (const fn of [...listeners]) fn(answer);
}

/**
 * Open file `path` (inside the root: added to the open documents; else a plain start there) as
 * file kind `as` (`<plugin>.<kind>`); without `as`, a kind with `claim: "explicit"` refuses it.
 * `text` writes the file first (the first save of a document that had none).
 */
export async function open(path, as, text) {
  await post("/api/open", { path, ...(as && { as }), ...(text !== undefined && { text }) });
  await announce();
}

/** The open workspace as a .skydebundle Blob; every unsaved document is written first. */
export async function bundle() {
  await saveDocuments();
  const reply = await api("/api/workspace/export", { method: "POST" });
  if (!reply.ok) throw new Error(refusal(await reply.text()));
  return reply.blob();
}

/**
 * Write every unsaved document of the workspace: each view tab's (a view writes its own state, as
 * the Deck its live cells), then any other shared document a plugin holds.
 */
async function saveDocuments() {
  await views.saveAll();
  await docstore.saveAll();
}

// --- Versions

const NOTHING_NEW = "Nothing changed since the last version";
let viewing; // the version open read-only in the Versions page: {id, name}

// (re)draw the version list: Open shows the document as it was, Restore makes the workspace equal
async function versions() {
  const box = $("ver-list");
  try {
    const { versions: rows } = await json("/api/versions");
    box.replaceChildren(
      ...rows.map((v) => {
        const r = el("div", "ver-row"),
          when = new Date(v.ts).toLocaleString([], { dateStyle: "short", timeStyle: "short" });
        r.append(
          Object.assign(el("span", "", v.name), { title: v.name }),
          el("small", "", when),
          btn("Open", () => openVersion(v)),
          btn("Restore", () => restoreVersion(v)),
        );
        return r;
      }),
    );
  } catch (e) {
    box.replaceChildren(el("div", "ver-row", e.message));
  }
}

// show a version's text read-only
async function openVersion(v) {
  try {
    const { text } = await json(`/api/versions/${v.id}`);
    viewing = v;
    $("ver-title").textContent = v.name;
    $("ver-text").textContent = text;
    $("ver-view").hidden = false;
  } catch (e) {
    app.toast(e.message, { level: "error" });
  }
}

// Restore: the host saves the current state as a version first, then makes the restore a new
// version; the files change on disk and their views reload them. Unsaved edits are written first
// so that they are part of that automatic version.
async function restoreVersion(v) {
  try {
    await saveDocuments();
    const { id } = await post(`/api/versions/${v.id}/restore`, {});
    app.toast(id ? `Restored "${v.name}" (the state before is a version)` : NOTHING_NEW);
    versions();
  } catch (e) {
    app.toast(e.message, { level: "error" });
  }
}

// Save version (button, Cmd+Shift+S): every unsaved document is written first
async function saveVersion() {
  if (!S.workspace) return app.toast("Save version needs a workspace (this deck is a plain file)");
  try {
    await saveDocuments();
    const name = $("ver-name").value.trim(),
      { id } = await post("/api/versions", { name });
    $("ver-name").value = "";
    app.toast(id ? "Version saved" : NOTHING_NEW);
    if (!$("versions").hidden) versions();
  } catch (e) {
    app.toast(e.message, { level: "error" });
  }
}

// before the show starts: a dirty workspace becomes a version in the background (never awaited by
// the start)
async function versionBeforePresenting() {
  if (!S.workspace) return;
  try {
    await saveDocuments();
    await post("/api/versions", { auto: true });
  } catch (e) {
    app.toast(e.message, { level: "error" });
  }
}

// --- the open folder

// a workspace shows the Save version and Versions pages and the kernel-folder choice; a folder
// that moved into a workspace asks whether to open it there
function showWorkspace({ workspace, moved }) {
  for (const page of ["save-version", "versions"])
    document.querySelector(`#bs-nav [data-page="${page}"]`).hidden = !workspace;
  document.querySelector('#ibar [data-view="versions"]').hidden = !workspace;
  $("kcwd-row").hidden = !workspace;
  if (workspace) $("kcwd").value = workspace.kernel_cwd;
  if (moved)
    app.confirm(`This deck moved to ${moved}: open it?`, () =>
      enterWorkspace("/api/workspace/open", { path: moved }),
    );
}

// "Make a workspace": the host copies the open document, what it references and its old
// snapshots into a new workspace folder; the original stays where it is. Unsaved edits are
// written first because the copy reads the file.
async function makeWorkspace() {
  if (S.workspace) return app.toast("This deck is already in a workspace");
  const { open: paths } = await read(),
    stem = (paths[0] ?? "")
      .split("/")
      .pop()
      .replace(/\.[^.]*$/, ""),
    path = prompt("Folder for the new workspace (on this Mac)", `~/SkyDE/${stem}`);
  if (!path?.trim()) return;
  try {
    await saveDocuments();
    await post("/api/workspace/from-deck", { path: path.trim() });
    await announce();
    app.toast("Workspace made; the original deck stays where it was");
  } catch (e) {
    app.toast(e.message, { level: "error" });
  }
}

// create or open the workspace in the folder typed in the Open page, or open the typed bundle
// file as a new workspace there, then announce it. `route` is the host route, `body` its fields,
// all required: `missing` says what to type when one is empty.
function enterWorkspace(route, body, missing = "Type the workspace folder on this Mac") {
  const go = async () => {
    try {
      await post(route, body);
      closeBackstage();
      await announce();
    } catch (e) {
      app.toast(e.message, { level: "error" });
    }
  };
  if (Object.values(body).some((value) => !value)) return app.toast(missing);
  if (views.dirty()) app.confirm("The open deck has unsaved changes. Switch anyway?", go);
  else go();
}

/**
 * Open the deck file `path` (found by the app's Open…) as file kind `as`, after the
 * unsaved-changes check. Without `as` the host names the kind to give.
 */
export function openDeck(path, as) {
  enterWorkspace("/api/open", { path, ...(as && { as }) });
}

/**
 * Open the folder `path` (found by the app's Open…): a workspace opens as one, any other folder
 * opens with its first deck, or with none.
 */
export function openFolder(path) {
  enterWorkspace("/api/open/folder", { path });
}

// In the app window an empty path field asks Finder for the path and fills the field; false when
// the user cancelled. In a browser tab an empty field is left for the caller to refuse.
async function fillFromFinder(input, kind, title, extensions) {
  if (input.value.trim() || !fileInMenuBar) return true;
  try {
    input.value = await pick({ kind, title, extensions });
  } catch (e) {
    app.toast(e.message, { level: "error" });
  }
  return input.value !== "";
}

/** Wire the version and workspace controls, then show the open folder; `a` = {toast, confirm}. */
export function init(a) {
  app = a;
  // the one Versions element sits in the backstage while its page is open and in the side panel
  // otherwise
  const backstagePage = $("versions").parentElement,
    savePage = $("ver-save-row").parentElement,
    sidePanel = $("v-versions");
  const mountVersions = (where) => {
    if (where === sidePanel) where.prepend($("ver-save-row"));
    where.append($("versions"));
    $("versions").hidden = false;
    $("ver-view").hidden = true;
    versions();
  };
  document.addEventListener("skyde-backstage-page", (e) => {
    if (e.detail === "save-version") savePage.append($("ver-save-row"));
    if (e.detail === "versions") mountVersions(backstagePage);
  });
  document.addEventListener("skyde-backstage-closed", () => {
    sidePanel.prepend($("ver-save-row"));
    sidePanel.append($("versions"));
    $("versions").hidden = false; // the backstage hid it when another page opened
  });
  document.addEventListener(
    "skyde-view",
    (e) => e.detail.name === "versions" && mountVersions(sidePanel),
  );
  document.addEventListener("skyde-save-version", saveVersion);
  document.addEventListener("skyde-presenting", versionBeforePresenting);
  $("ver-save").onclick = saveVersion;
  $("ver-close").onclick = () => ($("ver-view").hidden = true);
  $("ver-restore").onclick = () => restoreVersion(viewing);
  const folder = () => $("ws-path").value.trim();
  const askFolder = (title) => fillFromFinder($("ws-path"), "folder", title);
  $("ws-new").onclick = async () =>
    (await askFolder("Choose the folder of the new workspace")) &&
    enterWorkspace("/api/workspace", { path: folder() });
  $("ws-open").onclick = async () =>
    (await askFolder("Open a workspace folder")) &&
    enterWorkspace("/api/workspace/open", { path: folder() });
  $("bundle-open").onclick = async () =>
    (await fillFromFinder($("bundle-path"), "file", "Choose a workspace bundle", [
      "skydebundle",
    ])) &&
    (await askFolder("Choose the folder to open the bundle into")) &&
    enterWorkspace(
      "/api/workspace/from-bundle",
      { bundle: $("bundle-path").value.trim(), path: folder() },
      "Type the bundle file and the new workspace folder on this Mac",
    );
  $("bs-make-workspace").onclick = () => {
    closeBackstage();
    makeWorkspace();
  };
  read()
    .then((answer) => {
      showWorkspace(answer);
      document.dispatchEvent(new Event("skyde-workspace"));
    })
    .catch((e) => app.toast(e.message, { level: "error" }));
}
