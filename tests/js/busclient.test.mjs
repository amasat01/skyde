// The page's bus client (frontend/busclient.js): frame decoding and delivery once per frame.
import assert from "node:assert/strict";
import test from "node:test";
import { createBus, decodeFrame } from "../../frontend/busclient.js";

function frame(header, bytes) {
  const head = new TextEncoder().encode(JSON.stringify(header)),
    out = new Uint8Array(4 + head.length + bytes.length);
  new DataView(out.buffer).setUint32(0, head.length, true);
  out.set(head, 4);
  out.set(bytes, 4 + head.length);
  return out.buffer;
}

test("a binary frame decodes to a bus event with a typed array", () => {
  const floats = new Float32Array([1.5, -2]),
    ev = decodeFrame(
      frame(
        {
          ev: "bus",
          topic: "echo/a/n1",
          seq: 3,
          t: 9,
          dtype: "f32",
          shape: [2],
        },
        new Uint8Array(floats.buffer),
      ),
    );
  assert.equal(ev.topic, "echo/a/n1");
  assert.equal(ev.seq, 3);
  assert.deepEqual([...ev.value], [1.5, -2]);
  assert.deepEqual(ev.value.shape, [2]);
  assert.equal(ev.value.dtype, "f32");
});

test("an unknown dtype is refused by name", () => {
  assert.throws(
    () => decodeFrame(frame({ topic: "t", dtype: "f16", shape: [1] }, new Uint8Array(2))),
    /unknown dtype f16/,
  );
});

test("latest delivers the newest message per frame; since_last_render the list", () => {
  const ops = [],
    frames = [],
    bus = createBus(
      (op) => ops.push(op),
      (fn) => frames.push(fn),
    ),
    newest = [],
    lists = [];
  bus.subscribe("a/x", "latest", (m) => newest.push(m.seq));
  bus.subscribe("a/y", "since_last_render", (ms) => lists.push(ms.map((m) => m.seq)));
  assert.deepEqual(
    ops.map((o) => [o.op, o.topic, o.mode]),
    [
      ["bus_subscribe", "a/x", "latest"],
      ["bus_subscribe", "a/y", "since_last_render"],
    ],
  );
  for (const seq of [1, 2, 3]) {
    bus.event({ topic: "a/x", seq });
    bus.event({ topic: "a/y", seq });
  }
  assert.equal(frames.length, 2); // one scheduled frame per topic, however many messages
  frames.forEach((fn) => fn());
  assert.deepEqual(newest, [3]);
  assert.deepEqual(lists, [[1, 2, 3]]);
});

test("the last callback to stop unsubscribes; a second mode on one topic is refused", () => {
  const ops = [],
    bus = createBus(
      (op) => ops.push(op),
      () => {},
    ),
    off = bus.subscribe("a/x", "latest", () => {}),
    off2 = bus.subscribe("a/x", "latest", () => {});
  assert.throws(() => bus.subscribe("a/x", "since_last_render", () => {}), /already followed/);
  off();
  assert.equal(ops.filter((o) => o.op === "bus_unsubscribe").length, 0);
  off2();
  assert.equal(ops.at(-1).op, "bus_unsubscribe");
});

test("a new socket is told every followed topic again, since the host forgets them", () => {
  const ops = [],
    bus = createBus(
      (op) => ops.push(op),
      () => {},
    );
  bus.subscribe("a/x", "latest", () => {});
  const stop = bus.subscribe("a/y", "since_last_render", () => {});
  stop();
  ops.length = 0;
  bus.hello();
  assert.deepEqual(ops, [{ op: "bus_subscribe", topic: "a/x", mode: "latest" }]);
});
