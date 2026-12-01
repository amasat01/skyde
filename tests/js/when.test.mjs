// The condition language of manifests (frontend/when.js): grammar, truthiness and refusals by name.
import assert from "node:assert/strict";
import test from "node:test";
import { compile, keysOf, WhenError } from "../../frontend/when.js";

const holds = (source, context) => compile(source)((key) => context[key]);

test("a bare key is its truthiness", () => {
  assert.equal(holds("doc.dirty", { "doc.dirty": true }), true);
  assert.equal(holds("doc.dirty", {}), false);
  assert.equal(holds("doc.dirty", { "doc.dirty": "" }), false);
});

test("== and != compare a key with a quoted string", () => {
  assert.equal(holds("view == 'echo.edit'", { view: "echo.edit" }), true);
  assert.equal(holds("view == 'echo.edit'", { view: "code" }), false);
  assert.equal(holds("view != 'code'", { view: "echo.edit" }), true);
  assert.equal(holds("'a' == 'a'", {}), true);
});

test("! binds tighter than &&, and && tighter than ||", () => {
  const context = { a: true, b: false, c: true };
  assert.equal(holds("!b && c", context), true);
  assert.equal(holds("a || b && !c", context), true); // a || (b && !c)
  assert.equal(holds("(a || b) && !c", context), false);
  assert.equal(holds("!!a", context), true);
});

test("a key may use upper case after its first letter", () => {
  assert.equal(holds("kernel.state != 'idle' && presentingNow", { presentingNow: 1 }), true);
});

test("a malformed condition is refused and the message quotes it", () => {
  for (const source of [
    "",
    "   ",
    "a &&",
    "(a",
    "a b",
    "== a",
    "a ==",
    "a = b",
    "A",
    "'open",
    "a ) b",
  ]) {
    assert.throws(
      () => compile(source),
      (e) => e instanceof WhenError && e.message.includes(`"${source}"`),
      source,
    );
  }
});

test("source text is never evaluated as script", () => {
  assert.throws(() => compile("alert(1)"), WhenError);
  assert.throws(() => compile("a.b()"), WhenError);
});

test("keysOf names the context keys a condition reads, and refuses a malformed one", () => {
  assert.deepEqual(
    [...keysOf("view == 'a' && (selection.kind == 'b' || !doc.dirty)")],
    ["view", "selection.kind", "doc.dirty"],
  );
  assert.throws(() => keysOf("view =="), WhenError);
});
