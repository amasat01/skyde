// The page request `sample {url, mode, script, args}` of the slides service: the computed styles
// of a web page or a built docs folder, taken here instead of by a browser the service would
// drive. The page asks the host to show `url` on the web origin with a script added (`host.web`,
// docs/PROTOCOL.md `web_open` with `site`), loads it in a hidden sandboxed frame, and receives the
// script's answer by postMessage. The frame is an opaque origin: it reaches nothing of this page.
// A site on a private network is read only for a host the user allowed: the host refuses it with
// the host and address, the page asks the user (once per host per run) and opens the site again.
import { host } from "./host.js";

// the laptop-sized window the real page is sampled at
const VIEWPORT = { width: 1440, height: 900 };
// patience for a page to load and answer
const PATIENCE_MS = 60_000;
// the one web item the sampler uses: samples are taken one at a time
const SITE_ID = "theme-sample";
// the time fonts and transitions get to settle after the page's load event
const SETTLE_MS = 300;

/**
 * The script the host adds to the site's documents. After the page's load it switches the colour
 * mode the page's own way (a `data-theme` or `data-mode` attribute, where the page has one), turns
 * transitions off, waits for the fonts, runs `script` (a function expression) on `args` and posts
 * `{nonce, result}` or `{nonce, error}` to this page.
 */
export function loaderSource(nonce, mode, script, args) {
  return `(() => {
  const nonce = ${JSON.stringify(nonce)}, mode = ${JSON.stringify(mode)};
  const send = (message) => parent.postMessage({ nonce, ...message }, "*");
  // the sandbox gives the site no storage and reading it throws, where a first visit finds it
  // empty: the site's own scripts get an empty storage that lives as long as the frame
  for (const name of ["localStorage", "sessionStorage"]) {
    try {
      globalThis[name];
    } catch {
      const items = new Map();
      const storage = {
        getItem: (key) => items.get(String(key)) ?? null,
        setItem: (key, value) => void items.set(String(key), String(value)),
        removeItem: (key) => void items.delete(String(key)),
        clear: () => items.clear(),
        key: (index) => [...items.keys()][index] ?? null,
        get length() {
          return items.size;
        },
      };
      Object.defineProperty(globalThis, name, { value: storage, configurable: true });
    }
  }
  addEventListener("load", async () => {
    try {
      const style = document.createElement("style");
      style.textContent = "*{transition:none!important;animation:none!important}";
      document.head.append(style);
      const h = document.documentElement, b = document.body;
      if (h.hasAttribute("data-theme") || h.hasAttribute("data-mode")) {
        h.dataset.theme = mode;
        h.dataset.mode = mode;
      }
      if (b.hasAttribute("data-theme")) b.dataset.theme = mode;
      await document.fonts.ready;
      await new Promise((done) => setTimeout(done, ${SETTLE_MS}));
      const run = (0, eval)(${JSON.stringify(`(${script})`)});
      send({ result: await run(${JSON.stringify(args ?? null)}) });
    } catch (error) {
      send({ error: String((error && error.message) || error) });
    }
  });
})();`;
}

/** The browser objects a sample needs (a test hands in its own). */
const browser = () => ({
  web: host.web,
  ask: host.ui.trust,
  doc: document,
  listen: (fn) => addEventListener("message", fn),
  unlisten: (fn) => removeEventListener("message", fn),
  nonce: () => crypto.randomUUID(),
  after: (ms, fn) => setTimeout(fn, ms),
});

/** `value` with `from` turned into `to` in every string it holds. */
function remap(value, from, to) {
  if (typeof value === "string") return value.replaceAll(from, to);
  if (Array.isArray(value)) return value.map((v) => remap(v, from, to));
  if (value && typeof value === "object")
    return Object.fromEntries(Object.entries(value).map(([k, v]) => [k, remap(v, from, to)]));
  return value;
}

/** The file name a `file:` site is opened at (its folder is served), "" for any other site. */
const entryOf = (url) => (url.startsWith("file:") ? decodeURIComponent(url.split("/").pop()) : "");

// the user's answer per private-network host, for this run of the page: asked once, even when
// several samples need the host
const answers = new Map();

/** Whether the user allows `site` ({host, address}) on their private network; remembered. */
function allowed({ host: name, address }, env) {
  if (!answers.has(name)) {
    answers.set(
      name,
      (async () => {
        const yes = await env.ask({
          title: "Allow a site on your private network?",
          lead: "This deck's template is a site on your private network: ",
          command: `${name} (${address})`,
          yes: "Allow",
        });
        if (yes) await env.web.allowPrivate(name);
        return yes;
      })().catch((error) => {
        answers.delete(name); // a failed grant is asked again at the next sample
        throw error;
      }),
    );
  }
  return answers.get(name);
}

/** The host's answer to opening `options`, after the user's yes when the site is private. */
async function openSite(options, env) {
  try {
    return await env.web.open(options);
  } catch (error) {
    const site = error.privateSite;
    if (!site) throw error;
    if (!(await allowed(site, env)))
      throw new Error(`${site.host} is on a private network (${site.address}) and was not allowed`);
    return env.web.open(options); // once: a second refusal is the host's last word
  }
}

async function take({ url, mode, script, args }, env) {
  const nonce = env.nonce();
  const { origin, token } = await openSite(
    { id: SITE_ID, site: url, script: loaderSource(nonce, mode, script, args) },
    env,
  );
  const frame = env.doc.createElement("iframe");
  frame.setAttribute("sandbox", "allow-scripts"); // never allow-same-origin
  frame.referrerPolicy = "no-referrer";
  frame.title = "Theme sample";
  // the page inside takes its prefers-color-scheme from the frame's color-scheme (in WebKit)
  frame.style.cssText =
    `position:fixed;left:-20000px;top:0;border:0;width:${VIEWPORT.width}px;` +
    `height:${VIEWPORT.height}px;pointer-events:none;color-scheme:${mode}`;
  const answered = new Promise((resolve, reject) => {
    const timer = env.after(PATIENCE_MS, () =>
      reject(
        new Error(
          `${url} did not load within ${PATIENCE_MS / 1000} s: check that this Mac can reach it` +
            " (a site on a private network needs that network or its VPN)",
        ),
      ),
    );
    env.listen(function onMessage(event) {
      // an opaque origin has no name to compare: the frame's window and the nonce identify it
      if (event.source !== frame.contentWindow || event.data?.nonce !== nonce) return;
      env.unlisten(onMessage);
      clearTimeout(timer);
      if ("error" in event.data) reject(new Error(event.data.error));
      else resolve(event.data.result);
    });
  });
  const root = `${origin}/web/${encodeURIComponent(token)}/${SITE_ID}/`;
  frame.src = root + encodeURIComponent(entryOf(url));
  env.doc.body.append(frame);
  try {
    const result = await answered;
    // a folder is served by the host, but its files are known by their own addresses
    return url.startsWith("file:")
      ? remap(result, root, url.slice(0, url.lastIndexOf("/") + 1))
      : result;
  } finally {
    frame.remove();
  }
}

let queue = Promise.resolve();

/**
 * Answer a `sample` request: the result of `script(args)` run in `url` loaded in a hidden frame.
 * Requests run one after another (they share one web item).
 */
export function sample(params, env = browser()) {
  const run = queue.then(() => take(params, env));
  queue = run.catch(() => {});
  return run;
}
