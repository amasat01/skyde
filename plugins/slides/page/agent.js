// The slides plugin's page tools (its manifest declares them; the host answers the agents' calls
// with them): they run in the page, on the page's own parser (deck.js), edit functions (edit.js),
// undo history and serialised save, so an agent's edit shows live, is one undo step and cannot
// clash with unsaved page edits. index.js hands them the hooks.
import { parse, itemId, items } from "./deck.js";
import * as E from "./edit.js";
import { check } from "./a11y.js";

// slide-level edits renumber anonymous blocks, so they are named first, as the menus do
const RENUMBERING = new Set(["addSlide", "duplicateSlide", "deleteSlide", "moveSlide"]);

function slideAt(a, index) {
  const slides = parse(a.text()).slides;
  if (!(index >= 0 && index < slides.length))
    throw new Error(`there is no slide ${index}: the deck has ${slides.length}, from index 0`);
  return slides[index];
}

const outline = (a) =>
  parse(a.text()).slides.map((sl, i) => ({
    index: i,
    title: E.titleOf(a.text(), i),
    items: items(sl).map((it) => ({ id: itemId(it), type: it.type })),
  }));

function readSlide(a, { index }) {
  const sl = slideAt(a, index);
  return {
    index,
    markdown: a.text().slice(sl.span.h, sl.span.e),
    items: items(sl).map((it) => ({ id: itemId(it), type: it.type, attrs: it.opts })),
  };
}

// one undo step through the page's edit path, then the page's serialised save
async function editDeck(a, { fn, args = [] }) {
  if (!E.FNS.includes(fn)) throw new Error(`unknown function "${fn}"; one of ${E.FNS.join(", ")}`);
  const refused = a.edit((text) => {
    const res = E[fn](text, ...args);
    return typeof res === "string" ? res : res.text;
  }, RENUMBERING.has(fn));
  if (refused) throw new Error(refused);
  await a.save();
  return { slides: parse(a.text()).slides.length };
}

const checkDeck = (a, { order }) => check(a.text(), order);

function needCell(a, id) {
  if (!a.hasCell(id)) throw new Error(`there is no cell "${id}" in the deck`);
}

async function runCell(a, { id }) {
  needCell(a, id);
  if (!a.kernelReady()) throw new Error("the kernel is not connected: connect it in the app");
  const status = await a.runWait(id);
  return { status, outputs: a.outputs(id) };
}

const readOutputs = (a, { id }) => (needCell(a, id), { outputs: a.outputs(id) });

/**
 * The page tools `{<tool name>: (args) -> value}` of the page half. Hooks `a`: text() the deck as
 * shown, edit(fn, ids) the page's edit path (returns the reason when it refuses), save() the
 * serialised save, hasCell(id), kernelReady(), runWait(id) the cell's done status, outputs(id) the
 * cell's stored output events. Cell ids are the deck's own.
 */
export function pageTools(a) {
  return {
    list: () => outline(a),
    read: (args) => readSlide(a, args),
    edit: (args) => editDeck(a, args),
    check: (args) => checkDeck(a, args),
    run: (args) => runCell(a, args),
    outputs: (args) => readOutputs(a, args),
  };
}
