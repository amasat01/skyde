// Presenting mode: fullscreen, idle cursor, bottom bar, context menu, laser pointer, grid / find /
// help overlays, rehearsal timing and the in-window cockpit. index.js hands in `app`
// (initPresent; the app API: index, count, step, steps, next, prev, goto, runCell, edit, ...) and
// keys.js calls key() / menuKey(). Everything goes through `app`; no S state is read here. Laser,
// zoom and ink are mirrored to the presenter window on the host channel `laser`
// (presenter.js).
import { parse } from "./deck.js";
import { setSlideKeys } from "./edit.js";
import { preview, slideTitle } from "./slides.js";
import { zoomOff, zoomToggle } from "./zoom.js";
import {
  initShare,
  askPresentMode,
  push,
  running as shareRunning,
  start as shareStart,
  stop as shareStop,
} from "./share.js";
import { toggleRecord, recording } from "./rec.js";
import { initInk, inkTool, inkDown, inkSlide, inkClear, inkEnd, inkKeep } from "./ink.js";
import { host } from "./host.js";
import { $, D, root } from "./deckstate.js";
/** Idle-cursor and control-bar timeouts in ms (tests shorten them). */
export const timers = { idle: 2000, bar: 2500 };
const JUMP_DIGITS_MS = 3000, // typing a slide number: digits older than this are forgotten
  BAR_REVEAL_PX = 80; // the pointer this close to the bottom edge reveals the control bar
const reduced = () => matchMedia("(prefers-reduced-motion: reduce)").matches;
let chan; // the laser channel to the presenter window (pointer, zoom, ink), opened by initPresent
// app: the app API; laserOn: laser pointer active; idleT/barT: timers hiding the cursor / bar;
// bar/menu/dot/trail/side/over: the control bar, context menu, laser dot and trail, cockpit sidebar
// and the one open overlay; num/numT: slide number being typed; loopT: `loop:` timer; rehearsal:
// rehearsal state (ms per slide) or null; showStartedAt/slideStartedAt: show / current slide start;
// times: per-slide time budgets from the deck
let app,
  laserOn = false,
  idleT,
  barT,
  bar,
  menu,
  dot,
  trail,
  side,
  deckData,
  showStartedAt,
  clockT,
  over,
  num = "",
  numT,
  loopT,
  rehearsal = null,
  lastIdx = -1,
  slideStartedAt = 0,
  times = [];

const presenting = () => root.classList.contains("presenting");
// true when this show started the recording (the show's Record button): it ends with the show; one
// started outside a show (Slide Show > Record) keeps running
let recordedByShow = false;
// the show's Record button or menu entry: starts a recording that ends with the show, or stops
// whichever recording runs
async function recordFromShow() {
  recordedByShow = !recording();
  await toggleRecord(app);
  recordedByShow &&= recording(); // a refused permission starts nothing
}
/** Enter presenting mode: fullscreen, chrome hidden. */
export function enterPresenting(mode, fromStart) {
  // from a click handler `mode` is an event: only a string counts
  if (presenting()) return;
  if (typeof mode !== "string") {
    // a share that already runs is kept: the question is only for starting one
    if (!shareRunning() && !host.store.get("noshareask"))
      return askPresentMode((m) => begin(m, fromStart));
    mode = "off";
  }
  begin(mode, fromStart);
}
// start the show: fullscreen, steps at zero, loop timer, idle-cursor timer, and the share process
// for `mode`
function begin(mode, fromStart) {
  if (presenting()) return;
  if (fromStart) location.hash = "#/1";
  document.dispatchEvent(new Event("skyde-presenting")); // a workspace saves a version meanwhile
  root.classList.add("presenting");
  host.views.show(); // a show presents the deck, whichever tab was in front
  // the app window goes into macOS full screen itself; a browser tab asks for it (goFull)
  const windowDoesIt = host.views.fullscreen(true, exitPresenting);
  showStartedAt = slideStartedAt = Date.now();
  app.stepsOn(true);
  fsSeen = false;
  browserFull = !windowDoesIt;
  armLoop();
  if (browserFull) goFull();
  wake();
  shareStart(mode);
}
/** Shift+F5 and Cmd+Shift+Return: enter from the first slide. */
function enterFromStart() {
  enterPresenting(undefined, true);
}
/**
 * Switch between the plain view and the in-window cockpit (the real stage plus next slide,
 * notes, timer, kernel state).
 */
function toggleCockpit(on = !root.classList.contains("cockpit")) {
  root.classList.toggle("cockpit", on);
  for (const b of document.querySelectorAll("[data-act=view]"))
    b.textContent = on ? "Plain view" : "Presenter view";
  clearInterval(clockT);
  if (on) {
    clock();
    clockT = setInterval(clock, 1000);
    drawSide();
  }
}
/**
 * The deck as parsed for the cockpit: the editor's current text when the app offers it, else the
 * saved file (fetched once).
 */
async function cockpitDeck() {
  const text = app.deckText
    ? app.deckText()
    : await (deckData ||= host.api("deck", { path: D.deckPath }).then(
        (r) => r.text ?? "",
        () => "", // a refused read reads as an empty deck
      ));
  const d = parse(text);
  return { d, codes: new Map(d.cells.map((c) => [c.id, c.code])) };
}
/**
 * Index of the slide after n that is not hidden (the cockpit's next preview skips backup
 * slides).
 */
export const nextShown = (slides, n) => {
  let k = n + 1;
  while (slides[k]?.meta?.hide === "true") k++;
  return k;
};
// seconds -> m:ss
const mmss = (s) => `${Math.floor(s / 60)}:${String(Math.floor(s % 60)).padStart(2, "0")}`;
// refresh the cockpit's timer, kernel state and time budget
const clock = () => {
  const s = Math.floor((Date.now() - showStartedAt) / 1000),
    st = $("status").textContent,
    off = !["idle", "busy", "starting"].includes(st),
    tot = times.reduce((x, y) => x + y, 0);
  side.querySelector(".pv-timer").textContent =
    `${String(Math.floor(s / 60)).padStart(2, "0")}:${String(s % 60).padStart(2, "0")}`;
  side.querySelector(".pv-kernel").textContent = st + (off ? " \u00b7 offline" : "");
  side.classList.toggle("offline", off); // the marker is for the presenter only
  side.querySelector(".pv-budget").textContent = tot
    ? `Slide ${mmss((Date.now() - slideStartedAt) / 1000)} / ${mmss(times[app.index] || 0)} ` +
      `\u00b7 Show ${mmss(s)} / ${mmss(tot)}`
    : "";
};
// the cockpit's "Next" frame: the next state (one more step, else the next shown slide) and the
// current slide's notes
async function drawSide() {
  const { d, codes } = await cockpitDeck(),
    n = app.index,
    more = app.step < app.steps,
    nx = d.slides[more ? n : nextShown(d.slides, n)],
    k = d.slides.indexOf(nx),
    fr = side.querySelector(".pv-frame"); // the next state: one more step, else the next slide
  times = d.slides.map((x) => parseFloat(x.meta?.time) || 0);
  fr.replaceChildren();
  if (nx) {
    const v = preview(
      nx,
      codes,
      k,
      d.slides.length,
      d.slides.map(slideTitle),
      more ? app.step + 1 : 0,
    );
    fr.append(v);
    v.style.transform = `scale(${fr.clientWidth / D.stageSize.w})`;
  }
  side.querySelector(".pv-notes").textContent = d.slides[n]?.notes ?? "";
}
/** Leave presenting mode and restore the chrome. */
function exitPresenting() {
  if (!presenting()) return;
  toggleCockpit(false);
  root.classList.remove("presenting", "idle", "bar-on");
  host.views.fullscreen(false);
  app.stepsOn(false);
  clearInterval(loopT);
  closeOver();
  shareStop();
  zoomOff(chan);
  inkEnd();
  if (recording() && recordedByShow) toggleRecord(app);
  recordedByShow = false;
  offerTimings();
  closeShowMenu();
  toggleLaser(false);
  clearTimeout(idleT);
  fsSeen = presenterOpened = escReplayed = false;
  reconcile();
}
// One source of truth: the presenting flag. Requests resolve late and can overlap (Enter, Esc,
// Enter ...), so after every request and every fullscreenchange the fullscreen state follows the
// flag; a real fullscreen exit (the browser's own Esc) while presenting ends the show. Fullscreen
// follows the presenting flag. Rapid Enter/Esc leaves stale fullscreenchange events queued, so a
// leave event ends the show only if THIS show really reached fullscreen (fsSeen); stale ones are
// ignored.
let fsSeen = false;
// A browser in real fullscreen consumes the Escape keydown to leave fullscreen and sends only the
// keyup, then fullscreenchange. escDown tells that keyup apart from one whose keydown arrived;
// escReplayed marks a replayed Escape that left the show running, whose fullscreen exits must not
// end it: it holds until the request that goes back in settles, because WebKit reports a second
// exit when that request cancels the leave still in progress.
let escDown = false,
  escReplayed = false,
  // the show asked the browser for fullscreen (not the app window): only then can the browser take
  // an Escape keydown, during the switch into or out of fullscreen as much as in it
  browserFull = false,
  fullPending = false; // a fullscreen request is waiting for the browser's answer
// Some browsers leave fullscreen when a popup window opens; presenterOpened marks that the exits
// that follow are ours (the presenter window), not the user leaving the show. Any input clears it.
let presenterOpened = false;
/**
 * Ask for fullscreen; a request can resolve without a fullscreenchange (already fullscreen), so
 * mark it here too.
 */
function goFull() {
  if (fullPending) return; // a second request while one is in flight fails and ends the wait
  fullPending = true;
  document.documentElement.requestFullscreen?.().then(
    () => {
      fullPending = escReplayed = false;
      if (presenting() && document.fullscreenElement) fsSeen = true;
      reconcile();
    },
    () => {
      fullPending = escReplayed = false;
    },
  );
}
function reconcile() {
  // the browser already left fullscreen
  if (document.fullscreenElement && !presenting()) document.exitFullscreen().catch(() => {});
}
// show the cursor, and hide it again after timers.idle ms of stillness (never while the laser is
// on)
const wake = () => {
  root.classList.remove("idle");
  clearTimeout(idleT);
  if (presenting() && !laserOn) idleT = setTimeout(() => root.classList.add("idle"), timers.idle);
};
/** Refresh the bar's position text after the slide changed. */
export const syncPos = () => {
  if (!app) return; // the presenter window has no present UI
  bar?.upd();
  inkSlide();
  push();
  if (root.classList.contains("cockpit")) drawSide();
  if (app.index !== lastIdx) {
    if (rehearsal && lastIdx >= 0)
      rehearsal.ms[lastIdx] = (rehearsal.ms[lastIdx] || 0) + Date.now() - slideStartedAt;
    lastIdx = app.index;
    slideStartedAt = Date.now();
  }
  if (presenting()) armLoop();
};
/**
 * `loop: <seconds>` in the deck: while presenting, advance every N seconds and wrap to the first
 * slide.
 */
function armLoop() {
  clearInterval(loopT);
  const s = parseFloat(app.loop());
  if (s > 0)
    loopT = setInterval(
      () => (app.index === app.count - 1 && app.step >= app.steps ? app.goto(0) : app.next()),
      s * 1000,
    );
}
/**
 * Rehearse: the time spent on each slide; on End show, offer to save it as the slides' `time:`
 * (one undo step).
 */
function rehearse() {
  rehearsal = rehearsal ? null : { ms: [] };
  if (rehearsal) {
    lastIdx = app.index;
    slideStartedAt = Date.now();
  }
  for (const b of document.querySelectorAll("[data-act=rehearse]"))
    b.textContent = rehearsal ? "Stop rehearsing" : "Rehearse";
}
// at End show after a rehearsal: offer to save the measured times as the slides' `time:` keys
function offerTimings() {
  if (!rehearsal) return;
  rehearsal.ms[lastIdx] = (rehearsal.ms[lastIdx] || 0) + Date.now() - slideStartedAt;
  const ms = rehearsal.ms;
  rehearsal = null;
  lastIdx = -1;
  if (!ms.some(Boolean)) return;
  const o = openOver("psave");
  host.ui.el(
    "span",
    "",
    "Rehearsal: " +
      ms
        .map((m, i) => (m ? `${i + 1}: ${Math.round(m / 1000)} s` : ""))
        .filter(Boolean)
        .join(", "),
    o,
  );
  host.ui.el("button", "", "Save timings", o).onclick = () => {
    closeOver();
    app.edit((t) =>
      ms.reduce(
        (x, m, i) => (m ? setSlideKeys(x, i, { time: Math.max(1, Math.round(m / 1000)) }) : x),
        t,
      ),
    );
  };
  host.ui.el("button", "", "Discard", o).onclick = closeOver;
}
/**
 * Navigation aids (a number then Enter, Ctrl+G title search, G grid, B/W screens, ? help); one
 * overlay at a time.
 */
// [keys, meaning] rows of the help overlay
const HELP = [
  ["Space, Right, PageDown, click", "next step or slide"],
  ["Left, PageUp", "previous step or slide"],
  ["number, Enter", "jump to that slide"],
  ["Ctrl+G", "find a slide by title"],
  ["G", "slide grid (hidden slides dimmed)"],
  ["B / W", "black / white screen"],
  ["L", "laser"],
  ["Z", "zoom: drag a rectangle, or click for 2x; Z or Esc returns"],
  ["P / H / E / C", "pen / highlighter / eraser / clear the ink"],
  ["V", "presenter view"],
  ["M", "show the bar"],
  ["?", "this list"],
  ["Esc", "close, or end the show"],
];
// the one overlay (jump, find, grid, screen, help, save-timings) is replaced or removed, never
// stacked
const closeOver = () => {
  over?.remove();
  over = null;
};
const openOver = (cls) => {
  closeOver();
  over = host.ui.el("div", "pover " + cls, null, root);
  return over;
};
// go to slide i (clamped) and close the overlay
const jump = (i) => {
  closeOver();
  app.goto(Math.max(0, Math.min(app.count - 1, i)));
};
// Ctrl+G: filter slides by title or number; Enter picks the first match
function findSlide() {
  const o = openOver("pfind"),
    inp = Object.assign(host.ui.el("input", "", null, o), {
      id: "pj-in",
      placeholder: "Go to slide (title or number)",
    }),
    list = host.ui.el("div", "", null, o),
    t = app.titles();
  inp.oninput = () => {
    list.replaceChildren();
    t.forEach((x, i) => {
      if (
        !inp.value ||
        (x || `Slide ${i + 1}`).toLowerCase().includes(inp.value.toLowerCase()) ||
        String(i + 1) === inp.value
      )
        host.ui.el("button", "", `${i + 1}  ${x || ""}`, list).onclick = () => jump(i);
    });
  };
  inp.oninput();
  inp.focus();
}
// G: a grid of live previews (hidden slides dimmed); click to jump
async function grid() {
  const o = openOver("pgrid"),
    { d, codes } = await cockpitDeck();
  d.slides.forEach((s, i) => {
    const b = host.ui.el(
        "button",
        "pth" + (s.meta?.hide === "true" ? " dim" : "") + (i === app.index ? " cur" : ""),
        null,
        o,
      ),
      f = host.ui.el("div", "pv-frame", null, b);
    host.ui.el("span", "", String(i + 1), b);
    const v = preview(s, codes, i, d.slides.length, d.slides.map(slideTitle));
    f.append(v);
    v.style.transform = `scale(${f.clientWidth / D.stageSize.w})`;
    b.onclick = () => jump(i);
  });
}
// B / W: a black or white screen; pressing the same key again closes it
const screen = (c) => {
  if (over?.dataset.c === c) return closeOver();
  openOver("pscreen").style.background = over.dataset.c = c;
};
function help() {
  const o = openOver("phelp");
  host.ui.el("h3", "", "Keys", o);
  for (const [k, v] of HELP) {
    host.ui.el("kbd", "", k, o);
    host.ui.el("span", "", v, o);
  }
}
function showBar() {
  bar.upd();
  root.classList.add("bar-on");
  clearTimeout(barT);
  barT = setTimeout(
    () => !bar.matches(":hover, :focus-within") && root.classList.remove("bar-on"),
    timers.bar,
  );
}
// the laser is a dot following the pointer inside the stage, drawn here and mirrored (normalised
// 0..1 coordinates) to the presenter window. The trail is where the pointer was TRAIL_LAG_MS ago,
// placed per animation frame from the pointer's recent path: a CSS transition on it is retargeted
// at every pointer move and WebKit then lets it fall far behind, while a sampled path keeps the lag
// a fixed time in every engine.
const TRAIL_LAG_MS = 80;
let path = [], // pointer samples {x, y, t}, oldest first, trimmed to what the trail still needs
  trailFrame = 0; // the pending animation frame of the trail, 0 once it has reached the pointer
function drawTrail(now) {
  const at = now - TRAIL_LAG_MS;
  while (path.length > 1 && path[1].t <= at) path.shift();
  const [a, b] = path;
  if (!a) return (trailFrame = 0);
  const f = b && at > a.t ? (at - a.t) / (b.t - a.t) : 0,
    x = b ? a.x + (b.x - a.x) * f : a.x,
    y = b ? a.y + (b.y - a.y) * f : a.y;
  trail.style.transform = `translate(${x}px,${y}px)`;
  // a single sample that is old enough is the pointer's resting place: the trail has arrived
  trailFrame = b || a.t > at ? requestAnimationFrame(drawTrail) : 0;
}
function toggleLaser(on = !laserOn) {
  laserOn = on;
  root.classList.toggle("laser", on);
  if (!on) {
    dot.hidden = trail.hidden = true;
    path = [];
    chan.postMessage(null);
  }
  wake();
  for (const b of document.querySelectorAll("[data-act=laser]"))
    b.setAttribute("aria-pressed", String(on));
}
function laserMove(e) {
  const r = $("stage").getBoundingClientRect(),
    inside =
      e.clientX >= r.left && e.clientX <= r.right && e.clientY >= r.top && e.clientY <= r.bottom;
  dot.hidden = !inside;
  trail.hidden = !inside || reduced();
  if (inside) {
    dot.style.transform = `translate(${e.clientX}px,${e.clientY}px)`;
    path.push({ x: e.clientX, y: e.clientY, t: performance.now() });
    if (!trailFrame && !trail.hidden) trailFrame = requestAnimationFrame(drawTrail);
    chan.postMessage({ x: (e.clientX - r.left) / r.width, y: (e.clientY - r.top) / r.height });
  } else {
    path = [];
    chan.postMessage(null);
  }
}

// the bar's and the context menu's actions: name -> [label, handler]
const ACTIONS = {
  prev: ["Previous", () => app.prev()],
  next: ["Next", () => app.next()],
  run: ["Run slide", () => app.runSlide()],
  stop: ["Stop", () => host.kernel.interrupt()],
  laser: ["Laser pointer", () => toggleLaser()],
  zoom: ["Zoom", () => zoomToggle(chan)],
  pen: ["Pen", () => inkTool("pen")],
  hl: ["Highlighter", () => inkTool("hl")],
  eraser: ["Eraser", () => inkTool("eraser")],
  clear: ["Clear ink", inkClear],
  keep: ["Keep ink on slide", inkKeep],
  record: ["Record", recordFromShow],
  gauges: ["Show gauges", () => app.toggleGauges()],
  rehearse: ["Rehearse", rehearse],
  view: ["Presenter view", () => toggleCockpit()],
  presenter: [
    "Presenter window",
    () => {
      presenterOpened = true;
      app.openPresenter();
    },
  ],
  end: ["End show", exitPresenting],
};
function buildBar() {
  bar = host.ui.el("div", "pbar", null, root);
  bar.setAttribute("role", "toolbar");
  bar.setAttribute("aria-label", "Presentation controls");
  for (const k of ["prev", "next"]) {
    const b = host.ui.el("button", "", k === "prev" ? "‹" : "›", bar);
    b.dataset.act = k;
    b.title = b.ariaLabel = ACTIONS[k][0];
    b.onclick = ACTIONS[k][1];
  }
  const pos = host.ui.el("span", "ppos", null, bar);
  pos.dataset.pos = "";
  for (const k of [
    "run",
    "stop",
    "laser",
    "gauges",
    "view",
    "presenter",
    "rehearse",
    "record",
    "end",
  ]) {
    const b = host.ui.el("button", "", ACTIONS[k][0], bar);
    b.dataset.act = k;
    b.onclick = ACTIONS[k][1];
  }
  bar.upd = () => {
    const steps = app.steps ? ` \u00b7 ${app.step}/${app.steps}` : "";
    pos.textContent = `${app.index + 1} / ${app.count}${steps}`;
  };
  bar.addEventListener("focusin", showBar);
}

// --- context menu
function closeShowMenu() {
  if (menu) {
    const had = menu.contains(document.activeElement);
    menu.remove();
    menu = null;
    if (had) /** @type {HTMLElement} */ (document.activeElement)?.blur?.();
  }
}
// presenting context menu: the cell under the pointer gets Run / Clear first, then slide, kernel,
// pen, view and show actions
function openMenu(e) {
  closeShowMenu();
  const cell = /** @type {Element} */ (e.target).closest?.(".cell"),
    id =
      cell?.dataset.cell ??
      /** @type {Element} */ (e.target).closest?.("[data-output]")?.dataset.output,
    items = []; // a cell, or its output box
  const never =
    cell?.dataset.run === "never" ||
    /** @type {Element} */ (e.target).closest?.("[data-output]")?.hasAttribute("data-never");
  if (id && !never) items.push(["Run cell", () => app.runCell(id)]);
  items.push(
    ["Run slide", ACTIONS.run[1]],
    ["Stop", ACTIONS.stop[1]],
    ["Restart kernel", () => host.kernel.restart()],
  );
  if (id) items.push(["Clear output", () => app.clearCell(id)]);
  items.push(
    [laserOn ? "Hide laser pointer" : "Laser pointer", ACTIONS.laser[1]],
    ["Zoom", ACTIONS.zoom[1]],
    ...["pen", "hl", "eraser", "clear", "keep"].map((k) => ACTIONS[k]),
    ["Show gauges", ACTIONS.gauges[1]],
    [root.classList.contains("cockpit") ? "Plain view" : "Presenter view", ACTIONS.view[1]],
    ["Presenter window", ACTIONS.presenter[1]],
    [rehearsal ? "Stop rehearsing" : "Rehearse", ACTIONS.rehearse[1]],
    [recording() ? "Stop recording" : "Record", ACTIONS.record[1]],
    ["End show", exitPresenting],
  );
  menu = host.ui.el("div", "pmenu", null, root);
  menu.setAttribute("role", "menu");
  for (const [label, fn] of items) {
    const b = host.ui.el("button", "", label, menu);
    b.setAttribute("role", "menuitem");
    b.onclick = () => {
      closeShowMenu();
      fn();
    };
  }
  menu.firstChild.focus();
  menu.style.left = Math.min(e.clientX, innerWidth - 220) + "px";
  menu.style.top = Math.min(e.clientY, innerHeight - menu.offsetHeight - 8) + "px";
}

/**
 * Menu keyboard handling, called by the key router while the menu is open. Returns true when the
 * key was consumed.
 */
export function menuKey(k, el = menu, close = closeShowMenu) {
  // el / close: another menu (the editor's) can use the same keys
  if (!el) return false;
  const bs = [...el.querySelectorAll("button:not(:disabled)")].filter(
      (b) => b.getClientRects().length,
    ),
    i = bs.indexOf(document.activeElement),
    d = { ArrowDown: 1, ArrowUp: -1 }[k.key];
  if (!bs.length) return false;
  if (d) {
    // nothing focused yet: Down starts at the top, Up at the bottom
    const first = d > 0 ? 0 : bs.length - 1;
    bs[i < 0 ? first : (i + d + bs.length) % bs.length].focus(); // otherwise wrap around
  } else if (k.key === "Home") bs[0].focus();
  else if (k.key === "End") bs.at(-1).focus();
  else if (k.key === "Escape") close();
  else return false;
  k.preventDefault();
  return true;
}

/**
 * Build the presenting UI (bar, laser, state dot, pointer handlers). `a` is the app API from
 * index.js.
 */
export function initPresent(a) {
  chan = host.channel("laser");
  app = a;
  dot = host.ui.el("div", "laser-dot", null, root);
  trail = host.ui.el("div", "laser-dot trail", null, root);
  dot.hidden = trail.hidden = true;
  host.ui.el("span", "pstate", null, root).dataset.s = $("light").dataset.s;
  buildBar();
  initInk(a, chan);
  initShare(a, cockpitDeck);
  side = host.ui.el("aside", "pv-in", null, root);
  host.ui.el("h2", "", "Next", side);
  host.ui.el("div", "pv-frame", null, side);
  host.ui.el("div", "pv-timer", null, side);
  host.ui.el("div", "pv-kernel", null, side);
  host.ui.el("div", "pv-budget", null, side);
  host.ui.el("pre", "pv-notes", null, side);
  host.ui.el("div", "pv-share", null, side);
  addEventListener("pointermove", (e) => {
    if (presenting()) {
      wake();
      if (e.clientY > innerHeight - BAR_REVEAL_PX) showBar();
    }
    if (laserOn) laserMove(e);
  });
  addEventListener("click", (e) => {
    if (over?.classList.contains("pscreen")) return closeOver();
    if (
      presenting() &&
      e.button === 0 &&
      !(
        /** @type {Element} */ (e.target).closest(
          ".cell, .runb, .pbar, .pmenu, .pv-in, button, a, input, select, textarea, .xterm, " +
            "dialog, .zsel, #ink",
        )
      )
    )
      app.next();
  }); // a click on the slide steps forward
  addEventListener("contextmenu", (e) => {
    if (presenting() && !menu?.contains(e.target)) {
      e.preventDefault();
      openMenu(e);
    }
  });
  addEventListener(
    "pointerdown",
    (e) => {
      presenterOpened = false;
      if (menu && !menu.contains(e.target)) closeShowMenu();
    },
    true,
  );
  document.addEventListener("fullscreenchange", () => {
    if (document.fullscreenElement) {
      if (presenting()) fsSeen = true;
      return reconcile();
    }
    if (!presenting()) return;
    // the popup took fullscreen (it may report the exit twice): the show goes on
    if (presenterOpened) return;
    if (escReplayed) {
      goFull(); // Esc closed a layer and the browser left fullscreen with it: go back in
    } else if (fsSeen)
      exitPresenting(); // the browser's own Esc after a real fullscreen: the show ends
    else goFull(); // a stale exit took ours: retry
  });
}

/**
 * Presenting keys (Esc, F5, Shift+F5, Cmd+Return, Cmd+Shift+Return, f, v, l, m) and the idle-cursor
 * wake-up; the router calls
 * this for plain keys outside editors.
 */
/** Note a keydown offered to the Deck (deckkeys.js): it is input, and an Escape that arrived. */
export function showKeyDown(e) {
  presenterOpened = false;
  if (e.key === "Escape") escDown = true;
}

/**
 * At an Escape keyup during a show in browser fullscreen, whose keydown never arrived, replay that
 * keydown, so Esc closes the open layer first, or ends the show. The browser takes the Escape
 * keydown before any layer of the page, so a keydown that did arrive always reached the Deck's
 * keys. Not gated on this show having reached fullscreen (fsSeen): WebKit also takes the keydown
 * while a switch into or out of fullscreen is still in flight, before this show's
 * fullscreenchange, and that Esc must end the show too.
 */
export function showKeyUp(e) {
  if (e.key !== "Escape") return;
  const swallowed = !escDown;
  escDown = false;
  if (!swallowed || !presenting() || !browserFull) return;
  (document.activeElement ?? document.body).dispatchEvent(
    new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }),
  );
  // the replay is no keydown the browser delivered: the next Escape is judged on its own
  escDown = false;
  escReplayed = presenting();
}

export function presentKey(e) {
  if (e.target.id === "pj-in") {
    if (e.key === "Enter") over.querySelector("button")?.click();
    else if (e.key === "Escape") closeOver();
    else return false;
    e.preventDefault();
    return true;
  }
  if (e.ctrlKey || e.metaKey) {
    // Cmd+Return / Cmd+Shift+Return present from here / from the start (PowerPoint for Mac); a code
    // editor and the other fields keep it (Cmd+Enter runs a cell), and Ctrl+Enter is never ours
    if (e.metaKey && !e.ctrlKey && e.key === "Enter" && !host.ui.inField(e)) {
      e.preventDefault();
      if (e.shiftKey) enterFromStart();
      else enterPresenting();
      return true;
    }
    if (!presenting() || e.key !== "g") return false;
    findSlide();
    e.preventDefault();
    return true;
  }
  let used = true;
  if (presenting() && /^\d$/.test(e.key)) {
    num += e.key;
    clearTimeout(numT);
    numT = setTimeout(() => {
      num = "";
      closeOver();
    }, JUMP_DIGITS_MS);
    openOver("pjump").textContent = num + " \u21b5";
  } else if (presenting() && e.key === "Enter" && num) {
    clearTimeout(numT);
    const n = +num;
    num = "";
    jump(n - 1);
  } else if (presenting() && e.key === "g") grid();
  else if (presenting() && /^[bw]$/i.test(e.key))
    screen(e.key.toLowerCase() === "b" ? "#000" : "#fff");
  else if (e.key === "?" && presenting()) help();
  else if (e.key === "Escape")
    zoomOff(chan) || inkDown() || (over ? closeOver() : exitPresenting());
  else if (e.key === "F5") {
    e.preventDefault(); // F5 would reload the page
    if (e.shiftKey) enterFromStart();
    else enterPresenting();
  } else if (e.key === "f") presenting() ? exitPresenting() : enterPresenting();
  else if (e.key === "v" && presenting()) toggleCockpit();
  else if (e.key === "l") toggleLaser();
  else if (presenting() && e.key === "z") zoomToggle(chan);
  else if (presenting() && e.key.length === 1 && "phec".includes(e.key))
    ({ p: ACTIONS.pen, h: ACTIONS.hl, e: ACTIONS.eraser, c: ACTIONS.clear })[e.key][1]();
  else if (e.key === "m" && presenting()) showBar();
  else used = false;
  if (presenting()) wake();
  return used;
}
