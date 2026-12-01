// The code editor: files from the Explorer open in an editor area over the stage, one view tab each
// (views.js draws the strip, with the "Deck" tab that returns to the slides). A tab saves its
// file through `write_file`
// with the hash it was read at (the host refuses a file that changed meanwhile), watches its
// file through `watch_files` and reacts to `file_changed`: a clean tab reloads, a dirty one asks
// (Reload / Keep mine). A file over 256 KB or not text opens read-only with a notice. Wired by
// main.js (main window only), its Insert action taken by a plugin (onInsert); runtime.js hands
// it the file events; the quick-access strip and keys.js reach a tab's undo, redo and save
// through views.js. Reads `#file` (the deck's name) to give the open deck file its own
// highlighting. A Python file is linted on open and on save (codelint.js marks the lines), can be
// run, as a file or its selection, in the deck's kernel with the output in a strip under the
// editor (coderun.js), and is formatted by ruff on save when Settings says so.
import {
  basicSetup,
  Decoration,
  EditorView,
  json,
  keymap,
  markdown,
  openSearchPanel,
  Prec,
  python,
  RangeSetBuilder,
  redo,
  search,
  searchKeymap,
  shell,
  StreamLanguage,
  syntaxHighlighting,
  toml,
  undo,
  ViewPlugin,
  yaml,
} from "./vendor/codemirror.js";
import { codeHighlight } from "./cell.js";
import { markers, setFindings } from "./codelint.js";
import { createStrip } from "./coderun.js";
import { el } from "./dom.js";
import { held, onOpened, resync, setWatch } from "./docstore.js";
import { TARGET, WORKSPACE } from "./files.js";
import { $, store } from "./state.js";
import * as views from "./views.js";

const WATCH_MAX = 20; // the host's limit of watched files per root
const CHANGED_ON_DISK = /changed on disk/;
const FORMAT_KEY = "format-on-save"; // the Settings choice, kept in the page's storage
const READ_LIMIT_NOTICE = "Larger than 256 KB: opened read-only, showing the start of the file.";

// the language of a file by its extension; anything else is plain text
const LANGUAGES = {
  py: python,
  md: markdown,
  json: () => StreamLanguage.define(json),
  yaml: () => StreamLanguage.define(yaml),
  yml: () => StreamLanguage.define(yaml),
  toml: () => StreamLanguage.define(toml),
  sh: () => StreamLanguage.define(shell),
  bash: () => StreamLanguage.define(shell),
  zsh: () => StreamLanguage.define(shell),
};
const languageOf = (path) => LANGUAGES[path.split(".").pop().toLowerCase()]?.() ?? [];

// The deck syntax on top of Markdown: slide breaks (`---` lines) and the `{...}` attribute blocks
// of item fences (`::: kind {...}` and ```{kind}).
const breakLine = Decoration.line({ class: "cm-deck-break" });
const attributeBlock = Decoration.mark({ class: "cm-deck-attrs" });
function deckDecorations(view) {
  /** @typedef {import("./vendor/codemirror.js").Decoration} Decoration */
  /** @type {import("./vendor/codemirror.js").RangeSetBuilder<Decoration>} */
  const builder = new RangeSetBuilder();
  let done = -1; // the end of the last line decorated: visible ranges may touch the same line
  for (const { from, to } of view.visibleRanges)
    for (let pos = Math.max(from, done + 1); pos <= to; pos = done + 1) {
      const line = view.state.doc.lineAt(pos);
      done = line.to;
      if (/^---\s*$/.test(line.text)) builder.add(line.from, line.from, breakLine);
      else if (/^(:::|```)/.test(line.text))
        for (const m of line.text.matchAll(/\{[^}]*\}/g))
          builder.add(line.from + m.index, line.from + m.index + m[0].length, attributeBlock);
    }
  return builder.finish();
}
const deckSyntax = ViewPlugin.fromClass(
  class {
    constructor(view) {
      this.decorations = deckDecorations(view);
    }
    update(u) {
      if (u.docChanged || u.viewportChanged) this.decorations = deckDecorations(u.view);
    }
  },
  { decorations: (plugin) => plugin.decorations },
);

let app; // hooks from main.js: {send, toast, confirm, kernel: {run, on}}
let insert = null; // the one taker of the Insert action: the plugin host (plugins.js)
const tabs = []; // open files: view tabs (views.js) with {key, root, path, target, view, pane, ...}
let runs = 0; // counts the runs started, so each has its own cell id
const saving = new Map(); // tab key -> the text of its save in flight
const opening = new Map(); // key -> {root, path, target} of reads not answered yet

const keyOf = (root, path) => `${root}:${path}`;
const isPython = (path) => /\.pyi?$/i.test(path);
const formatOnSave = () => !!store.get(FORMAT_KEY) && !$("ap-format").disabled;
const dirty = (tab) => (tab.doc ? tab.doc.dirty : tab.view.state.doc.toString() !== tab.saved);
// the tab of a file this editor reads and saves itself, not one backed by the shared document
const fileTab = (key) => tabs.find((t) => t.key === key && !t.doc);
// the file tab shown, or null while the Deck or a plugin's view is
const active = () => tabs.find((t) => t === views.active()) ?? null;
const isDeckFile = ({ root, path }) =>
  root === WORKSPACE && path.split("/").pop() === $("file").textContent.split("/").pop();
const rootOps = (tab) => ({
  root: tab.root,
  ...(tab.root === TARGET ? { target: tab.target } : {}),
});

/** The bar under the tabs: a notice, or the choice after a change on disk. */
function renderBar() {
  const bar = $("ed-bar"),
    tab = active();
  bar.hidden = !tab?.bar;
  if (!tab?.bar) return;
  bar.replaceChildren(el("span", "", tab.bar.text));
  for (const [label, run] of tab.bar.choices ?? [])
    bar.append(Object.assign(el("button", "", label), { type: "button", onclick: run }));
}

function closeTab(tab) {
  const close = () => {
    tabs.splice(tabs.indexOf(tab), 1);
    views.removeTab(tab);
    tab.view.destroy();
    tab.pane.remove();
    tab.release?.();
    syncWatches();
  };
  // a backed tab's changes live in the shared document, which its other holders keep
  if (!tab.doc && dirty(tab)) app.confirm(`Discard the unsaved changes to ${tab.path}?`, close);
  else close();
}

/** Tell the host the open tabs' files of each root (at most WATCH_MAX each). */
function syncWatches() {
  for (const root of [WORKSPACE, TARGET]) {
    const mine = tabs.filter((t) => t.root === root && !t.doc); // the store watches a backed file
    setWatch(
      "code",
      root,
      mine.map((t) => t.path),
      root === TARGET ? mine[0]?.target : undefined,
      Object.fromEntries(mine.filter((t) => t.hash).map((t) => [t.path, t.hash])),
    );
  }
}

const read = (tab) =>
  app.send({ op: "read_file", ...rootOps(tab), path: tab.path, tag: "edit:" + tab.key });

/**
 * Open a file in a tab (or show its tab): `root` is the Explorer root ("workspace" or "target"),
 * `path` as the root lists it, `target` what the host needs to reach the target machine, `line`
 * (1-based, optional) where to put the cursor.
 * @param {{root: string, path: string, target?: object, line?: number}} file
 */
export function open({ root, path, target, line }) {
  const key = keyOf(root, path),
    tab = tabs.find((t) => t.key === key);
  if (tab) {
    views.activate(tab);
    return goToLine(tab, line);
  }
  if (tabs.filter((t) => t.root === root).length >= WATCH_MAX)
    return app.toast(`At most ${WATCH_MAX} files can be open per folder`);
  const shared = held({ root, path, target });
  if (shared) return openBacked({ root, path, target, line }, shared);
  // a second open while the first still reads keeps the first one's strip place
  opening.set(key, { root, path, target, line, slot: views.reserve(opening.get(key)?.slot) });
  app.send({ op: "read_file", ...rootOps({ root, target }), path, tag: "edit:" + key });
}

/**
 * Open a file the document store holds as a tab backed by that shared document: the text, the
 * undo history, the saved state and the changed-on-disk choice are the document's, so a view of
 * the same file and this tab show one model.
 */
function openBacked(file, shared) {
  const key = keyOf(file.root, file.path),
    slot = views.reserve(opening.get(key)?.slot);
  opening.set(key, { ...file, slot });
  shared.then(
    (doc) => {
      if (opening.get(key)?.slot !== slot || tabs.some((t) => t.key === key)) return doc.close();
      opening.delete(key);
      addTab({ ...file, slot }, doc.text, undefined, null, doc);
    },
    (e) => {
      opening.delete(key);
      views.removeTab(slot);
      app.toast(e.message, { level: "error" });
    },
  );
}

// put the cursor on 1-based `line` and scroll it to the middle (no line: leave the view alone)
function goToLine(tab, line) {
  if (!line) return;
  const at = tab.view.state.doc.line(Math.min(line, tab.view.state.doc.lines)).from;
  tab.view.dispatch({
    selection: { anchor: at },
    effects: EditorView.scrollIntoView(at, { y: "center" }),
  });
}

/**
 * Replace the text of the open file tab `{root, path}` by `text` as one undoable edit; false when
 * no tab holds that file.
 */
export function restoreText({ root, path }, text) {
  const tab = fileTab(keyOf(root, path));
  if (!tab) return false;
  tab.view.dispatch({ changes: { from: 0, to: tab.view.state.doc.length, insert: text } });
  return true;
}

/** Open the editor's own search panel when a file tab is shown; false on any other tab. */
export function findInEditor() {
  const tab = active();
  if (!tab) return false;
  openSearchPanel(tab.view);
  return true;
}

/** Add the tab of a file that was read; `notice` makes it read-only with that text. */
function addTab({ root, path, target, line, slot }, text, hash, notice, doc) {
  const key = keyOf(root, path),
    pane = el("div", "ed-pane", "", $("ed-host")),
    tab = {
      key,
      root,
      path,
      target,
      hash,
      saved: text,
      readOnly: !!notice,
      pane,
      label: path.split("/").pop(),
      title: path,
      viewId: "code",
      outside: root !== WORKSPACE,
      doc,
      dirty: () => dirty(tab),
      show() {
        $("editor-area").hidden = pane.hidden = false;
        $("frun-selection").hidden = $("frun-file").hidden = !isPython(path) || tab.readOnly;
        renderBar();
        tab.view.focus();
      },
      hide() {
        $("editor-area").hidden = pane.hidden = true;
      },
      close: () => closeTab(tab),
      undo: () => (tab.doc ? tab.doc.undo() : undo(tab.view)),
      redo: () => (tab.doc ? tab.doc.redo() : redo(tab.view)),
      save: () => (tab.doc ? saveBacked(tab) : save(tab)),
      run: (what) => run(tab, what),
    };
  tab.view = new EditorView({
    parent: pane,
    doc: text,
    extensions: [
      basicSetup,
      languageOf(path),
      isDeckFile({ root, path }) ? deckSyntax : [],
      isPython(path) ? [markers, runKeys(tab)] : [],
      syntaxHighlighting(codeHighlight),
      search({ top: true }),
      keymap.of(searchKeymap),
      EditorView.editable.of(!notice),
      // a read-only view is still focusable, so Cmd/Ctrl+S there says it is read-only
      EditorView.contentAttributes.of({ tabindex: "0" }),
      EditorView.updateListener.of((u) => {
        if (u.docChanged && tab.doc && !syncing) typeIntoDocument(tab);
        if (u.docChanged) views.refresh();
      }),
      documentHistoryKeys(tab),
    ],
  });
  if (notice) tab.bar = { text: notice };
  if (doc) follow(tab);
  tab.strip = createStrip(pane);
  tabs.push(tab);
  views.addTab(tab, slot);
  views.activateIfLatest(tab, slot);
  goToLine(tab, line);
  syncWatches();
  lint(tab);
}

let syncing = false; // true while the shared document's text is being put into an editor

/** Make the document's text the editor's with the smallest change, so the cursor stays put. */
function showText(tab, next) {
  const now = tab.view.state.doc.toString();
  if (now === next) return;
  let from = 0;
  while (from < now.length && from < next.length && now[from] === next[from]) from++;
  let end = now.length,
    to = next.length;
  while (end > from && to > from && now[end - 1] === next[to - 1]) (end--, to--);
  syncing = true;
  try {
    tab.view.dispatch({ changes: { from, to: end, insert: next.slice(from, to) } });
  } finally {
    syncing = false;
  }
}

/** The editor's typed change goes into the shared document as an edit (typing merges into one). */
function typeIntoDocument(tab) {
  const text = tab.view.state.doc.toString();
  try {
    tab.doc.edit(() => tab.doc.codec.parse(text), "typing", `code:${tab.key}`);
    tab.refused = "";
  } catch (e) {
    tab.refused = e.message; // the document keeps its last text until this one parses
  }
  renderBar();
}

/**
 * The editor's undo and redo keys act on the shared document, the one history there is, once the
 * tab has one; before, the editor's own history takes them.
 */
const documentHistoryKeys = (tab) =>
  Prec.highest(
    keymap.of([
      { key: "Mod-z", run: () => !!tab.doc && (tab.doc.undo(), true) },
      { key: "Mod-Shift-z", run: () => !!tab.doc && (tab.doc.redo(), true) },
      { key: "Mod-y", run: () => !!tab.doc && (tab.doc.redo(), true) },
    ]),
  );

/** Save a backed tab through the document's own transport; a refusal is said in a message. */
function saveBacked(tab) {
  if (tab.refused) return app.toast(`${tab.path} cannot be saved: ${tab.refused}`);
  return tab.doc.save().catch((e) => app.toast(e.message, { level: "error" }));
}

/**
 * Keep a backed tab's text, marks and choice bar following its document; release it on close.
 * Returns the redraw from the document.
 */
function follow(tab) {
  const { doc } = tab,
    draw = () => {
      showText(tab, doc.text);
      tab.bar = doc.conflict
        ? {
            text: doc.conflict,
            choices: [
              ["Reload", () => doc.reload()],
              ["Keep mine", () => doc.overwrite()],
            ],
          }
        : null;
      views.refresh();
      renderBar();
    },
    off = [doc.on("change", draw), doc.on("conflict", draw)];
  tab.release = () => (off.forEach((stop) => stop()), doc.close());
  return draw;
}

/**
 * The store made the shared document of a file this editor already shows by itself: the tab joins
 * it, so the file has one model. A tab with unsaved typing hands that text to the document as an
 * edit (the document then differs from the disk, so it is unsaved there too); a clean tab just
 * adopts the document's text. True when the tab joined (the store counts it as a holder).
 */
function adopt(doc) {
  const tab = fileTab(keyOf(doc.root, doc.path));
  if (!tab || tab.readOnly) return false;
  if (dirty(tab)) {
    try {
      const text = tab.view.state.doc.toString();
      doc.edit(() => doc.codec.parse(text), "typing", `code:${tab.key}`);
    } catch {
      return false; // a text the document's codec refuses stays in the tab by itself
    }
  }
  saving.delete(tab.key);
  Object.assign(tab, { doc, bar: null, keep: false, reload: false });
  syncWatches();
  follow(tab)();
  return true;
}

// Shift+Enter runs the selection (or the line), Cmd/Ctrl+Shift+Enter the file; at the highest
// precedence so that the editor's own Enter bindings do not take them first
const runKeys = (tab) =>
  Prec.highest(
    keymap.of([
      { key: "Shift-Enter", run: () => (run(tab, "selection"), true) },
      { key: "Mod-Shift-Enter", run: () => (run(tab, "file"), true) },
    ]),
  );

/** Ask the file's host for the lint findings of the tab's text (an editable Python file). */
function lint(tab) {
  if (!isPython(tab.path) || tab.readOnly) return;
  app.send({
    op: "lint_file",
    ...rootOps(tab),
    path: tab.path,
    text: tab.view.state.doc.toString(),
    tag: "lint:" + tab.key,
  });
}

/** Run the tab's selection (the current line when nothing is selected) or the whole file. */
function run(tab, what) {
  if (!isPython(tab.path) || tab.readOnly) return;
  const { state } = tab.view,
    range = state.selection.main,
    code =
      what === "file"
        ? state.doc.toString()
        : state.sliceDoc(range.from, range.to) || state.doc.lineAt(range.head).text;
  tab.runId = `editor-run:${tab.key}:${++runs}`;
  tab.strip.start();
  app.kernel.run(tab.runId, code).catch((e) => tab.strip.refuse(e.message));
}

/** A kernel event: the output and the end of the run of the tab that started it. */
function onKernel(ev) {
  const tab = tabs.find((t) => t.runId && t.runId === ev.cell);
  if (ev.ev === "output") tab?.strip.output(ev);
  else if (ev.ev === "done") tab?.strip.done(ev.status);
}

/** Put the file's new text in an open tab (a reload), keeping nothing of the old one. */
function replaceText(tab, text, hash) {
  tab.view.dispatch({ changes: { from: 0, to: tab.view.state.doc.length, insert: text } });
  Object.assign(tab, { saved: text, hash, bar: null });
  views.refresh();
  renderBar();
}

/** Save the tab's file: a Python file is formatted first when Settings asks for it. */
function save(tab) {
  if (tab.readOnly) return app.toast(`${tab.path} is read-only`);
  if (!isPython(tab.path) || !formatOnSave()) return write(tab);
  tab.formatting = tab.view.state.doc.toString();
  app.send({
    op: "format_file",
    ...rootOps(tab),
    path: tab.path,
    text: tab.formatting,
    tag: "format:" + tab.key,
  });
}

/** The formatted text of a save: it replaces the text unless that changed meanwhile; then write. */
function onFormatted(tab, text) {
  const input = tab.formatting;
  tab.formatting = null;
  if (input === undefined || input === null) return;
  const doc = tab.view.state.doc;
  if (doc.toString() === input && text !== input)
    tab.view.dispatch({ changes: { from: 0, to: doc.length, insert: text } });
  write(tab);
}

/** Write the tab's file; the host refuses it when the file changed since `tab.hash`. */
function write(tab) {
  const text = tab.view.state.doc.toString();
  saving.set(tab.key, text);
  app.send({ op: "write_file", ...rootOps(tab), path: tab.path, text, base: tab.hash });
}

// the choice after a change on disk: Reload takes the disk's text, Keep mine saves over it
function offerChoice(tab, text) {
  tab.bar = {
    text,
    choices: [
      ["Reload", () => ((tab.reload = true), read(tab))],
      ["Keep mine", () => ((tab.keep = true), read(tab))],
    ],
  };
  if (tab === active()) renderBar();
}

function onFile(ev) {
  const key = keyOf(ev.root, ev.path),
    tab = fileTab(key);
  if (!tab) {
    const request = opening.get(key);
    opening.delete(key);
    if (request) addTab(request, ev.text, ev.hash, ev.truncated ? READ_LIMIT_NOTICE : null);
    return;
  }
  if (tab.keep) {
    // the disk's hash is the new base; the text stays the user's
    Object.assign(tab, { keep: false, hash: ev.hash, bar: null });
    renderBar();
    save(tab);
  } else if (tab.reload || !dirty(tab)) {
    tab.reload = false;
    replaceText(tab, ev.text, ev.hash);
  }
}

function onSaved(ev) {
  const tab = fileTab(keyOf(ev.root, ev.path));
  if (!tab) return;
  tab.hash = ev.hash;
  if (saving.has(tab.key)) tab.saved = saving.get(tab.key);
  saving.delete(tab.key);
  tab.bar = null;
  views.refresh();
  renderBar();
  lint(tab);
}

function onChanged(ev) {
  const tab = fileTab(keyOf(ev.root, ev.path));
  if (!tab || ev.hash === tab.hash) return;
  if (ev.hash === null) {
    tab.hash = null; // a save now recreates the file
    tab.bar = {
      text: "Deleted on disk: saving writes it again.",
      choices: [["Dismiss", () => ((tab.bar = null), renderBar())]],
    };
    if (tab === active()) renderBar();
  } else if (dirty(tab)) offerChoice(tab, "Changed on disk");
  else read(tab); // clean: the reply replaces the text silently
}

// a read that failed (binary, missing) opens a read-only tab saying why; a refused save says why;
// the error event names the file of the failed request, so it is matched by root and path
function onError(ev) {
  if (ev.op === "write_file") {
    const key = keyOf(ev.root, ev.path),
      tab = saving.has(key) ? fileTab(key) : null;
    saving.delete(key);
    if (!tab) return false;
    if (CHANGED_ON_DISK.test(ev.msg)) offerChoice(tab, "Changed on disk");
    else tab.bar = { text: ev.msg };
    if (tab === active()) renderBar();
    return true;
  }
  if (ev.op === "format_file" || ev.op === "lint_file") return onToolError(ev);
  if (ev.op !== "read_file" || !ev.tag?.startsWith("edit:")) return false;
  const key = ev.tag.slice("edit:".length),
    request = opening.get(key);
  if (!request) return false;
  opening.delete(key);
  addTab(request, "", null, ev.msg);
  return true;
}

// a refused lint or format says why in a toast; a refused format still saves the text as it is
function onToolError(ev) {
  const tab = fileTab(keyOf(ev.root, ev.path));
  if (!tab) return false;
  app.toast(ev.msg);
  if (ev.op === "format_file" && tab.formatting !== null && tab.formatting !== undefined)
    ((tab.formatting = null), write(tab));
  return true;
}

// the Settings toggle follows what the last checked file's host has: ruff, or not
function showRuff(found) {
  const box = $("ap-format");
  box.disabled = !found;
  box.checked = found && !!store.get(FORMAT_KEY);
  $("ap-format-note").textContent = found
    ? "Formats a Python file with ruff on the file's host each time it is saved."
    : "ruff was not found on the file's host: install it there to format on save.";
}

/** Route a host event; true when it was the editor's (file reads for it, saves, watches). */
export function event(ev) {
  if (ev.ev === "file" && ev.tag?.startsWith("edit:")) return (onFile(ev), true);
  if (ev.ev === "file_saved") return (onSaved(ev), true);
  if (ev.ev === "file_changed") return (onChanged(ev), true);
  if (ev.ev === "lint") {
    const tab = fileTab(keyOf(ev.root, ev.path));
    if (tab) setFindings(tab.view, ev.diagnostics);
    showRuff(ev.ruff);
    return !!tab;
  }
  if (ev.ev === "formatted") {
    const tab = fileTab(keyOf(ev.root, ev.path));
    if (tab) onFormatted(tab, ev.text);
    return !!tab;
  }
  return ev.ev === "error" && onError(ev);
}

let connection; // the last connection state seen
/** The connection came up or changed: the host forgot its watches, so tell it the set again. */
export function state(s) {
  if (s.conn === connection) return;
  connection = s.conn;
  resync();
}

/** Take the editor's Insert action: `fn(code)` gets the active file's text. */
export function onInsert(fn) {
  insert = fn;
}

/** Wire the editor area's buttons. `a` = {send, toast, confirm, kernel: {run, on}}. */
export function init(a) {
  app = a;
  app.kernel.on(onKernel);
  onOpened(adopt);
  $("frun-selection").onclick = () => run(active(), "selection");
  $("frun-file").onclick = () => run(active(), "file");
  $("ap-format").checked = !!store.get(FORMAT_KEY);
  $("ap-format").onchange = () => store.set(FORMAT_KEY, $("ap-format").checked ? "1" : "");
  showRuff(true);
  document.addEventListener("skyde-workspace", resync); // a workspace switch ended the watches
  $("fins").onclick = () => insert?.(active().view.state.doc.toString());
  $("fcopy").onclick = () =>
    navigator.clipboard.writeText(active().path).then(
      () => app.toast("Path copied"),
      () => app.toast(active().path),
    );
}
