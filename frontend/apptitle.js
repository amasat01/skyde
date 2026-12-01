// The page side of the app window's overlay title bar. The window has no title bar of its own:
// the traffic lights sit in the top row (the quick-access strip), so under `window.skydeTitleBar`
// (set by the window: the right edge of the lights and the centre line of the row, in pixels) the
// page lays the row out around them (chrome.css, `html.app-title`), drops the room for them when
// the window is in full screen (`skyde-app-window`, detail `{fullscreen}`), and asks the window to
// move or zoom when the row's empty part is pressed or double-clicked. In a browser tab it does
// nothing. Wired by main.js (main window only).
import { api } from "./net.js";
import { $ } from "./state.js";

// what the row keeps for itself: a press on one of these is the user's, not the window's
const CONTROLS = 'button, input, select, textarea, a, [role="tab"], [tabindex]';

/** Ask the window to do `action` (`drag` or `double-click`); `toast` shows a refusal. */
async function ask(action, toast) {
  try {
    const reply = await api("/api/app/window", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ action }),
    });
    if (!reply.ok) throw new Error(await reply.text());
  } catch (e) {
    toast(`The window did not take it: ${e.message}`, { level: "error" });
  }
}

/** Lay the top row out around the traffic lights and let its empty part move the window. */
export function initAppTitle({ toast }) {
  const lights = window.skydeTitleBar;
  if (!lights) return;
  const root = document.documentElement,
    row = $("qat");
  root.classList.add("app-title");
  root.style.setProperty("--lights-right", `${lights.lightsRight}px`);
  root.style.setProperty("--lights-y", `${lights.lightsCentreY}px`);
  document.addEventListener("skyde-app-window", ({ detail }) =>
    root.classList.toggle("app-fullscreen", detail.fullscreen),
  );
  // the row and the card's padding above it, a plain left press with no modifier key
  const onEmptyRow = (e) =>
    e.button === 0 &&
    !(e.shiftKey || e.ctrlKey || e.altKey || e.metaKey) &&
    e.clientY <= row.getBoundingClientRect().bottom &&
    !(/** @type {Element} */ (e.target).closest(CONTROLS));
  // the second press of a double click does not start a drag: the double click zooms instead
  $("top").addEventListener(
    "mousedown",
    (e) => e.detail === 1 && onEmptyRow(e) && ask("drag", toast),
  );
  $("top").addEventListener("dblclick", (e) => onEmptyRow(e) && ask("double-click", toast));
}
