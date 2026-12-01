// `host.web.open` (frontend/sites.js): the request goes out as a `web_open` op with a site, the
// `web` event of that id resolves it, an `error` event of `web_open` refuses the request its tag
// names.
import assert from "node:assert/strict";
import test from "node:test";
import * as sites from "../../frontend/sites.js";

const sent = [];
let connected = true;
sites.init((op) => connected && (sent.push(op), true));

test("a site request goes out as web_open and the web event of its id answers it", async () => {
  const asked = sites.open({
    id: "s1",
    site: "https://docs.example/",
    script: "go()",
  });
  assert.deepEqual(sent.at(-1), {
    op: "web_open",
    id: "s1",
    tag: "s1",
    site: "https://docs.example/",
    script: "go()",
  });
  assert.equal(sites.event({ ev: "web", id: "other", origin: "o", token: "t" }), false);
  const answer = {
    ev: "web",
    id: "s1",
    origin: "http://127.0.0.1:5",
    token: "tok",
  };
  assert.equal(sites.event(answer), true);
  assert.deepEqual(await asked, { origin: "http://127.0.0.1:5", token: "tok" });
  assert.equal(sites.event(answer), false); // answered once
});

test("a script is left out of the op when there is none", () => {
  sites.open({ id: "s2", site: "about:blank" }).catch(() => {});
  assert.equal("script" in sent.at(-1), false);
  sites.failed({ ev: "error", op: "web_open", tag: "s2", msg: "cleanup" });
});

test("an error event of web_open refuses the request its tag names, not another", async () => {
  const first = sites.open({ id: "a", site: "about:blank" });
  const second = sites.open({ id: "b", site: "ftp://x/" });
  // an error with no tag (a deck's own {web} item) is not a site request's
  assert.equal(sites.failed({ ev: "error", op: "web_open", msg: "a deck item" }), false);
  const refusal = {
    ev: "error",
    op: "web_open",
    tag: "b",
    msg: "site refused: not an http(s) URL",
  };
  assert.equal(sites.failed(refusal), true);
  await assert.rejects(second, /web_open refused: site refused: not an http\(s\) URL/);
  assert.equal(sites.event({ ev: "web", id: "a", origin: "o", token: "t" }), true);
  assert.deepEqual(await first, { origin: "o", token: "t" });
  assert.equal(sites.failed(refusal), false); // answered once
});

test("a request while not connected is refused by name", async () => {
  connected = false;
  await assert.rejects(sites.open({ id: "c", site: "about:blank" }), /not connected to the host/);
  connected = true;
});
