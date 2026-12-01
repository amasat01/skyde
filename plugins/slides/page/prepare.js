// Prepare show: a checklist dialog run before presenting (host, kernel, run every cell, save,
// GPU, theme, fonts, media). Started from index.js, which passes `app`: {isOpen, ready, connect,
// cellIds, runCell, save, gpus, themeError, media, present}. Each check appends a row; runId
// invalidates a run that was closed or restarted while its awaits were pending.
const MARK = { run: "…", ok: "✓", warn: "⚠", err: "✗" };
const KERNEL_WAIT_POLLS = 150,
  KERNEL_POLL_MS = 200; // wait up to 30 s for a kernel that is still starting
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
let app,
  runId = 0;

// append a checklist row in the running state; returns settle(state, note) which marks it
// ok/warn/err, shows the elapsed ms, and returns the state
function row(label) {
  const li = document.createElement("li");
  li.dataset.s = "run";
  li.innerHTML = '<b class="mk"></b><span class="lb"></span><i class="nt"></i>';
  li.querySelector(".lb").textContent = label;
  li.querySelector(".mk").textContent = MARK.run;
  $("prep-rows").append(li);
  const t0 = performance.now();
  return (s, note = "") => {
    li.dataset.s = s;
    li.querySelector(".mk").textContent = MARK[s];
    li.querySelector(".nt").textContent =
      `${note}${note ? " · " : ""}${Math.round(performance.now() - t0)} ms`;
    return s;
  };
}

// the checks, in order; stops at the first hard failure. A failing cell offers Continue (via
// #prep-continue) or closing the dialog. Aborts quietly when `runToken` is no longer current.
async function steps(runToken) {
  const live = () => runToken === runId;
  let r = row("Host reachable");
  if (r(app.isOpen() ? "ok" : "err", app.isOpen() ? "" : "not connected to the host") === "err")
    return;
  r = row("Kernel connected");
  if (!app.ready() && app.connect()) {
    for (let i = 0; i < KERNEL_WAIT_POLLS && !app.ready() && live(); i++)
      await wait(KERNEL_POLL_MS);
  }
  if (
    r(app.ready() ? "ok" : "err", app.ready() ? "" : "no kernel: use the connection menu") ===
      "err" ||
    !live()
  )
    return;
  const ids = app.cellIds();
  for (let i = 0; i < ids.length && live(); i++) {
    r = row(`Run cell ${ids[i]} (${i + 1}/${ids.length})`);
    const st = await app.runCell(ids[i]);
    if (r(st === "ok" ? "ok" : "err", st === "ok" ? "" : st) === "err") {
      $("prep-continue").hidden = false;
      if (
        !(await new Promise((go) => {
          $("prep-continue").onclick = () => go(true);
          $("prep-close").addEventListener("click", () => go(false), { once: true });
        }))
      )
        return;
      $("prep-continue").hidden = true;
    }
  }
  r = row("Deck and outputs saved");
  r((await app.save()) ? "ok" : "err");
  r = row("GPU visible");
  const g = app.gpus();
  r(g > 0 ? "ok" : "warn", g > 0 ? `${g} GPU` : "no GPU reported: a CPU-only host?");
  r = row("Theme loaded");
  const te = app.themeError();
  r(te ? "err" : "ok", te || "");
  r = row("Fonts ready");
  await document.fonts.ready;
  r([...document.fonts].some((f) => f.status === "error") ? "warn" : "ok", "");
  r = row("Outputs folder reachable");
  r(app.media() ? "ok" : "warn", app.media() ? "" : "the host reported no media folder");
  if (live()) $("prep-start").disabled = false;
}

/** Open the dialog and run the checks. */
/** Open the Prepare show checklist and run its checks (the Slide Show tab's Prepare). */
export function open() {
  const runToken = ++runId;
  $("prep-rows").replaceChildren();
  $("prep-continue").hidden = true;
  $("prep-start").disabled = true;
  if (!$("prep").open) $("prep").showModal();
  steps(runToken);
}
/** Wire the dialog buttons; `a` is the app hook set described in the header. */
export function init(a) {
  app = a;
  $("prep-close").onclick = () => {
    runId++;
    $("prep").close();
  };
  $("prep-start").onclick = () => {
    $("prep").close();
    app.present();
  };
  $("prep").addEventListener("close", () => {
    runId++;
  });
}
import { $ } from "./deckstate.js";
