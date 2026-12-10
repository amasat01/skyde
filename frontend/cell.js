// A cell: one self-contained DOM element (editor, output, buttons) that owns its output log; a
// plugin page moves it between its own slots. Created through `host.outputs.mount` (plugins.js)
// for each code cell of a plugin's document and kept by that page, so a cell keeps its output and
// editor state while the page rebuilds around it. Output events arrive through runtime.js;
// HTML/SVG outputs are sanitised (DOMPurify) because kernel output is untrusted. No S state.
import {
  EditorView,
  keymap,
  Prec,
  Compartment,
  StreamLanguage,
  r as rMode,
  julia as juliaMode,
  shell as shellMode,
  basicSetup,
  python,
  HighlightStyle,
  syntaxHighlighting,
  tags as t,
  highlightCode,
  Transaction,
} from "./vendor/codemirror.js";
import { AnsiUp } from "./vendor/ansi_up.js";
import { createStream, countLines, lastLines, MAX_LINES } from "./stream.js";
import DOMPurify from "./vendor/dompurify.js";

// syntax colours come from --hl-* tokens so a theme can restyle code; fixed set, the syntax colours
// never change
/** The syntax colours of a cell, as `--hl-*` tokens; the file editor uses the same. */
export const codeHighlight = HighlightStyle.define([
  { tag: t.keyword, color: "var(--hl-keyword)" },
  { tag: [t.string, t.special(t.string)], color: "var(--hl-string)" },
  { tag: [t.number, t.bool, t.null], color: "var(--hl-number)" },
  { tag: t.comment, color: "var(--hl-comment)", fontStyle: "italic" },
  { tag: [t.definition(t.variableName), t.function(t.variableName)], color: "var(--hl-func)" },
  { tag: [t.className, t.typeName], color: "var(--hl-type)" },
  // Markdown, for the file editor: headings, emphasis, links, code spans, list and quote marks
  { tag: t.heading, color: "var(--hl-func)", fontWeight: "700" },
  { tag: t.strong, fontWeight: "700" },
  { tag: t.emphasis, fontStyle: "italic" },
  { tag: [t.link, t.url], color: "var(--hl-type)", textDecoration: "underline" },
  { tag: t.monospace, color: "var(--hl-string)" },
  { tag: [t.list, t.processingInstruction], color: "var(--hl-keyword)" },
  { tag: t.quote, color: "var(--hl-comment)" },
]);
// Highlighting follows the cell's language (python by default; R, Julia and shell have CodeMirror
// legacy modes)
const MODES = {
  r: rMode,
  julia: juliaMode,
  bash: shellMode,
  sh: shellMode,
  shell: shellMode,
  zsh: shellMode,
};
const langExt = (l) =>
  MODES[String(l || "").toLowerCase()]
    ? StreamLanguage.define(MODES[String(l).toLowerCase()])
    : python();

/**
 * `code` coloured as a cell of language `lang` shows it, for static copies of a cell (previews and
 * exports): one <span> per line (its newline kept, so a <pre> shows the lines as they are), the
 * tokens inside as spans with the cell's highlight classes. The classes' rules are put in the page
 * once: a window that has no editor yet has not got them.
 */
export function codeLines(code, lang) {
  if (!document.getElementById("skyde-code-colours")) {
    const style = Object.assign(document.createElement("style"), { id: "skyde-code-colours" });
    style.textContent = codeHighlight.module?.getRules() ?? "";
    document.head.append(style);
  }
  const support = langExt(lang),
    parser = ("language" in support ? support.language : support).parser,
    lines = [document.createElement("span")];
  // a token with highlight classes is a span, plain text a text node; each goes on the open line
  const put = (text, classes) =>
    lines
      .at(-1)
      .append(
        classes
          ? Object.assign(document.createElement("span"), { className: classes, textContent: text })
          : text,
      );
  highlightCode(code, parser.parse(code), codeHighlight, put, () =>
    lines.push(document.createElement("span")),
  );
  for (const line of lines.slice(0, -1)) line.append("\n");
  return lines;
}
// display_id -> Set of elements showing it, so `update_display_data` can rewrite them in place
// display_id -> Set of elements showing it (pruned when their cell clears)
const displays = new Map();
// Jupyter-like per-cell buttons (inline SVG, no icon library).
// opening tag shared by the three icons
const SVG_16 = '<svg viewBox="0 0 16 16" aria-hidden="true">';
const ICON = {
  run: `${SVG_16}<path d="M4.5 3v10l8.5-5z" fill="currentColor"/></svg>`,
  stop: `${SVG_16}<rect x="4" y="4" width="8" height="8" rx="1" fill="currentColor"/></svg>`,
  clear:
    `${SVG_16}<path d="M3 4.5h10M6.5 4.5V3h3v1.5M4.5 4.5l.7 8.5h5.6l.7-8.5" fill="none" ` +
    `stroke="currentColor" stroke-width="1.4" stroke-linejoin="round"/></svg>`,
};
const RUN_TITLE = "Run (Shift+Enter runs and moves on; Ctrl+Enter or Cmd+Enter runs in place)";
const TOOLS =
  `<span class="tools">` +
  `<button class="run" aria-label="Run cell" title="${RUN_TITLE}">${ICON.run}</button>` +
  `<button class="stop" aria-label="Stop" ` +
  `title="Stop (interrupt the kernel; I, I with the cell selected)" disabled>` +
  `${ICON.stop}</button>` +
  `<button class="cmp" aria-label="Compare with the previous run" ` +
  `title="Compare with the previous run" aria-pressed="false" disabled>\u21c4</button>` +
  `<button class="clear" aria-label="Clear output" title="Clear output" disabled>` +
  `${ICON.clear}</button></span>`;
const RUN_TIME_SHOWN_MS = 4000; // how long the "123 ms" label stays visible after a run

// build the DOM for one Jupyter mime bundle: best image, else sanitised html, else plain text;
// registers it under its display id when it has one
function bundle(data, id, owned) {
  const el = document.createElement("div");
  const img = (mime) => {
    const i = document.createElement("img");
    i.src = `data:${mime};base64,${String(data[mime]).replace(/\s/g, "")}`;
    return i;
  };
  if (data["image/png"]) el.append(img("image/png"));
  else if (data["image/jpeg"]) el.append(img("image/jpeg"));
  else if (data["image/svg+xml"])
    el.innerHTML = DOMPurify.sanitize(data["image/svg+xml"], {
      USE_PROFILES: { svg: true, svgFilters: true },
    });
  else if (data["text/html"]) el.innerHTML = DOMPurify.sanitize(data["text/html"]);
  else {
    const p = document.createElement("pre");
    p.textContent = data["text/plain"] ?? "";
    el.append(p);
  }
  if (id) {
    (displays.get(id) || displays.set(id, new Set()).get(id)).add(el);
    owned?.add(id);
  }
  return el;
}

// element id fragment for the CSS view-transition-name, which must be an identifier
const safeId = (id) => id.replace(/[^\w-]/g, "_");

// DOM for the saved events of the previous run (the Compare toggle): text and errors as
// ANSI-coloured <pre>, rich outputs as bundles
function previousRunNodes(events) {
  return events
    .filter((e) => ["stream", "error", "display_data", "execute_result"].includes(e.type))
    .map((e) => {
      if (e.type === "stream" || e.type === "error") {
        const p = document.createElement("pre");
        const text =
          e.type === "stream"
            ? e.content.text
            : (e.content.traceback || [`${e.content.ename}: ${e.content.evalue}`]).join("\n");
        p.innerHTML = new AnsiUp().ansi_to_html(text);
        return p;
      }
      return bundle(e.content.data || {});
    });
}

// The CodeMirror editor of a cell. Run keys sit at the highest precedence so they beat CodeMirror's
// own Enter bindings.
function createEditorView({ parent, langExtension, onDocChanged, run, runAndAdvance }) {
  return new EditorView({
    parent,
    extensions: [
      basicSetup,
      langExtension,
      EditorView.lineWrapping,
      EditorView.updateListener.of((u) => u.docChanged && onDocChanged()),
      syntaxHighlighting(codeHighlight),
      Prec.highest(
        keymap.of([
          { key: "Shift-Enter", run: runAndAdvance },
          { key: "Mod-Enter", run }, // Cmd+Enter on macOS, Ctrl+Enter elsewhere
          { key: "Ctrl-Enter", run },
        ]),
      ),
    ],
  });
}

// the capped event log behind a cell's output: record(ev) appends, entries() reads, reset() empties
function createLog() {
  let log = [],
    logLines = 0; // the output events, capped like the DOM
  // Append an output event to the cell's saved log (what the sidecar stores), keeping at most
  // MAX_LINES lines of stream text. Rule 1: one single stream event bigger than the cap is cut to
  // its last MAX_LINES lines and every older stream event is dropped. Rule 2: otherwise the oldest
  // whole stream events are dropped while the total stays above the cap (never splitting an event).
  function record(ev) {
    log.push({ ...ev, ts: ev.ts ?? Date.now() });
    if (ev.type !== "stream") return;
    logLines += countLines(ev.content.text);
    const newest = log.at(-1);
    if (logLines > MAX_LINES && countLines(newest.content.text) >= MAX_LINES) {
      newest.content = { ...newest.content, text: lastLines(newest.content.text) };
      log = log.filter((e) => e === newest || e.type !== "stream");
      logLines = countLines(newest.content.text);
    }
    while (logLines > MAX_LINES) {
      const i = log.findIndex((e) => e.type === "stream"),
        n = countLines(log[i].content.text);
      if (logLines - n < MAX_LINES) break;
      log.splice(i, 1);
      logLines -= n;
    }
  }
  return { record, entries: () => log, reset: () => ((log = []), (logLines = 0)) };
}
// the <pre> of an error event: its traceback as coloured HTML
function errorNode(c) {
  const pre = document.createElement("pre");
  pre.className = "error";
  pre.innerHTML = new AnsiUp().ansi_to_html(
    (c.traceback || [`${c.ename}: ${c.evalue}`]).join("\n"),
  );
  return pre;
}

// An output area whose item has `fade-in` (slot[data-fade-in]) fades in over the entrance
// animations' 400 ms when its first output arrives; with reduced motion it just appears.
const fadeIn = (out) => {
  if (!out.closest(".slot[data-fade-in]") || matchMedia("(prefers-reduced-motion: reduce)").matches)
    return;
  out.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 400, easing: "ease-out" });
};
// The output half of a cell: the DOM inside `out` and the capped event log behind it (what the
// sidecar saves). Shares no state with the rest of the cell. onChange() fires after output is added
// or removed; onCleared() after clearDom() emptied it.
function createOutput(out, { onChange, onCleared }) {
  const owned = new Set(); // display ids shown in this cell
  const events = createLog();
  let pendingClear = false, // clear_output(wait=true): clear when the next output arrives
    stream = null; // the stream renderer currently appending to `out`, if any
  const add = (node) => {
    const first = !out.firstChild;
    if (pendingClear) {
      out.replaceChildren();
      pendingClear = false;
      stream = null;
    }
    out.append(node);
    if (first) fadeIn(out);
    onChange();
  };

  // stdout/stderr text goes into one capped <pre> per stream; a different stream or an intervening
  // display starts a new one
  function renderStream(c) {
    if (!(stream && stream.name === c.name && stream.pre.parentNode === out && !pendingClear)) {
      stream = createStream(c.name);
      add(stream.pre);
    }
    stream.feed(c.text);
  }

  // draw one output event: clear_output (possibly deferred until the next output, wait=true),
  // display updates, streams, errors, results
  function render({ type, content: c }) {
    if (type === "clear_output") {
      if (c.wait) pendingClear = true;
      else clearDom();
      return;
    }
    if (type === "update_display_data") {
      for (const old of displays.get(c.transient?.display_id) || [])
        old.replaceChildren(...bundle(c.data).childNodes);
      return;
    }
    if (type === "stream") return renderStream(c);
    stream = null;
    if (type === "error") {
      return add(errorNode(c));
    }
    add(bundle(c.data || {}, c.transient?.display_id, owned)); // display_data | execute_result
  }

  // remove the output from the DOM and forget its display ids
  function clearDom() {
    for (const id of owned) {
      const els = displays.get(id);
      if (els) {
        for (const e of els) if (out.contains(e)) els.delete(e);
        if (!els.size) displays.delete(id);
      }
    }
    owned.clear();
    out.replaceChildren();
    stream = null;
    pendingClear = false;
    onCleared();
    onChange();
  }
  return {
    record: events.record,
    render,
    clearDom,
    get log() {
      return events.entries();
    },
    resetLog: events.reset,
  };
}

// Compare: the previous run's output is kept in memory and shown above the new one while the toggle
// `button` is on. begin(events) keeps a finished run's events as the previous run; showIfOn() puts
// them above the output when Compare is on.
function compareToggle(out, button) {
  let prev = [],
    on = false;
  const box = document.createElement("div");
  box.className = "cmp-prev";
  const show = () => {
    const lbl = document.createElement("span");
    lbl.className = "lbl";
    lbl.textContent = "Previous run";
    box.replaceChildren(lbl, ...previousRunNodes(prev));
    out.prepend(box);
  };
  button.onclick = () => {
    on = !on;
    button.setAttribute("aria-pressed", String(on));
    if (on) show();
    else box.remove();
  };
  return {
    begin(events) {
      prev = events;
      button.disabled = !prev.length;
    },
    showIfOn() {
      if (on && prev.length) show();
    },
  };
}
// the cell's DOM shell: signal, bar with the run controls, editor host and output box
function cellShell(id) {
  const el = document.createElement("section");
  el.className = "cell";
  el.dataset.cell = id;
  el.dataset.status = "idle";
  el.dataset.style = "exhibit";
  el.style.viewTransitionName = "c-" + safeId(id);
  el.innerHTML =
    `<div class="signal"></div><div class="cell-bar"><span class="count">[ ]</span>` +
    `<span class="status"></span><span class="badge" hidden>Last run</span>` +
    `<span class="never" title="This cell shows code and is never run from the deck">` +
    `Not run live</span>` +
    `<span class="ms"></span><span class="spacer"></span>${TOOLS}</div>` +
    `<div class="editor"></div><div class="out"></div>`;
  return el;
}
// the "stale" marker shown when the code changed since its last successful run (hidden until then)
function staleMarker() {
  const stale = document.createElement("span");
  stale.className = "stale";
  stale.textContent = "stale";
  stale.title = "The code changed since its last successful run";
  stale.hidden = true;
  return stale;
}
// `fit=scale|scroll` (set on the slot by the page that mounts the cell): scale shrinks the output
// to its box, scroll leaves it scrollable (CSS)
function fitToSlot(out) {
  const refit = () => {
    const host = out.closest("[data-fit]");
    out.style.transform = "";
    if (host?.dataset.fit !== "scale") return;
    const s = Math.min(
      1,
      host.clientWidth / (out.scrollWidth || 1),
      host.clientHeight / (out.scrollHeight || 1),
    );
    if (s < 1) {
      out.style.transformOrigin = "0 0";
      out.style.transform = `scale(${s})`;
    }
  };
  new ResizeObserver(refit).observe(out);
}
// `highlight(lines)` for a cell: the given 1-based lines stay normal and the rest dim (null = all
// normal); CodeMirror may re-create line nodes, so it repaints when it does
function lineHighlighter(el, content) {
  let lit = null; // highlighted lines (a Set) or null
  const paint = () => {
    for (const [i, l] of el.querySelectorAll(".cm-line").entries())
      l.classList.toggle("dim", !!lit && !lit.has(i + 1));
  };
  new MutationObserver(() => lit && paint()).observe(content, { childList: true });
  return (lines) => {
    lit = lines;
    paint();
  };
}

/**
 * Create a cell. Callbacks: onRun(cell, advance), onStop(cell). The returned api owns the DOM
 * node, the editor and the output log.
 */
export function createCell({ id, onRun, onStop, lang }) {
  // The cell's shell: DOM, editor, run keys, stale marker, Compare, then `api` (the public object).
  // Output handling is in createOutput.
  let msTimer; // hides the run-time label a few seconds after a run
  const el = cellShell(id);
  const q = (s) => el.querySelector(s),
    out = q(".out");
  const output = createOutput(out, {
    onChange: () => {
      q(".clear").disabled = !out.firstChild;
    },
    onCleared: () => api.cached(false),
  });
  let locked = null,
    startCode = null,
    ranCode = null; // ranCode: the code of the last successful run in this session
  const stale = staleMarker();
  q(".badge").after(stale);
  const markStale = () => {
    stale.hidden = ranCode === null || ranCode === view.state.doc.toString();
  };
  fitToSlot(out);

  const run = () => {
    if (!locked) onRun(api);
    return true;
  };
  const langComp = new Compartment();
  el.dataset.lang = lang || "python";
  const view = createEditorView({
    parent: q(".editor"),
    langExtension: langComp.of(langExt(lang)),
    onDocChanged: markStale,
    run,
    runAndAdvance: () => {
      if (!locked) onRun(api, true);
      return true;
    },
  });
  q(".run").onclick = run;
  q(".stop").onclick = () => onStop?.(api);
  q(".clear").onclick = () => api.clear();
  const compare = compareToggle(out, q(".cmp"));
  const highlight = lineHighlighter(el, q(".cm-content"));
  const api = {
    id,
    el,
    /** The cell's language (the fence info): switches the highlighting. */
    setLang(l) {
      if ((l || "python") !== el.dataset.lang) {
        el.dataset.lang = l || "python";
        view.dispatch({ effects: langComp.reconfigure(langExt(l)) });
      }
    },
    /**
     * Put the output node back inside the cell (it sits in a slot only while a slide places
     * it with {output}).
     */
    home() {
      out.style.viewTransitionName = "";
      el.append(out);
    },
    /** Move the output node into a slide's {output} slot. */
    placeOut(slot) {
      out.style.viewTransitionName = "o-" + safeId(id);
      slot.append(out);
    },
    /**
     * The output node, wherever it sits: in the cell, in a slot of the slide on the stage, or in
     * the slot of a slide that has left the stage (placeOut moved it there; it comes home only
     * when the cell is mounted again).
     */
    get out() {
      return out;
    },
    get code() {
      return view.state.doc.toString();
    },
    /**
     * Put code from outside the editor in place (the deck's text, a sync from its source): not an
     * edit of this cell, so its undo never takes it back out.
     */
    set code(t) {
      view.dispatch({
        changes: { from: 0, to: view.state.doc.length, insert: t },
        annotations: Transaction.addToHistory.of(false),
      });
    },
    /** The output events of the last run (capped), as saved in the sidecar. */
    get log() {
      return output.log;
    },
    focus() {
      view.focus();
    },
    /** Highlight the given 1-based lines and dim the rest (null = all normal). */
    highlight,
    /**
     * Show saved outputs from the sidecar, greyed with a "Last run" badge until the cell
     * runs again.
     */
    restore(events) {
      output.resetLog();
      for (const ev of events) {
        output.record(ev);
        output.render(ev);
      }
      api.cached(true, events[0]?.ts);
    },
    cached(on, ts) {
      q(".badge").textContent =
        on && ts ? `Last run ${new Date(ts).toTimeString().slice(0, 5)}` : "Last run";
      q(".badge").hidden = !on;
      out.classList.toggle("cached", on);
      if (on) el.dataset.cached = "1";
      else delete el.dataset.cached;
    },
    /**
     * Disable running (kernel dead) with a reason shown as the Run button title; null re-
     * enables.
     */
    lock(reason) {
      locked = reason;
      q(".run").disabled = !!reason;
      q(".run").title = reason || RUN_TITLE;
    },
    start() {
      startCode = api.code;
      compare.begin(output.log.slice());
      api.clear();
      compare.showIfOn();
      q(".count").textContent = "[*]";
      q(".ms").textContent = "";
      q(".ms").classList.remove("on");
      api.status("running");
    },
    status(s) {
      el.dataset.status = s;
      q(".status").textContent =
        s === "timeout" ? `Stopped after ${el.dataset.timeout} s` : s === "idle" ? "" : s;
      q(".stop").disabled = s !== "running";
    },
    /** Empty the outputs and put the status strip (count, status, run time) back to "not run". */
    clear() {
      output.resetLog();
      output.clearDom();
      q(".count").textContent = "[ ]";
      q(".ms").classList.remove("on");
      api.status("idle");
    },
    /** Render and record one `output` event from the host. */
    output(ev) {
      if (ev.type === "clear_output" && !ev.content.wait) {
        output.resetLog();
      } else output.record(ev);
      output.render(ev);
    },
    /** Finish a run with the host's `done` event. */
    done({ status, count, ms }) {
      q(".count").textContent = `[${count ?? " "}]`;
      api.status(status);
      if (status === "ok" && startCode !== null) {
        ranCode = startCode;
        markStale();
      }
      const m = q(".ms");
      m.textContent = ms != null ? `${Math.round(ms)} ms` : "";
      m.classList.add("on");
      clearTimeout(msTimer);
      msTimer = setTimeout(() => m.classList.remove("on"), RUN_TIME_SHOWN_MS);
    },
  };
  return api;
}
