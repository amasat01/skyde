// The graph file format (page/format.js): what parse accepts and refuses by name.
import assert from "node:assert/strict";
import test from "node:test";
import { addNode, deleteNode, parse, serialise } from "../page/format.js";

const graph = (patch = {}) => ({
  format: "mv-graph",
  version: 1,
  nodes: [{ id: "n1", kind: "sine", x: 0, y: 0, params: { freq: 1 } }],
  edges: [],
  ...patch,
});
const text = (g) => JSON.stringify(g);

test("a graph file round-trips through parse and serialise", () => {
  const g = graph();
  assert.deepEqual(parse(serialise(g)), g);
  assert.ok(serialise(g).endsWith("\n"));
});

test("another format or version is refused by name", () => {
  assert.throws(() => parse(text(graph({ format: "other" }))), /format is "other", not "mv-graph"/);
  assert.throws(() => parse(text(graph({ version: 2 }))), /unsupported mv-graph version 2/);
  assert.throws(() => parse("{"), /not a graph file/);
});

test("a malformed node or edge is refused by name", () => {
  const node = { id: "n1", kind: "sine", x: 0, y: 0, params: {} };
  assert.throws(
    () => parse(text(graph({ nodes: [{ ...node, kind: "fft" }] }))),
    /node n1 has kind "fft"/,
  );
  assert.throws(() => parse(text(graph({ nodes: [node, node] }))), /own string `id`/);
  assert.throws(
    () => parse(text(graph({ edges: [{ from: "n1.out", to: "n9.in" }] }))),
    /"n9.in" names no node/,
  );
});

test("addNode picks a free id; deleteNode drops the node and its edges", () => {
  const g = graph({ edges: [{ from: "n1.out", to: "n2.in" }] });
  g.nodes.push({ id: "n2", kind: "scope", x: 1, y: 1, params: {} });
  assert.equal(addNode(g, "gain", 5, 6), "n3");
  assert.deepEqual(g.nodes.at(-1), { id: "n3", kind: "gain", x: 5, y: 6, params: { factor: 1 } });
  assert.throws(() => addNode(g, "fft"), /unknown node kind/);
  deleteNode(g, "n2");
  assert.deepEqual(g.edges, []);
  assert.deepEqual(
    g.nodes.map((n) => n.id),
    ["n1", "n3"],
  );
});
