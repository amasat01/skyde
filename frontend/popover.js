// Floating panels of the host and of plugin pages (host.ui.floatPanel): at most one open per id or
// class, placed near a point, closed by box.close (Escape via popKey, optionally an outside click).
// popKey is called from the key router in keys.js and hands the newest panel's own keys to it.
// Module state: the panels open now, newest last.

/**
 * The panels open now, newest last, each with its own key handler: Escape closes the newest.
 * @type {{ box: HTMLElement, keys?: (e: KeyboardEvent) => boolean }[]}
 */
const open = [];
/**
 * Show `box`; opts: at {x, y} + w, h (placement kept inside the window), outside (a click
 * elsewhere closes), close (what closes it; default: remove), keys (the panel's own keys while it
 * is the newest: true when it used the key; Escape stays the router's).
 * @param {HTMLElement} box
 * @param {{ at?: { x: number, y: number }, w?: number, h?: number, outside?: boolean,
 *   close?: () => void, keys?: (e: KeyboardEvent) => boolean }} [options]
 */
export function floatPanel(box, { at, w = 0, h = 0, outside = false, close, keys } = {}) {
  document.querySelector(box.id ? `#${box.id}` : `.${box.className}`)?.remove();
  // clamp into the window with an 8px margin; the right/bottom edge uses the panel's expected size
  // (w, h)
  if (at)
    box.style.cssText =
      `left:${Math.max(8, Math.min(at.x, innerWidth - w))}px;` +
      `top:${Math.max(8, Math.min(at.y, innerHeight - h))}px`;
  // capture-phase listener so a click that another handler stops from bubbling still closes the
  // panel
  const out = (e) => {
      if (!box.contains(e.target)) box.close();
    },
    quit = close || (() => box.remove());
  box.close = () => {
    removeEventListener("pointerdown", out, true);
    const slot = open.findIndex((panel) => panel.box === box);
    if (slot >= 0) open.splice(slot, 1);
    quit();
  };
  open.push({ box, keys });
  document.body.append(box);
  // deferred a tick: the click that opened the panel must not immediately count as an outside click
  if (outside) setTimeout(() => addEventListener("pointerdown", out, true));
  return box;
}
/**
 * The key router's hook (keys.js): Escape closes the newest open panel, any other key goes to that
 * panel's own handler. True when the key was used.
 */
export function popKey(e) {
  // a panel its owner removed without box.close is no longer open
  while (open.length && !open[open.length - 1].box.isConnected) open.pop();
  const newest = open[open.length - 1];
  if (!newest) return false;
  if (e.key === "Escape") newest.box.close();
  else if (!newest.keys?.(e)) return false;
  e.preventDefault();
  return true;
}
