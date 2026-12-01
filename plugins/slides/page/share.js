// Phone remote and audience link: the Present question, the feed of slide state to the host's
// share process, the QR codes and the certificate fingerprint. Called from present.js,
// deckribbon.js (Slide Show > Share) and deckrun.js (share events); initShare receives the
// presenting app. A share runs with or without a show and follows the slide shown; one the show
// started ends with it, one started outside a show keeps running. Each push sends a sanitised
// static preview of the current slide (no cell outputs), never the editor. No S state.
import { blobOf } from "./deckblob.js";
import { preview, slideTitle } from "./slides.js";
import { setSlideKeys } from "./edit.js";
import { renderFor, urls, refreshQr } from "./qrstyle.js";
import { host } from "./host.js";
import { root } from "./deckstate.js";
import * as embed from "./embed.js";
// [mode value, button label]; the values are what the slides service's share_start expects
const MODES = [
  ["off", "Off"],
  ["remote", "Phone remote"],
  ["audience", "Audience link"],
  ["both", "Both"],
];
// the modes that share something
const SHARING_MODES = MODES.slice(1);
// Call the slides service's share method; a refusal is shown to the user (no `share` event follows
// it, so the pages show sharing off).
async function shareCall(method, params) {
  await host.api(method, params).catch((e) => app.toast(`Sharing: ${e.message}`));
}
// app: the presenting app (index, step, steps, edit, shareDefault); deck: async reader of {d,
// codes}; info: the last share event, null when off; busy/again: pushes do not overlap, a push
// requested during one is re-run after it
let app,
  deck,
  info = null,
  startedByShow = false,
  showStartedAt = 0,
  busy = false,
  again = false;
/** `a` is the presenting app, `d` the cockpit's deck reader. */
export const initShare = (a, d) => {
  app = a;
  deck = d;
};
/**
 * The question before the show, a modal dialog in the editor window: Off / Phone remote /
 * Audience link / Both, the deck's default focused (Enter), Esc cancels. `go(mode)` then starts
 * the show.
 */
export function askPresentMode(go) {
  if (document.querySelector(".pshare")) return;
  const dlg = host.ui.el("dialog", "pshare", null, document.body);
  host.ui.el("h3", "", "Share this show?", dlg);
  const row = host.ui.el("div", "prow", null, dlg),
    rem = host.ui.el("label", "", null, dlg),
    cb = host.ui.el("input", "", null, rem);
  cb.type = "checkbox";
  rem.append(" Remember as this deck's default");
  for (const [v, l] of MODES) {
    const b = host.ui.el("button", "", l, row);
    b.type = "button";
    b.dataset.share = v;
    b.onclick = () => {
      dlg.close();
      dlg.remove();
      if (cb.checked) app.edit((t) => setSlideKeys(t, 0, { share: v === "off" ? null : v }));
      go(v);
    };
    if (v === (app.shareDefault() || "off")) b.classList.add("def");
  }
  dlg.onclose = () => dlg.remove();
  dlg.showModal();
  dlg.querySelector(".def")?.focus();
}
/** True while a share runs, whoever started it. */
export const running = () => !!info;
/**
 * The show began with this mode: start the share process unless Off. Off leaves a running share
 * as it is (a share started outside a show stays the user's); one started here ends with the show.
 */
export function start(mode) {
  showStartedAt = Date.now();
  startedByShow = mode !== "off";
  if (startedByShow) shareCall("share_start", { mode });
}
/** End show: the share process stops when the show started it. */
export const stop = () => {
  if (info && startedByShow) shareCall("share_stop", {});
  startedByShow = false;
};
/** Share without a show, in `mode` (remote, audience or both); it runs until stopped. */
export function startOutsideShow(mode) {
  showStartedAt = Date.now();
  startedByShow = false;
  shareCall("share_start", { mode });
}
/** Stop the share, whoever started it. */
export const stopNow = () => shareCall("share_stop", {});
/** The menu of Slide Show > Share: the modes (the running one marked) and Stop sharing. */
export const shareItems = () => [
  ...SHARING_MODES.map(([v, label]) => ({
    label,
    on: info?.mode === v,
    run: () => startOutsideShow(v),
  })),
  ...(info ? ["-", { label: "Stop sharing", run: stopNow }] : []),
];
/**
 * A `share` event (or the one in `hello`): QR boxes, the cockpit's codes and the fingerprint
 * follow it.
 */
export function event(ev) {
  info = ev?.on ? ev : null;
  urls.remote = info?.remote || null;
  urls.audience = info?.audience || null;
  root.classList.toggle("sharing", !!info);
  refreshQr();
  for (const box of document.querySelectorAll(".pv-share")) drawShareState(box);
  if (info) push();
}
// fill `box` with the running share: its mode, the two QR codes with Revoke and Copy link, and the
// fingerprint; empty when nothing is shared
function drawShareState(box) {
  box.replaceChildren();
  if (!info) return;
  const head = host.ui.el("p", "mode", "Sharing: " + MODES.find(([v]) => v === info.mode)[1], box);
  host.ui.el("button", "", "Stop sharing", head).onclick = stopNow;
  for (const [k, l] of [
    ["remote", "Phone remote"],
    ["audience", "Audience link"],
  ])
    if (info[k]) {
      const f = host.ui.el("figure", "", null, box);
      f.dataset.url = info[k];
      f.append(renderFor(info[k], k, f));
      host.ui.el("figcaption", "", l, f);
      const r = host.ui.el("button", "", "Revoke", f);
      r.onclick = () => shareCall("share_revoke", { role: k });
      host.ui.el("button", "", "Copy link", f).onclick = () =>
        navigator.clipboard?.writeText(info[k]);
    }
  host.ui.el("p", "fp", "Certificate SHA-256: " + info.fp, box);
}
/**
 * Draw the Share page (manifest `backstage` "share") in the host's `box`: one button per mode and
 * the running share, as in the presenter view.
 */
export function drawSharePage(box) {
  const row = Object.assign(host.ui.el("div", "row"), { id: "bs-share-modes" }),
    state = host.ui.el("div", "pv-share");
  for (const [mode, label] of SHARING_MODES) {
    const b = host.ui.el("button", "", label, row);
    b.type = "button";
    b.dataset.share = mode;
    b.setAttribute("aria-pressed", String(info?.mode === mode));
    b.onclick = () => startOutsideShow(mode);
  }
  box.replaceChildren(
    host.ui.el("h2", "", "Share"),
    host.ui.el(
      "p",
      "",
      "Share the deck while you edit or present: the audience page follows the slide shown and " +
        "the phone remote moves it. A share started here keeps running through a show.",
    ),
    row,
    state,
  );
  drawShareState(state);
}
// larger images are dropped from the shared preview, not sent
/**
 * The look as the audience page needs it to draw the same default slides: {theme, dark, accent}
 * with `accent` the Glass accent or the Expressive seed.
 */
function shareLook() {
  const { theme, dark, accent, seed } = host.theme.look();
  return { theme, dark, accent: theme === "glass" ? accent : seed };
}

const MAX_INLINE_IMAGE_BYTES = 400000;
// inline one <img> as a data: URL so the shared markup is self-contained (the audience cannot reach
// this machine's files); failures drop the image
const inline = async (i) => {
  try {
    const b = await blobOf(i.src);
    if (b.size > MAX_INLINE_IMAGE_BYTES) return i.remove();
    i.src = await new Promise((r) => {
      const f = new FileReader();
      f.onload = () => r(f.result);
      f.readAsDataURL(b);
    });
  } catch {
    i.remove();
  }
};
// the audience draws the default slides in the presenter's look: a change of look is re-sent
document.addEventListener("skyde-appearance", () => push());
/**
 * Send the current slide and step: the markup of the static preview (no cell outputs), the
 * notes, the theme tokens and the look; the host sanitises it again.
 */
export async function push() {
  if (!info || !app) return;
  if (busy) {
    again = true;
    return;
  }
  busy = true;
  try {
    const i = app.index,
      step = app.step,
      { d, codes } = await deck(),
      sl = d.slides[i],
      st = document.getElementById("stage");
    if (!sl) return;
    const v = preview(sl, codes, i, d.slides.length, d.slides.map(slideTitle), step);
    for (const n of v.querySelectorAll("[data-hidden], .h, .grip, .unrevealed")) n.remove();
    await embed.stillsReady();
    await Promise.all([...v.querySelectorAll("img")].map(inline));
    shareCall("share_state", {
      i,
      n: d.slides.length,
      step,
      steps: app.steps,
      el: Math.floor((Date.now() - showStartedAt) / 1000),
      title: slideTitle(sl),
      notes: sl.notes || "",
      vars: document.getElementById("theme-vars")?.textContent || "",
      look: shareLook(),
      w: st.offsetWidth,
      h: st.offsetHeight,
      html: v.outerHTML,
    });
  } finally {
    busy = false;
    if (again) {
      again = false;
      push();
    }
  }
}
