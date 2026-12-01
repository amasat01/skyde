#!/usr/bin/env node
// Edit a deck from a script or another tool with the same parser and edit functions the page uses
// (no second parser).
//   deck.mjs list <deck>                      slides and items as JSON
//   deck.mjs check <deck> [--order]           findings as JSON (warnings, and info: items on the
// pasteboard, reading order with --order); exit 1 on warnings only
//   deck.mjs edit <deck> <fn> '<json args>'   edit.js function with (text, ...args); writes the
// file atomically
import { readFileSync, writeFileSync, renameSync, statSync, chmodSync } from "node:fs";
import { dirname, join } from "node:path";
import { parse, itemId, items, place } from "../plugins/slides/page/deck.js";
import { check } from "../plugins/slides/page/a11y.js";
import * as E from "../plugins/slides/page/edit.js";
import * as colour from "../frontend/colour.js";
import { setHost } from "../plugins/slides/page/host.js";

// the deck modules reach the host's colour maths through the host API's UI kit; the CLI is their
// host here and offers only that
setHost({ ui: { colour } });

const die = (msg) => {
  console.error(msg);
  process.exit(2);
};

function list(text) {
  const d = parse(text);
  return {
    keys: d.meta,
    cells: d.cells.map((c) => ({ id: c.id, lang: c.lang })),
    slides: d.slides.map((sl, index) => ({
      index,
      title: E.titleOf(text, index),
      layout: sl.layout,
      keys: sl.meta,
      notes: sl.notes,
      items: items(sl).map((it) => ({
        id: itemId(it),
        kind: it.type,
        rect: place(it),
        attrs: it.opts,
      })),
    })),
  };
}

function edit(file, text, fn, raw) {
  if (!E.FNS.includes(fn)) die(`unknown function "${fn}"; one of ${E.FNS.join(", ")}`);
  let args;
  try {
    args = raw ? JSON.parse(raw) : [];
  } catch (e) {
    die(`args must be JSON: ${e.message}`);
  }
  if (!Array.isArray(args)) args = [args];
  const res = E[fn](text, ...args),
    next = typeof res === "string" ? res : res.text;
  const ids = (t) => new Set(Object.values(parse(t).slides).flatMap((sl) => items(sl).map(itemId))),
    had = ids(text);
  const tmp = join(dirname(file), `.deck-${process.pid}.tmp`);
  writeFileSync(tmp, next);
  chmodSync(tmp, statSync(file).mode);
  renameSync(tmp, file);
  return { ok: true, changed: next !== text, ids: [...ids(next)].filter((i) => !had.has(i)) };
}

const [cmd, file, fn, raw] = process.argv.slice(2).filter((a) => a !== "--order");
if (!cmd || !file) die("usage: deck.mjs list|check <deck> | edit <deck> <fn> '<json args>'");
const text = readFileSync(file, "utf8");
try {
  if (cmd === "list") console.log(JSON.stringify(list(text), null, 2));
  else if (cmd === "check") {
    const w = check(text, process.argv.includes("--order"));
    console.log(JSON.stringify(w, null, 2));
    process.exit(w.some((x) => x.warning) ? 1 : 0);
  } else if (cmd === "edit") console.log(JSON.stringify(edit(file, text, fn, raw)));
  else die(`unknown command "${cmd}"`);
} catch (e) {
  die(e.message);
}
