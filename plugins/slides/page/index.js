// The slides product's page entry (the plugin's page/index.js): the deck's boot and wiring. The
// host links the manifest's stylesheets and imports this module, then calls start(host): in the
// main window it wires the editor, the presenting UI, the deck's ribbon and keys, draft recovery,
// the agent, export, and the deck's parts of the host's search and code editor, then loads the
// deck. In the presenter window (the plugin window slides.presenter) it mounts the cockpit view
// (deckview.js). Modules never import this file. Reads/writes D.cur, D.beat, D.stepsHere,
// D.typedAt.
// first: the deck's markup exists before any deck module looks an element up
import "./deckparts.js";
import { pageTools } from "./agent.js";
import { parse } from "./deck.js";
import {
  bake,
  clearMedia,
  deckDocument,
  edit,
  incFiles,
  load,
  markDirty,
  redo,
  save,
  titlesOf,
  undo,
} from "./deckdoc.js";
import { initDeckKeys, openPresenter, toggleOverlay } from "./deckkeys.js";
import { deckCommands } from "./deckribbon.js";
import { initDeckRun, run, runFrom, runWait } from "./deckrun.js";
import * as decks from "./decks.js";
import { $, cells, chan, D, presenter, root, slides, stage, startWindow } from "./deckstate.js";
import { host, setHost } from "./host.js";
import * as deckview from "./deckview.js";
import { initDraft } from "./draft.js";
import { findAll, insertBlock, newId } from "./edit.js";
import { pbSync } from "./editcore.js";
import * as editor from "./editor.js";
import { initZoom } from "./editzoom.js";
import * as embed from "./embed.js";
import { initExport } from "./export.js";
import { expand } from "./include.js";
import {
  enqueueShow,
  fit,
  nav,
  posText,
  presentingNow,
  show,
  slideFromHash,
  stepsOn,
} from "./nav.js";
import * as prepare from "./prepare.js";
import { enterPresenting, initPresent, timers } from "./present.js";
import { stepCount } from "./slides.js";
import { initTheme } from "./theme.js";

// summary slide tiles: a click while presenting jumps to that section's slide
stage.addEventListener("click", (e) => {
  const t = presentingNow() && /** @type {Element} */ (e.target).closest(".summary [data-i]");
  if (t) enqueueShow(+t.dataset.i);
});
// the viewport's own size changes with the window, the panes, the notes and the ribbon; a zoom
// change asks for a refit too
new ResizeObserver(() => fit()).observe($("viewport"));
document.addEventListener("skyde-zoom", fit);

// --- wiring

stage.addEventListener("click", (e) => {
  const c = cells.get(
    /** @type {Element} */ (e.target).closest(".runb")?.parentElement.dataset.output,
  );
  if (c) run(c);
}); // the ▶ on an output box
addEventListener("hashchange", () => show(slideFromHash()));

// The editor and the "mark dirty after a keystroke" listener.
function wireEditor() {
  editor.init(
    {
      titles: () => titlesOf(D.deck.slides),
      deck: () => D.deck,
      text: bake,
      runCell: (id) => cells.has(id) && run(cells.get(id)),
      runFrom,
      clearCell: (id) => cells.get(id)?.clear(),
      cur: () => D.cur,
      count: () => slides.length,
      show: (n) => show(n),
      edit,
      toast: host.toast,
      confirm: host.confirm,
      codes: () => new Map([...cells].map(([id, c]) => [id, c.code])),
      undo,
      redo,
    },
    stage,
  );
  let typing;
  document.addEventListener("input", () => {
    D.typedAt = Date.now();
    clearTimeout(typing);
    typing = setTimeout(markDirty, 100);
  }); // after the editor has applied the keystroke
}

// Read-only accessors the presenting UI polls (they must stay getters: the values change as the
// show advances).
const showPosition = {
  get index() {
    return D.cur;
  },
  get count() {
    return slides.length;
  },
  get step() {
    return D.beat;
  },
  get steps() {
    return stepCount(slides[D.cur].el);
  },
};

// The presenting UI (bar, laser, cockpit, overlays): plain hook functions over S, plus the position
// accessors above.
function wirePresent() {
  const hooks = {
    deckText: bake,
    openPresenter,
    toast: host.toast,
    shareDefault: () => D.deck.meta.share,
    toggleGauges: toggleOverlay,
    confirm: host.confirm,
    next: () => nav(1),
    prev: () => nav(-1),
    stepsOn,
    edit,
    titles: () => titlesOf(D.deck.slides),
    loop: () => D.deck.meta.loop,
    goto: enqueueShow,
    runCell: (id) => cells.has(id) && run(cells.get(id)),
    // source order, hidden cells too
    runSlide: () =>
      D.deck.slides[D.cur].cells.forEach((c) => cells.has(c.id) && run(cells.get(c.id))),
    clearCell: (id) => cells.get(id)?.clear(),
  };
  Object.defineProperties(hooks, Object.getOwnPropertyDescriptors(showPosition));
  initPresent(hooks);
  // the only test hook (`app` takes stand-ins such as `deckText`)
  window.__skydeTest = { present: (mode = "off") => enterPresenting(mode), timers, app: hooks };
}

/** The line of `text` that holds offset `at`, trimmed: a search hit's snippet. */
function lineAt(text, at) {
  const from = text.lastIndexOf("\n", at - 1) + 1,
    to = text.indexOf("\n", at);
  return text.slice(from, to < 0 ? undefined : to).trim();
}

/**
 * The deck's matches of `query` (slide text, notes and code) for the host's Search view: one group
 * per slide; a hit brings the Deck forward on its slide.
 */
function deckMatches(query, matchCase) {
  const text = bake(),
    titles = titlesOf(D.deck.slides),
    bySlide = new Map();
  for (const m of findAll(text, query, matchCase)) {
    const hit = {
      snippet: lineAt(text, m.s),
      show() {
        host.views.show();
        show(m.slide);
      },
    };
    bySlide.set(m.slide, [...(bySlide.get(m.slide) ?? []), hit]);
  }
  return [...bySlide].map(([slide, hits]) => ({
    title: `Slide ${slide + 1}${titles[slide] ? `: ${titles[slide]}` : ""}`,
    hits,
  }));
}

// The main window's deck: its hooks into the host modules and every deck module's wiring.
function wireDeck() {
  initDeckKeys();
  host.search.source("Deck", deckMatches);
  host.editor.onInsert((code) =>
    edit((t) =>
      insertBlock(t, D.cur, {
        kind: "cell",
        rect: { x: 10, y: 30, w: 50, h: 35 },
        content: code,
        id: newId(t, "cell"),
      }),
    ),
  );
  embed.init({ edit: (fn) => edit(fn) });
  decks.init({
    toast: host.toast,
    confirm: host.confirm,
    dirty: () => !$("dirty").hidden,
    reload: async () => {
      D.cur = -1;
      history.replaceState(null, "", location.pathname + location.search);
      await load();
    },
  });
  prepare.init({
    isOpen: host.kernel.open,
    ready: host.kernel.ready,
    connect: host.kernel.connect,
    cellIds: () => [...new Set(D.deck.cells.map((c) => c.id))],
    save,
    present: enterPresenting,
    runCell: runWait,
    gpus: () => D.metrics?.gpus?.length || 0,
    themeError: () => D.themeError,
    media: () => host.kernel.state().media,
  });
  $("present").onclick = () => {
    host.kernel.sheet(false);
    enterPresenting();
  };
  wireEditor();
  wirePresent();
  initZoom();
  // each cell on its own: Map.forEach would pass the cell's id as `run`'s `advance`
  // in the deck's order: `cells` keeps a cell added by an edit after the older ones; run() itself
  // leaves out a cell with `:run: never`
  const runEvery = () => D.deck?.cells.forEach((spec) => run(cells.get(spec.id)));
  // every Run all route (ribbon, Kernel view, Restart and run all) ends here, so the deck key
  // `run_all: confirm` guards them all with one question
  const runAll = () =>
    D.deck?.meta.run_all === "confirm"
      ? host.confirm("Run every cell of this deck?", runEvery)
      : runEvery();
  host.kernel.onRunAll(runAll); // the Kernel view's Run all
  const clearAll = () => {
    cells.forEach((c) => c.clear());
    clearMedia();
  };
  host.kernel.onClearAll(clearAll); // and its Clear all outputs
  const commands = deckCommands({
    presenter: openPresenter,
    runAll,
    restartAndRunAll: host.kernel.restartAndRunAll,
    clearAll,
  });
  initDraft({
    text: bake,
    saved: () => deckDocument()?.savedText ?? "",
    path: () => $("file").textContent,
    version: () => deckDocument()?.hash ?? null,
    restore: (t) => {
      edit(() => t, null, undefined, null, true);
      for (const c of parse(t).cells)
        if (cells.has(c.id) && cells.get(c.id).code !== c.code) cells.get(c.id).code = c.code;
      markDirty();
    },
  }); // live cells keep their own code, so set it too
  initExport({
    handleRequest: host.pageRequests.handle,
    saveDeck: () => ($("dirty").hidden ? undefined : save(true)),
    logs: () =>
      Object.fromEntries([...cells].filter(([, c]) => c.log.length).map(([id, c]) => [id, c.log])),
    text: () => expand(bake(), incFiles, $("file").textContent).text,
    toast: host.toast,
    outFor: (id) =>
      cells.get(id)?.el.querySelector(".out") || stage.querySelector(`[data-output="${id}"] .out`),
  });
  // the deck loads once its view is mounted (plugins.js), so its keys work from the first slide
  host.ready().then(load);
  const tools = pageTools({
    text: () => expand(bake(), incFiles, $("file").textContent).text,
    edit,
    save: () => save(true),
    hasCell: (id) => cells.has(id),
    kernelReady: host.kernel.ready,
    runWait,
    outputs: (id) => cells.get(id).log,
  });
  return { tools, commands };
}

/** Wire the channel to the other window and the refit of the slide (or cockpit) on a resize. */
function wireWindow() {
  // the other window's message: {nav} (presenter asks the main window to step) or {slide, step,
  // steps} (main window announces where it is)
  chan.onmessage = ({ data: m }) => {
    if (m.nav) {
      if (!presenter) nav(m.nav);
      return;
    }
    D.stepsHere = m.steps || 0;
    if (m.slide === D.cur && presenter) {
      D.beat = m.step || 0;
      D.cockpit.render(slides, D.cur, D.beat, D.stepsHere);
      $("pv-pos").textContent = posText(D.cur, D.stepsHere);
    } else show(m.slide, true, false, m.step || 0);
  };
  // refit, and redraw the cockpit's previews at their new size
  new ResizeObserver(() => {
    fit();
    if (D.cockpit && slides.length)
      D.cockpit.render(
        slides,
        D.cur,
        D.beat,
        presenter ? D.stepsHere : stepCount(slides[D.cur].el),
      );
  }).observe($(presenter ? "pv-cur" : "viewport"));
}

/**
 * The slides plugin's page half: keeps the host API and opens the window channel, then wires the
 * main window's deck; the presenter window's cockpit is its view `presenter` (deckview.js).
 */
export function start(api) {
  setHost(api);
  startWindow(api);
  wireWindow();
  // the deck root's classes (pasteboard, presenting, rulers, ...) and the host's body classes
  // (its chrome hidden or shown) change how much room the stage has: refit on any of them; the
  // host hears whether the deck presents
  const refit = new MutationObserver(() => {
    if (!presenter) pbSync();
    host.context.set("presenting", root.classList.contains("presenting"));
    fit();
  });
  for (const node of [document.body, root])
    refit.observe(node, { attributes: true, attributeFilter: ["class"] });
  initTheme();
  initDeckRun();
  fit();
  // a plugin window (the presenter's too) shows one view of a plugin: no deck, no page tools and
  // no ribbon commands
  return { ...deckview.start(), ...(host.windowName ? {} : wireDeck()) };
}
