// The Search view: one query over the plugins' own sources (a deck's slide text, notes and code)
// and over the files of each Explorer root (the host's search_files). A plugin's source answers
// its groups of hits and each hit goes where it points; a file hit opens the file in the editor at
// the line. Wired by main.js (init), given sources by plugins.js (source) and fed `search` events
// by runtime.js (event).
import { el } from "./dom.js";
import { fileRef, TARGET, WORKSPACE } from "./files.js";
import { $ } from "./state.js";

const ROOT_LABELS = { [WORKSPACE]: "Workspace files", [TARGET]: "Target folder files" };
const SNIPPET_MAX = 160; // characters of a matching line shown

let app; // hooks from main.js: {send, workspace, openFile}
const sources = new Map(); // plugin id -> {label, find}: the plugins' own searches
let generation = 0; // numbers the searches, so a late reply of an older one is dropped

// a result row: a button with its snippet, cut to SNIPPET_MAX (and the line number for a file)
function row(label, snippet, onclick) {
  const b = Object.assign(el("button", "sr-hit"), { type: "button", onclick });
  b.append(el("span", "sr-n", label), el("span", "sr-t", snippet.slice(0, SNIPPET_MAX)));
  return b;
}

// a titled group of rows
function group(title, rows, cls = "sr-group") {
  const box = el("section", cls);
  box.append(el("h3", "", title), ...rows);
  return box;
}

// a plugin source's groups for the query, each titled with its count of hits
const sourceGroups = (find, q, matchCase) =>
  find(q, matchCase).map(({ title, hits }) =>
    group(
      `${title} (${hits.length})`,
      hits.map((hit) => row("", hit.snippet, hit.show)),
    ),
  );

// the matches of one root, grouped by file
function fileGroups(ev) {
  const byFile = new Map();
  for (const m of ev.matches)
    byFile.set(m.path, [
      ...(byFile.get(m.path) || []),
      row(String(m.line), m.text.trim(), () =>
        app.openFile({ ...fileRef(ev.root, m.path), line: m.line }),
      ),
    ]);
  const groups = [...byFile].map(([path, hits]) => group(`${path} (${hits.length})`, hits));
  if (ev.truncated) groups.push(el("p", "sr-more", "More matches than shown: narrow the query."));
  return groups;
}

// put `groups` under a heading in the results; `root` keeps the heading in a fixed order
function show(order, title, groups) {
  const box = $("sr-results");
  let mine = box.querySelector(`[data-order="${order}"]`);
  if (!mine) {
    mine = el("section", "sr-root");
    mine.dataset.order = order;
    box.append(mine);
    /** @type {HTMLElement[]} */ ([...box.children])
      .sort((a, b) => Number(a.dataset.order) - Number(b.dataset.order))
      .forEach((c) => box.append(c));
  }
  mine.replaceChildren(
    el("h2", "", title),
    ...(groups.length ? groups : [el("p", "sr-none", "No results")]),
  );
}

/** Run the query in the field over the deck and the roots; an empty query clears the results. */
function run() {
  const q = $("sr-q").value,
    matchCase = $("sr-case").getAttribute("aria-pressed") === "true";
  generation++;
  $("sr-results").replaceChildren();
  if (!q) return;
  // the plugins' sources come first, in the order they were given, below the roots' orders 1, 2
  [...sources.values()].forEach(({ label, find }, i) =>
    show(i / sources.size, label, sourceGroups(find, q, matchCase)),
  );
  for (const [order, root] of [
    [1, WORKSPACE],
    [2, TARGET],
  ]) {
    if (root === WORKSPACE && !app.workspace()) continue;
    show(order, ROOT_LABELS[root], []);
    const target = fileRef(root, "").target;
    app.send({
      op: "search_files",
      root,
      q,
      case: matchCase,
      tag: `search:${generation}:${root}`,
      ...(root === TARGET ? { target } : {}),
    });
  }
}

/** Route a host `search` event of the current query to its root's results; true when ours. */
export function event(ev) {
  const [, gen, root] = (ev.tag || "").split(":");
  if (ev.ev !== "search" || !ev.tag?.startsWith("search:")) return false;
  if (Number(gen) === generation)
    show(root === WORKSPACE ? 1 : 2, ROOT_LABELS[root], fileGroups(ev));
  return true;
}

/**
 * Plugin `plugin`'s own search, shown under `label` (a second call replaces it): `find(query,
 * matchCase)` answers `[{title, hits: [{snippet, show()}]}]`, and a click on a hit runs its `show`.
 */
export function source(plugin, label, find) {
  sources.set(plugin, { label, find });
}

/** Wire the query field and the case toggle. `a` = {send, workspace, openFile}. */
export function init(a) {
  app = a;
  $("sr-form").onsubmit = (e) => {
    e.preventDefault();
    run();
  };
  $("sr-case").onclick = (e) => {
    /** @type {HTMLElement} */ (e.currentTarget).setAttribute(
      "aria-pressed",
      String(/** @type {HTMLElement} */ (e.currentTarget).getAttribute("aria-pressed") !== "true"),
    );
    run();
  };
  document.addEventListener("skyde-view", (e) => e.detail.name === "search" && $("sr-q").focus());
}
