// Stream text as a capped list of line spans, with Jupyter's carriage-return overwrite (progress
// bars end as one line). Used by cell.js for stdout/stderr output. ANSI colour codes are converted
// by the vendored ansi_up. The cap keeps a runaway print loop from growing the DOM without bound.
// No S state.
import { AnsiUp } from "./vendor/ansi_up.js";

/**
 * Most lines kept in the DOM per stream; older lines are dropped and counted in a "N earlier
 * lines hidden" note.
 */
export const MAX_LINES = 5000;

/** Number of line breaks in `text` (the unit of the cap). */
export const countLines = (text) => (text.match(/\n/g) || []).length;

/** Keep only the last `max` lines of `text` (a trailing partial line counts as one). */
export const lastLines = (text, max = MAX_LINES) =>
  text
    .split("\n")
    .slice(-(max + 1))
    .join("\n");

/**
 * A <pre> that renders one stream (stdout or stderr). feed(text) appends; only the last
 * MAX_LINES lines stay in the DOM.
 */
export function createStream(name) {
  const pre = document.createElement("pre");
  pre.className = name;
  const ansi = new AnsiUp();
  const lines = []; // finished lines: {span, nl}
  let hidden = 0,
    note = null,
    raw = "",
    overwrite = false,
    cur = null;

  const startLine = () => {
    cur = document.createElement("span");
    pre.append(cur);
    raw = "";
    overwrite = false;
  };
  const paint = () => {
    cur.innerHTML = ansi.ansi_to_html(raw);
  };
  const updateNote = () => {
    if (!note) {
      note = document.createElement("span");
      note.className = "more";
      pre.prepend(note);
    }
    note.textContent = `${hidden} earlier lines hidden`;
  };
  const finishLine = () => {
    paint();
    const nl = document.createTextNode("\n");
    pre.append(nl);
    lines.push({ span: cur, nl });
    startLine();
    if (lines.length >= MAX_LINES) {
      const old = lines.shift();
      old.span.remove();
      old.nl.remove();
      hidden++;
      updateNote();
    }
  };
  // A chunk with more line breaks than the cap would only be trimmed again: skip its head up front.
  const skipHead = (text) => {
    const breaks = countLines(text);
    if (breaks <= MAX_LINES) return text;
    let at = 0;
    for (let n = 0; n < breaks - MAX_LINES; n++) at = text.indexOf("\n", at) + 1;
    hidden += breaks - MAX_LINES + lines.length;
    for (const l of lines) {
      l.span.remove();
      l.nl.remove();
    }
    lines.length = 0;
    raw = "";
    overwrite = false;
    updateNote();
    return text.slice(at);
  };

  startLine();
  return {
    pre,
    name,
    /** Append text; "\n" ends a line, a lone "\r" makes the next text replace the current line. */
    feed(text) {
      const parts = skipHead(text).split(/(\r\n|\n|\r)/);
      for (let i = 0; i < parts.length; i++) {
        const p = parts[i];
        if (i % 2 === 0) {
          if (p) {
            raw = overwrite ? p : raw + p;
            overwrite = false;
          }
        } else if (p === "\r") overwrite = true;
        else finishLine();
      }
      paint();
    },
  };
}
