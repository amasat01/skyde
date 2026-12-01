// The page's problems, kept by the app in a file (`/api/app/log`, native/crates/app/src/
// pagelog.rs): the release app has no developer console. Sent are errors thrown in the page,
// promises nobody caught, and stalls (stretches in which the page's main thread did not run, which
// no error reports). In a browser tab it does nothing: the browser's console has them. Wired by
// main.js for every window of the page.
import { api } from "./net.js";

const inAppWindow = window.skydeAppWindow === true; // set by the window's injected script
const TICK_MS = 500; // how often the stall clock ticks
const STALL_MS = 2500; // a gap between two ticks longer than this is a stall
const SAME_AGAIN_MS = 10_000; // the same problem again within this time is not sent again
const PER_MINUTE = 30; // at most this many entries a minute: a loop of errors cannot flood the file
const lastSent = new Map(); // problem text -> time it was last sent
let minute = 0,
  sentThisMinute = 0;

/** What the page is doing, for an entry's detail: the deck's mode classes, the window's name. */
const doing = () =>
  [document.querySelector(".deck-root")?.className, window.name && `window ${window.name}`]
    .filter(Boolean)
    .join("; ");

/** Send `{kind, message, detail}` unless the same was just sent or the minute's share is used. */
function send(kind, message, detail = "") {
  const now = Date.now(),
    key = `${kind} ${message}`;
  if (now - (lastSent.get(key) ?? -Infinity) < SAME_AGAIN_MS) return;
  if (Math.floor(now / 60_000) !== minute) [minute, sentThisMinute] = [Math.floor(now / 60_000), 0];
  if (++sentThisMinute > PER_MINUTE) return;
  lastSent.set(key, now);
  const body = JSON.stringify({
    kind,
    message,
    detail: [detail, doing()].filter(Boolean).join("\n"),
  });
  // a failed send has nowhere to be reported: the log is where reports go
  api("/api/app/log", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body,
  }).catch(() => {});
}

/** In the app window: send the page's errors, uncaught rejections and stalls to the app's log. */
export function initPageLog() {
  if (!inAppWindow) return;
  addEventListener("error", (e) =>
    send(
      "error",
      e.message || String(e.error),
      `${e.filename}:${e.lineno}:${e.colno}\n${e.error?.stack ?? ""}`,
    ),
  );
  addEventListener("unhandledrejection", (e) =>
    send("rejection", String(e.reason?.message ?? e.reason), e.reason?.stack ?? ""),
  );
  let last = performance.now();
  setInterval(() => {
    const now = performance.now(),
      gap = now - last;
    last = now;
    // a hidden window's timers are slowed by the browser: that is not the page stalling
    if (gap > STALL_MS && document.visibilityState === "visible")
      send("stall", `the page did not run for ${(gap / 1000).toFixed(1)} s`);
  }, TICK_MS);
}
