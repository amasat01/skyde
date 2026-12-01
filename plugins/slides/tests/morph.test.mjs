import test from "node:test";
import assert from "node:assert/strict";
import { plan } from "../page/morph.js";

test("morph plan keeps common tokens", () => {
  const p = plan("def f(x):\n    return x + 1", "def f(x, y):\n    return x * y");
  const kept = p.keep.map(([i]) => p.a[i].t);
  assert.ok(kept.includes("def") && kept.includes("return"));
  assert.ok(p.b.some((w, j) => !p.keep.some((k) => k[1] === j) && w.t === "y"));
});
