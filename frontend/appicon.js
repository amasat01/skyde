// The page side of the app's Dock icon: while the app runs, its Dock icon wears the chrome's
// accent. This module tells the host the accent in force (`/api/app/icon {accent}`) at start and
// whenever the look changes (the `skyde-appearance` event); the window draws the icon. In a browser
// tab it does nothing. Wired by main.js (main window only).
import { api } from "./net.js";

const inAppWindow = window.skydeAppWindow === true; // set by the window's injected script
let reported = ""; // the last accent the host took

/** The chrome's accent as it shows now, as #rrggbb: tokens may be `light-dark()` pairs. */
function accentInForce() {
  const probe = document.createElement("span");
  probe.style.cssText = "display:none;color:var(--chrome-accent)";
  document.body.append(probe);
  const rgb = getComputedStyle(probe)
    .color.match(/\d+(\.\d+)?/g)
    .slice(0, 3);
  probe.remove();
  return "#" + rgb.map((c) => Math.round(Number(c)).toString(16).padStart(2, "0")).join("");
}

/** Tell the host the accent, unless it already has this one; `toast` shows a refusal. */
async function report(toast) {
  const accent = accentInForce();
  if (accent === reported) return;
  reported = accent;
  try {
    const reply = await api("/api/app/icon", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ accent }),
    });
    if (!reply.ok) throw new Error(await reply.text());
  } catch (e) {
    reported = ""; // the next change sends the accent again
    toast(`The Dock icon could not take the accent: ${e.message}`, { level: "error" });
  }
}

/** In the app window: report the accent now and on each change of the look. */
export function initAppIcon({ toast }) {
  if (!inAppWindow) return;
  document.addEventListener("skyde-appearance", () => report(toast));
  report(toast);
}
