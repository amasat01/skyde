// The host connection: the page token, authenticated fetch, and the one WebSocket with reconnect.
// Imported by nearly every module that talks to the host (docio, runtime, files, export,
// ...). The token comes from the page URL and is sent as a query parameter; no S state is touched.
// A text frame is one JSON event; a binary frame is a bus message that carries an array.
import { decodeFrame } from "./busclient.js";

export const token = new URLSearchParams(location.search).get("token") || "";

/** The same-origin URL `url` with the page token appended as a query parameter. */
export const authorised = (url) =>
  `${url}${url.includes("?") ? "&" : "?"}token=${encodeURIComponent(token)}`;

/** The URL of the file `path` under the file root (its segments already URL-encoded). */
export const fileUrl = (path) => authorised(`/files/${path}`);

/** fetch(path) with the page token appended as a query parameter. */
export const api = (path, init) => fetch(authorised(path), init);

/**
 * Give the host the outcome of a request it asked of this page (an `agent_request`, a
 * `page_request`): `body` is `{result}`, or with `failed` `{message}`, which ends the request with
 * that reason. Throws when the host does not take it.
 */
export async function answerPageRequest(id, body, failed = false) {
  const res = await api(`/api/page-request/${id}${failed ? "/failed" : ""}`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(body),
  });
  if (!res.ok) throw new Error(await res.text());
}

const RECONNECT_MIN_MS = 1000,
  RECONNECT_MAX_MS = 10000; // backoff doubles from min up to max
let ws,
  delay = RECONNECT_MIN_MS;

/** Open the host socket; reconnects with backoff. Handlers: onEvent(obj), onClose(). */
export function connect({ onEvent, onClose }) {
  // a plugin window says so: the host asks only the editor page to draw or answer
  const role = new URLSearchParams(location.search).has("window") ? "presenter" : "editor";
  ws = new WebSocket(`ws://${location.host}/ws?token=${encodeURIComponent(token)}&role=${role}`);
  ws.binaryType = "arraybuffer";
  ws.onopen = () => {
    delay = RECONNECT_MIN_MS; // a successful connection resets the backoff
  };
  ws.onmessage = (m) =>
    onEvent(typeof m.data === "string" ? JSON.parse(m.data) : decodeFrame(m.data));
  ws.onclose = () => {
    onClose();
    setTimeout(() => connect({ onEvent, onClose }), delay);
    delay = Math.min(delay * 2, RECONNECT_MAX_MS);
  };
}

/** True when the host socket is open. */
export const isOpen = () => ws?.readyState === 1;

/** Send one op to the host. Returns false when the socket is not open (nothing was sent). */
export function send(op) {
  if (ws?.readyState !== 1) return false;
  ws.send(JSON.stringify(op));
  return true;
}
