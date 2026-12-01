// The slides page half's one door to the host: the host API object (docs/PLUGINS.md) that the
// host hands to the half's start(host). Deck modules reach the host only through `host`; they
// read it when they run, never while they are being imported, because it is set at start.

/**
 * The slides plugin's host API, null until the host starts the page half.
 * @type {any}
 */
export let host = null;

/** Keep `api`, the host API object start(host) received; it is set once per page. */
export function setHost(api) {
  if (host) throw new Error("host.js: the host API is set once per page");
  host = api;
}
