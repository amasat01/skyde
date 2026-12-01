// Remote media: files the host pulled from the session's outputs dir. A media slot shows the
// newest file matching its glob live (an image, or a video muted + looping), or the file its owner
// saved when the host lists none newer. Fed by runtime.js (media events, hello); slots come from
// host.outputs.mount (outputs.js). No S state.
import { authorised } from "./net.js";

const files = new Map(),
  slots = new Set();
let seen = false;
// glob (`*` and `?` only) to an anchored RegExp; other regex characters are escaped first
const re = (g) =>
  new RegExp(
    "^" +
      g
        .replace(/[.+^${}()|[\]\\]/g, "\\$&")
        .replace(/\*/g, ".*")
        .replace(/\?/g, ".") +
      "$",
  );
// the file with the newest mtime whose name matches the glob (later wins a tie)
function newest(glob) {
  const r = re(glob);
  let best;
  for (const f of files.values()) if (r.test(f.name) && (!best || f.mtime >= best.mtime)) best = f;
  return best;
}
// show the newest matching file in the slot, appending the page token to the file URL (same-origin
// fetch of an <img>/<video>). Skipped when already shown, so a video is not restarted.
function draw(slot) {
  const f = newest(slot.dataset.media || "*"),
    cur = slot.querySelector("img, video");
  if (!f) return;
  const url = authorised(f.url);
  if (cur?.dataset.url === url) return;
  const el = Object.assign(document.createElement(f.kind === "video" ? "video" : "img"), {
    src: url,
  });
  if (f.kind === "video")
    Object.assign(el, { muted: true, loop: true, autoplay: true, playsInline: true });
  el.dataset.url = url;
  el.title = f.name;
  slot.querySelector("img, video")?.remove();
  slot.append(el);
}
// redraw every slot, dropping slots whose slide is gone from the DOM
const redraw = () => {
  for (const s of slots) s.isConnected ? draw(s) : slots.delete(s);
};

/**
 * Show the newest file matching `glob` in `slot`; `saved` are files its owner kept (shown while
 * the host lists none newer). Answers `{file()}`: the file the slot shows, or null.
 */
export function fill(slot, glob, saved = []) {
  for (const f of saved) if (!files.has(f.name)) files.set(f.name, f);
  slots.add(slot);
  draw(slot);
  return { file: () => newest(glob) ?? null };
}
/** A `media` event, or the `hello.media` list. */
export function add(ev) {
  files.set(ev.name, ev);
  seen = true;
  redraw();
}
/** The `hello.media` list sent when the host connects: every file already in the outputs dir. */
export function hello(list) {
  if (Array.isArray(list)) {
    seen = true;
    for (const f of list) files.set(f.name, f);
    redraw();
  }
}
/** True once the host has told us about its outputs dir. */
export const reachable = () => seen;
