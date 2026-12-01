// Sites shown through the host's web proxy for a plugin page (`host.web.open`): a document of an
// http(s) address or of the workspace, with a script of the page's choosing added to it. The page
// asks `web_open` with a `site`; the host answers a `web` event with the origin and the item's
// token, or an `error` event. The op carries its id as its `tag`, which the host's error event
// echoes, so a refusal reaches the request it answers. A site on a private network the user has
// not allowed is refused with `private_site: {host, address}`; the rejection carries it as
// `privateSite`, so the page can ask the user instead of reading the message.

let sendOp; // the host connection's `send(op) -> sent`
const waiting = []; // {id, resolve, reject}, oldest first

/** Receive the connection's `send` from main.js. */
export const init = (send) => {
  sendOp = send;
};

/**
 * Ask the host to show `site` as item `id` with `script` added; resolves `{origin, token}` (the
 * site is at `<origin>/web/<token>/<id>/`), rejects with the host's words when it refuses.
 */
export function open({ id, site, script }) {
  return new Promise((resolve, reject) => {
    const op = {
      op: "web_open",
      id,
      tag: id,
      site,
      ...(script ? { script } : {}),
    };
    if (!sendOp(op)) return reject(new Error("web_open: not connected to the host"));
    waiting.push({ id, resolve, reject });
  });
}

/** A `web` event: true when it answers a site request. */
export function event(ev) {
  const at = waiting.findIndex((w) => w.id === ev.id);
  if (at < 0) return false;
  waiting.splice(at, 1)[0].resolve({ origin: ev.origin, token: ev.token });
  return true;
}

/** An `error` event of `web_open`: true when it refuses a site request (matched by its tag). */
export function failed(ev) {
  const at = waiting.findIndex((w) => w.id === ev.tag);
  if (at < 0) return false;
  const refusal = new Error(`web_open refused: ${ev.msg}`);
  waiting.splice(at, 1)[0].reject(Object.assign(refusal, { privateSite: ev.private_site }));
  return true;
}
