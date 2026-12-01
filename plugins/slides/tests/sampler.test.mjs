import test, { afterEach } from "node:test";
import assert from "node:assert/strict";
import vm from "node:vm";
import { loaderSource, sample } from "../page/sampler.js";

/** The logs of every world made, so a test's samples can be released when it ends. */
const worlds = [];

/**
 * Fire the patience timers every world recorded: a sample its test left unanswered (a failed
 * assertion before the reply) is rejected, as the 60 s timer would do, instead of holding the
 * module's one queue and making every later sample wait.
 */
function releaseSamples() {
  for (const log of worlds.splice(0)) for (const [, fire] of log.timers.splice(0)) fire();
}
afterEach(releaseSamples);

/** The browser objects `sample` needs, recorded; `reply(data, fromFrame)` plays a message in. */
function world(open) {
  const log = { opened: [], appended: [], removed: 0, timers: [], asked: [], allowed: [] };
  worlds.push(log);
  let listener = null;
  const frame = {
    contentWindow: { name: "frame" },
    style: {},
    setAttribute(k, v) {
      this[k] = v;
    },
    remove() {
      log.removed += 1;
    },
  };
  const env = {
    web: {
      open: async (options) => {
        log.opened.push(options);
        return (await open?.(log.opened.length)) ?? { origin: "http://127.0.0.1:5", token: "tok" };
      },
      allowPrivate: async (name) => log.allowed.push(name),
    },
    ask: async (question) => {
      log.asked.push(question);
      return answer;
    },
    doc: { createElement: () => frame, body: { append: (el) => log.appended.push(el) } },
    listen: (fn) => (listener = fn),
    unlisten: () => (listener = null),
    nonce: () => "n1",
    after: (ms, fn) => log.timers.push([ms, fn]) && 0,
  };
  const reply = (data, fromFrame = true) =>
    listener({ source: fromFrame ? frame.contentWindow : {}, data });
  let answer = true;
  return {
    env,
    log,
    frame,
    reply,
    listening: () => listener !== null,
    answering: (yes) => (answer = yes),
  };
}

const asked = { url: "https://docs.example/", mode: "dark", script: "(a) => a", args: { x: 1 } };

test("sample: the site opens with the loader, shows in a sandboxed frame, is removed", async () => {
  const w = world();
  const taken = sample(asked, w.env);
  await new Promise((r) => setImmediate(r));
  assert.equal(w.log.opened.length, 1);
  assert.equal(w.log.opened[0].site, asked.url);
  assert.match(w.log.opened[0].script, /"n1"/);
  assert.equal(w.frame.sandbox, "allow-scripts"); // never allow-same-origin
  assert.equal(w.frame.src, "http://127.0.0.1:5/web/tok/theme-sample/");
  assert.deepEqual(w.log.appended, [w.frame]);
  w.reply({ nonce: "n1", result: { ok: 1 } });
  assert.deepEqual(await taken, { ok: 1 });
  assert.equal(w.log.removed, 1);
});

test("sample: a message from another window or with another nonce is ignored", async () => {
  const w = world();
  const taken = sample(asked, w.env);
  await new Promise((r) => setImmediate(r));
  w.reply({ nonce: "n1", result: "forged" }, false);
  w.reply({ nonce: "other", result: "stale" });
  assert.equal(w.listening(), true);
  w.reply({ nonce: "n1", result: "real" });
  assert.equal(await taken, "real");
});

test("sample: an error of the script rejects with its words and the frame is removed", async () => {
  const w = world();
  const taken = sample(asked, w.env);
  await new Promise((r) => setImmediate(r));
  w.reply({ nonce: "n1", error: "boom" });
  await assert.rejects(taken, /boom/);
  assert.equal(w.log.removed, 1);
});

test("sample: a page that does not answer in time rejects naming it", async () => {
  const w = world();
  const taken = sample(asked, w.env);
  await new Promise((r) => setImmediate(r));
  w.log.timers[0][1]();
  await assert.rejects(
    taken,
    /docs\.example\/ did not load within 60 s: check that this Mac can reach it/,
  );
  assert.equal(w.log.removed, 1);
});

test("sample: a file site is opened at its document's name", async () => {
  const w = world();
  const taken = sample({ ...asked, url: "file:///a/b/_build/html/my%20page.html" }, w.env);
  await new Promise((r) => setImmediate(r));
  assert.equal(w.frame.src, "http://127.0.0.1:5/web/tok/theme-sample/my%20page.html");
  w.reply({
    nonce: "n1",
    result: { href: "http://127.0.0.1:5/web/tok/theme-sample/_static/a.css", n: [1] },
  });
  assert.deepEqual(await taken, { href: "file:///a/b/_build/html/_static/a.css", n: [1] });
});

/** The host's refusal of a site on a private network, as `sites.js` rejects it. */
const privateRefusal = (host, address = "10.182.17.56") =>
  Object.assign(new Error(`web_open refused: ${host} is on a private network`), {
    privateSite: { host, address },
  });

const settle = () => new Promise((r) => setImmediate(r));

test("sample: a private site asks once, grants on yes and opens again once", async () => {
  const w = world(async (n) => {
    if (n === 1) throw privateRefusal("nas-a.example");
  });
  const taken = sample({ ...asked, url: "https://nas-a.example/docs/" }, w.env);
  await settle();
  assert.deepEqual(w.log.asked, [
    {
      title: "Allow a site on your private network?",
      lead: "This deck's template is a site on your private network: ",
      command: "nas-a.example (10.182.17.56)",
      yes: "Allow",
    },
  ]);
  assert.deepEqual(w.log.allowed, ["nas-a.example"]);
  assert.equal(w.log.opened.length, 2);
  assert.equal(w.frame.src, "http://127.0.0.1:5/web/tok/theme-sample/");
  w.reply({ nonce: "n1", result: "sampled" });
  assert.equal(await taken, "sampled");
});

test("sample: Not now names host and address and the host is not asked again", async () => {
  const w = world(async () => {
    throw privateRefusal("nas-b.example", "192.168.1.9");
  });
  w.answering(false);
  const message = /nas-b\.example is on a private network \(192\.168\.1\.9\) and was not allowed/;
  await assert.rejects(sample({ ...asked, url: "https://nas-b.example/" }, w.env), message);
  await assert.rejects(sample({ ...asked, url: "https://nas-b.example/x" }, w.env), message);
  assert.equal(w.log.asked.length, 1);
  assert.deepEqual(w.log.allowed, []);
  assert.equal(w.log.opened.length, 2); // each sample opened once and was refused; no retry
});

test("sample: several samples of one private host share one question", async () => {
  const allowedHosts = new Set();
  const w = world(async () => {
    if (!allowedHosts.has("nas-c.example")) throw privateRefusal("nas-c.example");
  });
  w.env.web.allowPrivate = async (name) => allowedHosts.add(name);
  const first = sample({ ...asked, url: "https://nas-c.example/a" }, w.env);
  const second = sample({ ...asked, url: "https://nas-c.example/b" }, w.env);
  await settle();
  w.reply({ nonce: "n1", result: 1 });
  assert.equal(await first, 1);
  await settle();
  w.reply({ nonce: "n1", result: 2 });
  assert.equal(await second, 2);
  assert.equal(w.log.asked.length, 1);
});

test("sample: another refusal, or a second private one after yes, is final", async () => {
  const plain = world(async () => {
    throw new Error("web_open refused: bad item id");
  });
  await assert.rejects(sample(asked, plain.env), /bad item id/);
  assert.equal(plain.log.asked.length, 0);
  const stubborn = world(async () => {
    throw privateRefusal("nas-d.example");
  });
  await assert.rejects(
    sample({ ...asked, url: "https://nas-d.example/" }, stubborn.env),
    /nas-d\.example is on a private network/,
  );
  assert.equal(stubborn.log.opened.length, 2); // asked once, retried once, then rejected
});

test("loaderSource: after load it sets the mode, runs the script and answers", async () => {
  const posted = [];
  const listeners = {};
  const element = (dataset, has) => ({ dataset, hasAttribute: (n) => has.includes(n) });
  const sandbox = {
    parent: { postMessage: (m) => posted.push(m) },
    addEventListener: (name, fn) => (listeners[name] = fn),
    setTimeout: (fn) => fn(),
    document: {
      createElement: () => ({}),
      head: { append() {} },
      documentElement: element({}, ["data-theme"]),
      body: element({}, []),
      fonts: { ready: Promise.resolve() },
    },
  };
  vm.createContext(sandbox);
  vm.runInContext(loaderSource("n9", "dark", "(a) => a.x + 1", { x: 41 }), sandbox);
  await listeners.load();
  assert.equal(JSON.stringify(posted), '[{"nonce":"n9","result":42}]'); // another realm's objects
  assert.equal(sandbox.document.documentElement.dataset.theme, "dark");
  assert.equal(sandbox.document.body.dataset.theme, undefined); // the body has no data-theme
  vm.runInContext(loaderSource("n9", "dark", "() => { throw new Error('bad'); }", null), sandbox);
  await listeners.load();
  assert.equal(JSON.stringify(posted[1]), '{"nonce":"n9","error":"bad"}');
});

test("sample: a sample its test abandoned does not hold the next one", async () => {
  const abandoned = world();
  const left = sample(asked, abandoned.env).catch((error) => error);
  await new Promise((r) => setImmediate(r));
  assert.equal(abandoned.log.opened.length, 1); // never answered: the queue is held
  releaseSamples();
  assert.match((await left).message, /did not load within/);
  const next = world();
  const taken = sample(asked, next.env);
  await new Promise((r) => setImmediate(r));
  assert.equal(next.log.opened.length, 1);
  next.reply({ nonce: "n1", result: { ok: true } });
  assert.deepEqual(await taken, { ok: true });
});
