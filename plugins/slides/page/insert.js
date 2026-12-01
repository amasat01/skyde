// Insert: the generic insert() for any block kind, web items, images and their upload, and the
// one-line text dialog. Imported by editor.js, format.js and menus.js. Edits go through app.edit
// (one undo step each) and the new block is selected. Reads stageRect() (the stage size) for image
// aspect ratios.
import { base64Of } from "./deckblob.js";
import * as E from "./edit.js";
import { mediaUrl } from "./deckdoc.js";
import { DEFAULT, app, editBlock, rect, select, slotOf, stageRect, editArea } from "./editcore.js";
import { $, D } from "./deckstate.js";
import { host } from "./host.js";

// --- insert and images
// the id an output / media / gauges / terminal / web block has by construction (see edit.js
// insertBlock); "" = allocate a new one
const derivedKey = (kind, content, attrs) => {
  if (kind === "output") return "output:" + content;
  if (kind === "media") return "media:" + (content || "*");
  if (kind === "gauges" || kind === "terminal") return kind;
  if (kind === "qr") return "qr:" + content;
  if (kind === "web") return `web:${content}${attrs ? "@" + attrs : ""}`;
  return "";
};
/**
 * Insert a block of `kind` on the current slide at rect `r` (percent of the stage; defaults per
 * kind), select it, and for text start editing. `attrs` is the web port.
 */
export function insert(kind, content, r = DEFAULT[kind], attrs) {
  // singleton-style kinds have a derived, stable id; everything else gets a fresh one from E.newId
  // inside the edit
  let blockKey = derivedKey(kind, content, attrs);
  app.edit((t) =>
    E.insertBlock(t, app.cur(), {
      kind,
      rect: r,
      content,
      attrs,
      id: blockKey ? undefined : (blockKey = E.newId(t, kind)),
    }),
  );
  select(blockKey);
  if (kind === "text") {
    const s = slotOf(blockKey);
    if (s) {
      editBlock(s);
      editArea.select();
    }
  }
}
/** Modal one-line question. Resolves the trimmed answer, or null when cancelled. */
export const askText = (label, value = "") =>
  new Promise((ok) => {
    const d = $("ask");
    $("ask-l").firstElementChild.textContent = label;
    $("ask-in").value = value;
    d.returnValue = "";
    d.onclose = () => ok(d.returnValue === "ok" ? $("ask-in").value.trim() : null);
    $("ask-x").onclick = () => d.close("cancel");
    d.showModal();
    $("ask-in").select();
  });
/** Insert > Web: asks for an http(s) address or a host port and inserts a {web} block. */
export async function addWeb() {
  // Insert > Web: an http(s) address, or a port of the host (shown through its forward)
  const v = await askText("Web address, or a port on the host");
  if (!v) return;
  const port = /^\d{1,5}$/.test(v) ? v : "";
  if (!port && !/^https?:\/\//.test(v))
    return app.toast("Enter an http(s) address or a port number");
  insert("web", port ? "/" : v, { x: 10, y: 25, w: 80, h: 55 }, port);
}
/** Upload an image next to the deck. Resolves its deck-relative path, or null after a toast. */
export async function uploadImage(file) {
  // next to the deck: the deck-relative path, or null (with a toast)
  if (!file?.type.startsWith("image/")) return app.toast("Only image files can be added") ?? null;
  try {
    const body = await host.api("asset", {
      path: D.deckPath,
      name: file.name || "image.png",
      bytes: await base64Of(file),
    });
    return body.path;
  } catch (e) {
    return app.toast(e.message || `Upload failed (${e.status})`) ?? null;
  }
}
/**
 * Upload `file` and insert it as an image block centred on `at` (percent of the stage; default
 * centre), at most 40% wide, with its natural aspect ratio.
 */
export async function addImage(file, at) {
  const path = await uploadImage(file);
  if (!path) return;
  const body = { path };
  const [nw, nh] = await new Promise((ok) => {
    const i = new Image();
    i.onload = () => ok([i.naturalWidth, i.naturalHeight]);
    i.onerror = () => ok([4, 3]);
    i.src = mediaUrl(body.path);
  });
  const s = stageRect(),
    w = Math.max(8, Math.min(40, (nw / D.stageSize.w) * 100)),
    // the block's rect is in % of the stage, so convert the image's aspect ratio through the stage
    // size
    h = (((w * nh) / nw) * s.width) / s.height,
    c = at || { x: 50, y: 50 };
  insert("image", body.path, {
    x: Math.max(0, Math.min(100 - w, c.x - w / 2)),
    y: Math.max(0, Math.min(100 - h, c.y - h / 2)),
    w,
    h,
  });
}
