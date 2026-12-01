// Explorer view of the left panel: a lazy tree of the session's folders (list_dir) and, for a
// workspace, of the workspace too; a click on a file opens it in the editor (codeedit.js). Also
// drag-and-drop upload into a target folder and drag-out download. Wired by main.js (init) and fed
// host events by runtime.js (event, state). Requests carry a `tree:<root>:<path>` tag so replies
// find their container; the host reads the target machine, so nothing here touches local files.
import { api, token } from "./net.js";
import { el } from "./dom.js";
import { $ } from "./state.js";
export const WORKSPACE = "workspace"; // the open workspace on this Mac; paths relative to it
export const TARGET = "target"; // the kernel's folder on its host; absolute paths
let app, // hooks from main.js: {send, state, workspace, toast, openFile}
  root = null, // the target folder the tree shows, as the session reports it
  shape = null, // what the tree was last built from: the target folder and whether a workspace
  rootDir = null, // the target folder's absolute path (from its first listing)
  rootTag = null, // the tag of the target folder's own listing
  workspaceFolder = null; // the workspace's absolute folder on this Mac (from its listings)
let replaceAll = false; // the user chose "Replace all" during the current upload batch
// a download link made on hover is one-time and expires on the host; refresh it after this long
const LINK_TTL_MS = 40000;
// the {kind, host} the host needs to know where to run the request: this Mac or the session's SSH
// host
const target = () => {
  const t = app.state().target || {},
    host = t.host || "";
  return { kind: host ? "ssh" : "local", host };
};
const join = (dir, name) => `${dir.replace(/\/$/, "")}/${name}`;
// a workspace path is relative to the workspace folder and empty for its top
const joinIn = (rootName, dir, name) =>
  rootName === WORKSPACE ? (dir ? `${dir}/${name}` : name) : join(dir, name);
// where a root's path lives: the workspace is on this Mac (host ""), the target on its host
const hostOf = (rootName) => (rootName === WORKSPACE ? "" : target().host);
const absolute = (rootName, path) =>
  rootName === WORKSPACE && workspaceFolder
    ? path
      ? join(workspaceFolder, path)
      : workspaceFolder
    : path;

const boxes = new Map(); // tag of a requested folder -> the container its entries go into
// a listing asked for while the socket was not open (the view opened before it): the tree is
// built again at the first state the socket brings
let unsent = false;
// ask for the entries of `path` of a root; the reply is routed back to `box` by its tag
function listInto(box, rootName, path) {
  const tag = `tree:${rootName}:${path}`;
  boxes.set(tag, box);
  const sent = app.send({
    op: "list_dir",
    root: rootName,
    target: { ...target(), cwd: root || undefined },
    path,
    tag,
  });
  if (!sent) unsent = true;
}

// a folder row and the container of its entries; the entries are asked for when it first opens
function folderRow(label, rootName, path, open) {
  const kids = el("div", "kids"),
    b = Object.assign(el("button", "fd", (open ? "\u25be " : "\u25b8 ") + label), {
      type: "button",
    });
  kids.hidden = !open;
  b.dataset.path = kids.dataset.path = path;
  b.dataset.root = kids.dataset.root = rootName;
  b.onclick = () => {
    kids.hidden = !kids.hidden;
    b.textContent = (kids.hidden ? "\u25b8 " : "\u25be ") + label;
    if (!kids.hidden && !kids.childElementCount) listInto(kids, rootName, path);
  };
  return [b, kids];
}

/**
 * (Re)load the tree from the session's folder (or, before connecting, the host's default). A
 * workspace shows its own folder above the target folder, each as a root row.
 */
function load(force) {
  const want = app.state().cwd || "",
    now = `${want}|${!!app.workspace()}`;
  if (!force && shape === now && $("ftree").childElementCount) return;
  shape = now;
  root = want;
  unsent = false;
  rootTag = `tree:${TARGET}:${want}`;
  $("ftree").replaceChildren();
  // a workspace shows its roots as rows; the header names a folder only for a plain deck
  $("froot").textContent = app.workspace() ? "" : want || "(default folder)";
  if (!app.workspace()) return listInto($("ftree"), TARGET, want);
  for (const [rootName, label, path] of [
    [WORKSPACE, "Workspace", ""],
    [TARGET, "Target folder", want],
  ]) {
    const [b, kids] = folderRow(label, rootName, path, true);
    $("ftree").append(b, kids);
    listInto(kids, rootName, path);
  }
}

// a directory listing arrived: fill its container with folder rows (expand lazily) and file rows
// (click to open in the editor, drag out to download)
function onDir(ev) {
  const box = boxes.get(ev.tag),
    rootName = ev.root || TARGET;
  if (!box) return;
  boxes.delete(ev.tag);
  box.replaceChildren();
  if (ev.tag === rootTag) rootDir = ev.path;
  if (ev.folder) workspaceFolder = ev.folder;
  for (const e of ev.entries) {
    const full = joinIn(rootName, ev.path, e.name);
    if (e.dir) box.append(...folderRow(e.name, rootName, full, false));
    else box.append(fileRow(e.name, rootName, full));
  }
  if (ev.truncated) box.append(el("div", "more", "\u2026 more entries not shown"));
}

// a file row: a click opens the file in the editor; a target file also drags out to Finder
function fileRow(name, rootName, full) {
  const b = Object.assign(el("button", "ff" + (name.endsWith(".py") ? " py" : ""), name), {
    type: "button",
    title: full,
  });
  b.onclick = () =>
    app.openFile({ root: rootName, path: full, target: { ...target(), cwd: root || undefined } });
  b.draggable = true; // Chrome downloads DownloadURL
  const link = async () => {
    b.dataset.dl = "";
    try {
      const reply = await api(
        `/api/download?host=${encodeURIComponent(hostOf(rootName))}` +
          `&path=${encodeURIComponent(absolute(rootName, full))}`,
        { method: "POST" },
      );
      b.dataset.dl = (await reply.json()).url || "";
      b.dataset.dlAt = Date.now();
    } catch (e) {
      b.dataset.dl = "";
      app.toast(`Download link for ${full} failed: ${e.message}`, { level: "error" });
    }
  }; // a one-time link, made on hover: a drag cannot wait for a request
  b.onpointerenter = () => {
    if (!b.dataset.dl || Date.now() - b.dataset.dlAt > LINK_TTL_MS) link();
  };
  b.ondragstart = (e) => {
    if (b.dataset.dl) {
      e.dataTransfer.setData(
        "DownloadURL",
        `application/octet-stream:${e.target.textContent}:${location.origin}${b.dataset.dl}`,
      );
      b.dataset.dl = "";
    }
  };
  return b;
}

// Finder -> folder row (or the empty tree = the root): upload each file; 409 asks Replace / Skip /
// Replace all.
const dropPlace = (e) => {
  const row = e.target.closest?.(".fd"),
    rootName = row ? row.dataset.root : TARGET,
    path = row ? row.dataset.path : rootDir;
  return { root: rootName, path, dir: absolute(rootName, path) };
};
const highlightDrop = (e, on) => {
  for (const x of document.querySelectorAll("#files .drop")) x.classList.remove("drop");
  if (on) (e.target.closest?.(".fd") || $("ftree")).classList.add("drop");
};

function askReplace(name) {
  return new Promise((done) => {
    const row = el("div", "up ask", `Replace ${name}?`);
    for (const [txt, v] of [
      ["Replace", "yes"],
      ["Skip", "no"],
      ["Replace all", "all"],
    ])
      row.append(
        Object.assign(el("button", "", txt), {
          type: "button",
          onclick: () => {
            row.remove();
            done(v);
          },
        }),
      );
    $("fup").append(row);
  });
}

// upload one file with progress (XHR, because fetch has no upload progress); resolves the HTTP
// status, where 409 means the file exists
function put(file, dir, host, overwrite, rel = "") {
  return new Promise((done) => {
    const row = el("div", "up", (rel ? rel + "/" : "") + file.name),
      bar = Object.assign(document.createElement("progress"), { max: 100, value: 0 });
    row.append(bar);
    $("fup").append(row);
    const request = new XMLHttpRequest();
    request.open(
      "POST",
      `/api/upload?host=${encodeURIComponent(host)}&dir=${encodeURIComponent(dir)}` +
        `&name=${encodeURIComponent(file.name)}${rel ? "&rel=" + encodeURIComponent(rel) : ""}` +
        `${overwrite ? "&overwrite=1" : ""}&token=${encodeURIComponent(token)}`,
    );
    request.upload.onprogress = (e) => {
      bar.value = (e.loaded / (e.total || 1)) * 50;
    }; // browser -> host is the first half, host -> target the second
    request.onloadend = () => {
      row.remove();
      done(request.status);
      if (request.status >= 400 && request.status !== 409)
        app.toast(`Upload of ${file.name} failed: ${request.responseText || request.status}`);
    };
    request.send(file);
  });
}

/**
 * The dropped files with their relative folder: dropped folders are walked (webkitGetAsEntry),
 * sub-folders are created on the host. A dropped file is read with getAsFile, which every source
 * of a drop supports; an entry's `file()` only works for files that sit on disk.
 */
async function collect(dt) {
  // both are taken before the first await: a drag item is only readable while the handler runs
  const dropped = [...dt.items]
      .filter((i) => i.kind === "file")
      .map((i) => ({ entry: i.webkitGetAsEntry?.(), file: i.getAsFile() })),
    out = [];
  const walk = async (en, rel) => {
    if (en.isFile) return out.push({ file: await new Promise((ok, no) => en.file(ok, no)), rel });
    const here = rel ? `${rel}/${en.name}` : en.name,
      rd = en.createReader();
    let n = 0;
    for (
      let batch = await new Promise((ok, no) => rd.readEntries(ok, no));
      batch.length;
      batch = await new Promise((ok, no) => rd.readEntries(ok, no))
    )
      for (const c of batch) {
        n++;
        await walk(c, here);
      }
    if (!n) out.push({ mkdir: here }); // an empty folder is created on the host too
  };
  for (const { entry, file } of dropped) {
    if (entry?.isDirectory) await walk(entry, "");
    else if (file) out.push({ file, rel: "" });
  }
  return out;
}

// upload dropped files one after another into `dir`, asking Replace / Skip / Replace all on a
// conflict, then refresh that folder
async function upload(files, { root: rootName, path, dir }) {
  const host = hostOf(rootName);
  for (const { file: f, rel, mkdir } of files) {
    if (mkdir) {
      await fetch(
        `/api/mkdir?host=${encodeURIComponent(host)}&dir=${encodeURIComponent(dir)}` +
          `&rel=${encodeURIComponent(mkdir)}&token=${encodeURIComponent(token)}`,
        { method: "POST" },
      );
      continue;
    }
    const st = await put(f, dir, host, replaceAll, rel);
    if (st === 409) {
      const a = await askReplace((rel ? rel + "/" : "") + f.name);
      if (a === "all") replaceAll = true;
      if (a !== "no") await put(f, dir, host, true, rel);
    }
  }
  replaceAll = false;
  const kids = document.querySelector(
    `#ftree .kids[data-root="${rootName}"][data-path="${CSS.escape(path)}"]`,
  );
  if (kids) {
    kids.hidden = false;
    listInto(kids, rootName, path);
  } else load(true);
}

// host -> target progress for a file being uploaded: the second half of its progress bar
function onUpload(ev) {
  const bar = /** @type {HTMLProgressElement | null} */ (
    [...document.querySelectorAll("#fup .up")]
      .find((r) => r.firstChild.textContent === ev.name)
      ?.querySelector("progress")
  );
  if (bar) bar.value = 50 + (ev.sent / (ev.total || 1)) * 50;
}

/**
 * Wire the tree's drop target and refresh. `a` = {send, state, workspace, toast, openFile}.
 */
export function init(a) {
  app = a;
  const tree = $("ftree");
  tree.ondragover = (e) => {
    if (![...e.dataTransfer.types].includes("Files")) return;
    e.preventDefault();
    highlightDrop(e, true);
  };
  tree.ondragleave = (e) => {
    if (!tree.contains(/** @type {Node} */ (e.relatedTarget))) highlightDrop(e, false);
  };
  tree.ondrop = (e) => {
    e.preventDefault();
    highlightDrop(e, false);
    const place = dropPlace(e),
      got = collect(e.dataTransfer); // entries must be read before the handler returns
    got.then((files) => {
      if (place.dir && files.length) upload(files, place);
    });
  };
  document.addEventListener("skyde-view", (e) => e.detail.name === "explorer" && load());
  document.addEventListener("skyde-workspace", () => !$("files").hidden && load(true));
  $("frefresh").onclick = () => load(true);
}

/** Route a host event; true when it was ours (a listing tagged `tree:`, or an upload). */
export function event(ev) {
  if (ev.ev === "upload") return (onUpload(ev), true);
  if (ev.ev !== "dir" || !ev.tag?.startsWith("tree:")) return false;
  onDir(ev);
  return true;
}
/**
 * What the editor needs to open a file of a root that the Search view lists (paths relative to the
 * root): the root, the path (absolute for the target, so it is the Explorer's tab) and the target.
 */
export function fileRef(rootName, path) {
  const base = rootDir || root;
  return {
    root: rootName,
    path: rootName === TARGET && base ? join(base, path) : path,
    target: { ...target(), cwd: root || undefined },
  };
}
/**
 * A state from the host: rebuild the showing tree when the session's folder changed (connect,
 * reattach) or when a listing could not be sent before the socket opened.
 */
export function state(s) {
  if (!$("files").hidden && (unsent || (s.cwd || "") !== root)) load(true);
}
