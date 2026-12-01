// {web} items: an iframe on an app of the target host (`:port:` -> the host's separate web origin,
// /web/<item token>/<id>/, opened on first view) or a full URL as is. Called from the host
// renderers that plugin pages mount (fill) and runtime.js (event); init() is given the app hooks
// {send, toast} by main.js. SECURITY: the
// frame gets only its own item's token from the host; the page's main token never goes into a
// frame URL.
import * as sites from "./sites.js";
import { saveActive } from "./views.js";

let app; // hooks from main.js: {send, toast}
const waiting = new Map(); // web id -> {frame, path}
/** Receive the app hooks ({send, toast}) from main.js. */
export const init = (a) => {
  app = a;
  sites.init(a.send);
};
// no allow-same-origin: the framed app must not reach the page's origin, storage or token
const SANDBOX = "allow-scripts allow-forms allow-popups"; // never allow-same-origin
// stable short frame id from port+path (a 31-multiplier string hash, base 36)
const idOf = (s) => "w" + [...s].reduce((h, c) => (h * 31 + c.charCodeAt(0)) >>> 0, 7).toString(36);

/** The host opened the forward: point the waiting frame at the proxy. */
export function event(ev) {
  if (sites.event(ev)) return; // a site a plugin page asked for, not a {web} item
  const w = waiting.get(ev.id);
  if (!w) return;
  // a base-path item (the app is started under /web/<id>/) loads with its item token once, which
  // sets the cookie for its assets
  const p = w.path.replace(/^\//, "");
  w.frame.src = w.base
    ? `${ev.origin}/web/${ev.id}/${p}?token=${encodeURIComponent(ev.token)}`
    : `${ev.origin}/web/${encodeURIComponent(ev.token)}/${ev.id}/${p}`;
}

/**
 * Build the iframe for a {web} item into `slot`; it is opened lazily, the first time the slot is
 * visible on the stage.
 */
export function fill(slot, it) {
  const port = parseInt(it.opts.port),
    url = it.for || "/",
    frame = Object.assign(document.createElement("iframe"), {
      className: "web",
      referrerPolicy: "no-referrer",
      title: "Web item",
    });
  frame.setAttribute("sandbox", SANDBOX);
  slot.append(frame);
  const open = async () => {
    if (!port) {
      if (/^https?:\/\//.test(url)) frame.src = url;
      return;
    }
    const base = it.opts.base === "true" || it.opts.base === "",
      id = base ? it.opts.id || idOf(`${port}${url}`) : idOf(`${port}${url}`);
    // The host opens only the targets of the document file on disk, so the active view's
    // unsaved changes are written first (awaited), then we ask.
    await saveActive();
    waiting.set(id, { frame, path: url, base });
    if (!app.send({ op: "web_open", id, port, ...(base ? { base: true } : {}) }))
      app.toast("Can't open the web item: not connected to the host.");
  };
  new IntersectionObserver((es, io) => {
    if (es.some((e) => e.isIntersecting) && slot.closest("#stage")) {
      io.disconnect();
      open();
    }
  }).observe(slot); // lazily, on first view
}
