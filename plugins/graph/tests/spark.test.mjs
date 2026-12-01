// Node tests of the graph views' pure drawing helpers.
import assert from "node:assert/strict";
import { test } from "node:test";
import { sparkPoints } from "../page/spark.js";

test("a sparkline runs the lowest value along the bottom and the highest along the top", () => {
  assert.equal(sparkPoints(Float32Array.of(-1, 0, 1), 100, 40), "0.0,40.0 50.0,20.0 100.0,0.0");
});

test("a flat signal runs through the middle of the box", () => {
  assert.equal(sparkPoints(Float32Array.of(3, 3, 3), 10, 20), "0.0,10.0 5.0,10.0 10.0,10.0");
});

test("a single sample is one point at the left edge", () => {
  assert.equal(sparkPoints(Float32Array.of(7), 10, 20), "0.0,10.0");
});
