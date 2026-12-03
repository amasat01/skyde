// The deck's side of the kernel: running the deck's cells (one, this-and-below, and waiting for
// one), the deck's reaction to each connection state (cell locks, controls once per kernel, the
// cockpit, `:run: enter` cells), the events the deck owns (the share listener's and the phone
// remote's, addressed to the slides plugin; the cockpit's metrics; the outputs of its cells) and
// what the deck asks of the host's plot theming. Everything goes through host.kernel, which keeps
// the deck's cell ids bare.
import { host } from "./host.js";
import { kernelOf, sizeOf } from "./deck.js";
import { panelNow, setControl } from "./deckdoc.js";
import { $, cells, D, enterCellsRun, presenter, stage } from "./deckstate.js";
import { autorun, enqueueShow, nav, presentingNow } from "./nav.js";
import * as share from "./share.js";

/**
 * Run a deck cell on the kernel; answers its done status, or undefined when nothing started.
 * `advance` (Shift+Enter) then focuses the next cell on the slide. Refuses with a toast (not while
 * presenting: the cell keeps its cached output) when the host or kernel is not ready. A cell with
 * `:run: never` never starts, whatever asked (a key, a button, Run all, a control, `:run: enter`):
 * every route to a run ends here.
 */
export function run(c, advance) {
  const spec = D.deck.cells.find((x) => x.id === c.id);
  if (spec?.opts.run === "never") return;
  const say = (m) => {
    if (!presentingNow()) host.toast(m);
  }; // on stage nothing pops up: the cell keeps its cached output
  if (!host.kernel.open()) return say("Can't run: not connected to the host.");
  if (host.kernel.state().kernel === "dead") return say(host.kernel.deadMessage);
  if (!host.kernel.ready()) {
    if (!presentingNow()) {
      host.kernel.sheet(true);
      host.toast("Connect to a Python kernel first: choose the host and Python, then Connect.");
    }
    return;
  }
  // the cell's `:timeout:` seconds, written onto its element by slides.js mount() (NaN when unset:
  // no limit is sent)
  const timeout = parseFloat(c.el.dataset.timeout);
  const lang = spec?.lang;
  const status = host.kernel
    .run(c.code, { id: c.id, ...(timeout > 0 ? { timeout } : {}), lang })
    .catch((e) => (say(`Can't run: ${e.message}.`), "not run"));
  c.start();
  if (advance) {
    const slideCells = [...c.el.closest(".slide").querySelectorAll(".cell")],
      next = slideCells[slideCells.indexOf(c.el) + 1];
    if (next) cells.get(next.dataset.cell).focus();
    else /** @type {HTMLElement} */ (document.activeElement).blur();
  }
  return status;
}

/** Run a deck cell and resolve with its done status ("not run" when nothing started). */
export const runWait = async (id) => (await run(cells.get(id))) ?? "not run";

/**
 * "Run this and below": this cell and every later cell of the deck, in deck order; stops at the
 * first failure. Cells with `:run: never` are passed over, not counted as failures.
 */
export async function runFrom(id) {
  const specs = new Map(D.deck.cells.map((c) => [c.id, c]));
  const ids = [...specs.keys()];
  for (const k of ids.slice(ids.indexOf(id)))
    if (cells.has(k) && specs.get(k).opts.run !== "never" && (await runWait(k)) !== "ok") break;
}

/**
 * Pixels per CSS pixel for the figures the kernel draws: what the stage's scale and the screen's
 * ratio make of one stage pixel, at least 2 for a 4k deck, at most 4.
 */
function rasterRatio() {
  const scale = parseFloat($("viewport").style.getPropertyValue("--s")) || 1,
    floor = sizeOf(D.deck?.meta) === "4k" ? 2 : 1;
  return Math.min(4, Math.max(floor, Math.ceil(scale * devicePixelRatio)));
}

/** A connection state: lock the cells of a dead kernel, set controls once per ready kernel. */
function adoptState(s) {
  D.cockpit?.state(...host.kernel.look(s));
  for (const c of cells.values()) c.lock(s.kernel === "dead" ? host.kernel.deadMessage : null);
  if (!host.kernel.ready()) D.ctlSent = false;
  else if (!D.ctlSent) {
    D.ctlSent = true;
    host.outputs.applyControls(stage, (name, value) => setControl({ name, value, runs: [] }));
  }
  // a restart: the enter-cells run again
  if (["none", "starting"].includes(s.kernel)) enterCellsRun.clear();
  autorun();
}

// after a reconnect the host lists the cells it still runs; any deck cell shown as running that
// is not listed lost its run
function reconcile({ cells: pending }) {
  const live = new Set(pending);
  for (const c of cells.values())
    if (c.el.dataset.status === "running" && !live.has(c.id))
      c.done({ status: "lost", count: null, ms: null });
}

/** A phone remote's `next`, `prev` or `goto N`: applied here, by the main window's show. */
function remoteNav(ev) {
  if (presenter) return; // the remote exists only while a share runs, with or without a show
  const [c, n] = ev.cmd.split(" ");
  if (c === "goto") enqueueShow(+n - 1);
  else nav(c === "next" ? 1 : -1);
}

/** Hand the deck's kernel needs and reactions to the host; called once at boot. */
export function initDeckRun() {
  adoptState(host.kernel.state()); // the state the host already holds; later ones arrive as events
  host.kernel.on("state", adoptState);
  host.kernel.on("pending", reconcile);
  host.kernel.on("output", (ev) => cells.get(ev.cell)?.output(ev));
  host.kernel.on("done", (ev) => cells.get(ev.cell)?.done(ev));
  host.kernel.on("metrics", (ev) => {
    D.metrics = ev;
    D.cockpit?.metrics(ev);
  });
  host.events.on("share", (ev) => {
    D.cockpit?.share();
    share.event(ev);
  });
  host.events.on("remote_nav", remoteNav);
  host.kernel.document({
    envFile: () => D.deck?.meta.env_file,
    kernelKey: () => kernelOf(D.deck?.meta.kernel),
    // `plots: default` keeps matplotlib's own look; the presenter window sends no setup
    plotRatio: () =>
      !D.deck || presenter || D.deck.meta.plots === "default" ? null : rasterRatio(),
    panel: panelNow, // the deck's numbers over the template's
  });
  // the ratio follows the stage scale
  document.addEventListener("skyde-fit", host.kernel.refreshPlots);
}
