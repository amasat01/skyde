// The resize grip both side panes share (the slide panel on the left, the format pane on the
// right): drag, the arrow keys (Shift for larger steps), Home (widest), End (narrowest) and a
// double-click that resets the width. Each pane supplies its own width, limits and storage; the
// key router (keys.js) offers `gripKey` the key presses while the grip has focus.

const KEY_STEP = 16; // px per arrow press
const SHIFT_FACTOR = 4;

/**
 * Give `grip` its drag and double-click behaviour. `side` is +1 for a grip on the right edge of its
 * pane (dragging right widens it) and -1 for one on the left edge. `width()` is the pane's width,
 * `set(px)` applies and keeps a width (clamping it), `reset()` goes back to the default.
 */
export function wireGrip(grip, { side, width, set, reset }) {
  grip.onpointerdown = (e) => {
    e.preventDefault(); // no text selection while dragging
    grip.focus();
    grip.setPointerCapture(e.pointerId);
    const from = { x: e.clientX, w: width() };
    grip.onpointermove = (m) => set(from.w + side * (m.clientX - from.x));
    grip.onpointerup = () => {
      grip.onpointermove = grip.onpointerup = null;
    };
  };
  grip.ondblclick = reset;
}

/**
 * The keys of a focused grip: the arrow that moves the grip outward widens the pane, Home goes to
 * `limits().max` and End to `limits().min`. True when the key was used.
 */
export function gripKey(e, { side, width, set, limits }) {
  const arrow = { ArrowRight: 1, ArrowLeft: -1 }[e.key],
    step = KEY_STEP * (e.shiftKey ? SHIFT_FACTOR : 1),
    to =
      arrow === undefined
        ? { Home: limits().max, End: limits().min }[e.key]
        : width() + side * arrow * step;
  if (to === undefined) return false;
  set(to);
  return true;
}
