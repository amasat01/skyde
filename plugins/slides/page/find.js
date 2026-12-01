// Find and replace on the stage: matches come from the deck SOURCE (edit.js findAll: titles, text,
// notes, cell code), and are marked on the rendered stage with CSS custom highlights. Imported by
// editor.js, which owns the #find bar. Module state: matches (the matches) and matchIndex (the
// current index). Replace goes through app.edit, i.e. one undo step.
import { $ } from "./deckstate.js";
import * as E from "./edit.js";
import { app, stage } from "./editcore.js";

const findQuery = () => $("find-q").value;
/**
 * Re-run the search for the #find-q text. `keep` keeps the current match index (after a
 * replace); otherwise it jumps to the first match at or after the current slide.
 */
export function findRun(keep) {
  matches = findQuery() ? E.findAll(app.text(), findQuery()) : [];
  matchIndex = keep
    ? Math.min(matchIndex, Math.max(0, matches.length - 1))
    : Math.max(
        0,
        matches.findIndex((m) => m.slide >= app.cur()),
      );
  $("find-n").textContent = matches.length
    ? `${matchIndex + 1} / ${matches.length}`
    : findQuery()
      ? "No match"
      : "";
  mark();
}
/**
 * Paint the CSS highlights for every occurrence on the visible stage; the current match is drawn
 * stronger. Matches are numbered in reading order, so the DOM ranges are sorted the same way.
 */
function mark() {
  // the CSS highlights: every occurrence on the stage, the current one stronger
  CSS.highlights?.delete("find");
  CSS.highlights?.delete("find-cur");
  const q = findQuery().toLowerCase();
  if (!q || $("find").hidden || !CSS.highlights) return;
  const rs = [],
    w = document.createTreeWalker(stage, NodeFilter.SHOW_TEXT);
  for (let n; (n = w.nextNode());)
    for (
      let i = n.data.toLowerCase().indexOf(q);
      i >= 0;
      i = n.data.toLowerCase().indexOf(q, i + q.length)
    ) {
      const r = new Range();
      r.setStart(n, i);
      r.setEnd(n, i + q.length);
      rs.push(r);
    }
  const at = (r) => r.getBoundingClientRect();
  // reading order, as the matches are numbered
  rs.sort((a, b) => at(a).top - at(b).top || at(a).left - at(b).left);
  CSS.highlights.set("find", new Highlight(...rs));
  const m = matches[matchIndex],
    k = m ? matches.slice(0, matchIndex).filter((x) => x.slide === m.slide).length : 0;
  if (m?.slide === app.cur() && rs[k]) CSS.highlights.set("find-cur", new Highlight(rs[k]));
}
/** Show the find bar; `rep` also shows the replace controls. */
export function findOpen(rep) {
  $("find").hidden = false;
  $("find-r").hidden = $("find-one").hidden = $("find-all").hidden = !rep;
  $(rep ? "find-r" : "find-q").focus();
  if (!rep) $("find-q").select();
  findRun();
}
/**
 * Step to the next (d = 1) or previous (d = -1) match, wrapping; switches slide when the match
 * is elsewhere.
 */
export function findGo(d) {
  if (!matches.length) return;
  matchIndex = (matchIndex + d + matches.length) % matches.length;
  $("find-n").textContent = `${matchIndex + 1} / ${matches.length}`;
  matches[matchIndex].slide === app.cur() ? mark() : app.show(matches[matchIndex].slide);
}
/** Replace the current match, or all matches when `all`, as a single edit. */
export function findReplace(all) {
  const ms = all ? matches : matches.slice(matchIndex, matchIndex + 1);
  if (ms.length) {
    app.edit((t) => E.replaceMatches(t, ms, $("find-r").value));
    findRun(true);
  }
}
/** Hide the find bar and clear the highlights. */
export const findClose = () => {
  $("find").hidden = true;
  mark();
};

// the current matches (edit.js findAll results) and the index of the current one
let matches = [],
  matchIndex = 0;
