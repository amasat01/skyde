// The Source control view (left panel): the workspace repository and the target repository, each
// with its branch, its changed files, a diff per file, Discard (asks first) and one commit of all
// changes with a message. The page never pushes, pulls or changes a branch: the host has no op
// for them. A repository's status is asked when the view shows, when a file of its root was saved
// and after each discard or commit; the host answers `git_status`, and `git_diff` for a file's
// diff, which opens in a read-only side-by-side dialog. Wired by main.js (init) and fed
// `git_status`, `git_diff` and `file_saved` events by runtime.js (event).
import { el, h } from "./dom.js";
import { iconNode } from "./icons.js";
import { viewOpen } from "./sidebar.js";
import { $ } from "./state.js";

const VIEW = "scm",
  ROOTS = { workspace: "Workspace", target: "Target folder" },
  LETTERS = {
    modified: "M",
    added: "A",
    deleted: "D",
    renamed: "R",
    copied: "C",
    untracked: "U",
    conflicted: "!",
  };

let app; // hooks from main.js: {send, on, state, workspace, confirm}
const repos = {}; // root -> its newest `git_status` answer
// roots whose commit message is cleared by their next status without changes: a status asked
// for before the commit can still arrive after it, listing the files the commit then took
const committing = new Set();

const section = (root) => $("scm-view").querySelector(`[data-repo="${root}"]`);

/** The `{kind, host, cwd}` the host needs to find the target repository's host and folder. */
function target() {
  const s = app.state(),
    host = s.target?.host || "";
  return { kind: host ? "ssh" : "local", host, cwd: s.cwd || undefined };
}

/** Send a git op for `root`; the target root carries where the target is. */
const ask = (root, op, extra = {}) =>
  app.send({ op, root, ...(root === "target" ? { target: target() } : {}), ...extra });

/** Ask for the status of the repositories there are (the workspace's needs a workspace). */
function refresh(only) {
  if (!viewOpen(VIEW)) return;
  for (const root of Object.keys(ROOTS))
    if ((!only || only === root) && (root === "target" || app.workspace())) ask(root, "git_status");
}

// where the target was at the last state (host and folder); null after a new socket, whose first
// state asks for every status again, since an ask made without a socket reached no host
let where = null;

/** A new socket: its first state asks for every status. */
export function hello() {
  where = null;
}

/** One repository's box: title and branch, its note, its file list and its commit form. */
function build(root) {
  const message = h("input", {
      name: "message",
      placeholder: "Commit message",
      ariaLabel: `Commit message, ${ROOTS[root]}`,
      autocomplete: "off",
    }),
    commit = h("button", { type: "submit", textContent: "Commit", disabled: true }),
    form = h("form", { className: "scm-commit" }, message, commit),
    refreshButton = h("button", {
      type: "button",
      title: "Refresh",
      ariaLabel: `Refresh ${ROOTS[root]}`,
      className: "scm-icon",
      onclick: () => refresh(root),
    });
  refreshButton.append(iconNode({ name: "refresh-cw" }));
  message.oninput = () => (commit.disabled = !canCommit(root));
  form.onsubmit = (e) => {
    e.preventDefault();
    committing.add(root);
    ask(root, "git_commit", { message: message.value });
  };
  return h(
    "section",
    { className: "scm-repo", dataset: { repo: root } },
    h(
      "h3",
      {},
      h("span", { textContent: ROOTS[root], dataset: { field: "title" } }),
      h("span", { className: "scm-branch", dataset: { field: "branch" } }),
      refreshButton,
    ),
    el("div", "scm-note"),
    h("ul", { className: "scm-files" }),
    form,
  );
}

/** True when `root` has changes and a message to commit them with. */
const canCommit = (root) =>
  !!repos[root]?.files.length &&
  !!(/** @type {HTMLInputElement} */ (section(root).querySelector("input")).value.trim());

/** A file row: its status letter, its name (click for the diff) and its Discard button. */
function fileRow(root, { path, status }) {
  const discard = h("button", {
    type: "button",
    className: "scm-icon",
    title: "Discard changes",
    ariaLabel: `Discard changes to ${path}`,
    dataset: { action: "discard" },
    onclick: () =>
      app.confirm(`Discard the changes to ${path}? This cannot be undone.`, () =>
        ask(root, "git_discard", { path }),
      ),
  });
  discard.append(iconNode({ name: "undo-2" }));
  return h(
    "li",
    { dataset: { path, status } },
    h("span", { className: "scm-letter", textContent: LETTERS[status] ?? "?", title: status }),
    h("button", {
      type: "button",
      className: "scm-name",
      textContent: path,
      title: path,
      dataset: { action: "diff" },
      onclick: () => ask(root, "git_diff", { path }),
    }),
    discard,
  );
}

/** Draw one repository from its newest status. */
function draw(root) {
  const box = section(root),
    r = repos[root];
  box.querySelector("[data-field=branch]").textContent = r?.branch ?? "";
  const note = /** @type {HTMLElement} */ (box.querySelector(".scm-note")),
    text = r?.error ?? (r && !r.files.length ? "No changes." : "");
  note.textContent = text;
  note.hidden = !text;
  box.querySelector(".scm-files").replaceChildren(...(r?.files ?? []).map((f) => fileRow(root, f)));
  // one repository holding both folders is listed once, under the workspace
  const same = !!repos.target?.same_as;
  section("target").hidden = same;
  section("workspace").querySelector("[data-field=title]").textContent = same
    ? `${ROOTS.workspace} (also the target)`
    : ROOTS.workspace;
  /** @type {HTMLFormElement} */ (box.querySelector("form")).hidden = !r?.files.length;
  /** @type {HTMLButtonElement} */ (box.querySelector("button[type=submit]")).disabled =
    !canCommit(root);
}

/** The newest status of a repository: draw it, and empty its message once its commit is in. */
function answered(ev) {
  repos[ev.root] = ev;
  if (!ev.files.length && committing.delete(ev.root))
    /** @type {HTMLInputElement} */ (section(ev.root).querySelector("input")).value = "";
  draw(ev.root);
}

/** Split a unified diff of a whole file into side-by-side rows `[left, right]` (null: no line). */
export function sideBySide(diff) {
  const lines = diff.split("\n"),
    start = lines.findIndex((l) => l.startsWith("@@")),
    rows = [];
  let removed = [],
    added = [];
  const flush = () => {
    for (let i = 0; i < Math.max(removed.length, added.length); i++)
      rows.push([removed[i] ?? null, added[i] ?? null]);
    removed = [];
    added = [];
  };
  for (const line of start < 0 ? [] : lines.slice(start + 1)) {
    if (line.startsWith("-")) removed.push(line.slice(1));
    else if (line.startsWith("+")) added.push(line.slice(1));
    else if (line.startsWith(" ")) {
      flush();
      rows.push([line.slice(1), line.slice(1)]);
    }
  }
  flush();
  return rows;
}

/** Show a file's diff in the dialog: old text left, new text right, changed lines marked. */
function showDiff({ path, diff, truncated }) {
  const rows = sideBySide(diff),
    cell = (text, kind) => h("td", { className: text === null ? "none" : kind, textContent: text });
  $("scm-diff-title").textContent = path;
  $("scm-diff-note").textContent = truncated
    ? "The diff is cut: the file is larger than the page shows."
    : rows.length
      ? ""
      : diff.includes("Binary files")
        ? "A binary file: there is no text to compare."
        : "Nothing to compare: the file is empty.";
  $("scm-diff-body").replaceChildren(
    ...rows.map(([left, right]) => {
      const same = left === right;
      return h("tr", {}, cell(left, same ? "" : "del"), cell(right, same ? "" : "add"));
    }),
  );
  $("scm-diff").showModal();
}

/**
 * Route a host event of this view: a repository's status, a file's diff, a saved file (its root's
 * status is out of date).
 */
export function event(ev) {
  if (ev.ev === "git_status") answered(ev);
  else if (ev.ev === "git_diff") showDiff(ev);
  else if (ev.ev === "file_saved") {
    refresh(ev.root);
    if (repos.target?.same_as) refresh("workspace");
  }
}

/** Wire the view: build both repositories' boxes and ask for their status whenever it shows. */
export function init(a) {
  app = a;
  $("scm-view").replaceChildren(...Object.keys(ROOTS).map(build));
  $("scm-diff-close").onclick = () => $("scm-diff").close();
  const placed = () => {
    section("workspace").hidden = !app.workspace();
  };
  placed();
  document.addEventListener("skyde-workspace", placed);
  document.addEventListener("skyde-view", (e) => e.detail.name === VIEW && (placed(), refresh()));
  // a new folder or host: the target repository is another one (a kernel state change is not)
  app.on((ev) => {
    if (ev.ev !== "state") return;
    const now = JSON.stringify([ev.target?.host, ev.cwd]);
    if (where === null) refresh();
    else if (now !== where) refresh("target");
    where = now;
  });
}
