// The graph file format (docs/FORMATS.md): parsing and writing `*.graph.json`, and the two edits
// the page makes to a graph (add a node, delete a node and its edges). Pure: no DOM.

const FORMAT = "mv-graph";
const VERSION = 1;
/** The kinds of node and the parameters (with defaults) each one has. */
export const KINDS = { sine: { freq: 1 }, gain: { factor: 1 }, add: {}, scope: {} };

const isNumber = (v) => typeof v === "number" && Number.isFinite(v);
const isObject = (v) => typeof v === "object" && v !== null && !Array.isArray(v);

/** Check one edge end (`<node id>.<port>`) against the node ids; throws naming the edge. */
function checkEnd(end, ids, where) {
  const id = typeof end === "string" ? end.split(".")[0] : null;
  if (!ids.has(id)) throw new Error(`${where}: ${JSON.stringify(end)} names no node of the graph`);
}

/** Parse the text of a graph file; refuses another format or version, and a malformed graph. */
export function parse(text) {
  let graph;
  try {
    graph = JSON.parse(text);
  } catch (e) {
    throw new Error(`not a graph file: the text is not JSON (${e.message})`, { cause: e });
  }
  if (graph?.format !== FORMAT)
    throw new Error(
      `not a graph file: format is ${JSON.stringify(graph?.format)}, not "${FORMAT}"`,
    );
  if (graph.version !== VERSION)
    throw new Error(`unsupported ${FORMAT} version ${graph.version}: this app reads ${VERSION}`);
  const { nodes, edges } = graph;
  if (!Array.isArray(nodes) || !Array.isArray(edges))
    throw new Error("graph file: `nodes` and `edges` must be lists");
  const ids = new Set();
  for (const node of nodes) {
    if (!isObject(node) || typeof node.id !== "string" || ids.has(node.id))
      throw new Error("graph file: every node needs its own string `id`");
    ids.add(node.id);
    if (!(node.kind in KINDS))
      throw new Error(
        `graph file: node ${node.id} has kind ${JSON.stringify(node.kind)}; ` +
          `one of ${Object.keys(KINDS)}`,
      );
    if (!isNumber(node.x) || !isNumber(node.y) || !isObject(node.params))
      throw new Error(
        `graph file: node ${node.id} needs numbers \`x\`, \`y\` and an object \`params\``,
      );
  }
  for (const edge of edges) {
    checkEnd(edge?.from, ids, "graph file: edge `from`");
    checkEnd(edge?.to, ids, "graph file: edge `to`");
  }
  return graph;
}

/** The text of a graph file for `graph`. */
export const serialise = (graph) => `${JSON.stringify(graph, null, 2)}\n`;

/** Add a node of `kind` to `graph` (at x, y, or the next free slot); returns its id. */
export function addNode(graph, kind, x, y) {
  if (!(kind in KINDS))
    throw new Error(`unknown node kind ${JSON.stringify(kind)}; one of ${Object.keys(KINDS)}`);
  const taken = new Set(graph.nodes.map((n) => n.id));
  let number = graph.nodes.length + 1;
  while (taken.has(`n${number}`)) number++;
  const count = graph.nodes.length;
  graph.nodes.push({
    id: `n${number}`,
    kind,
    x: x ?? 40 + 37 * count,
    y: y ?? 40 + 23 * count,
    params: { ...KINDS[kind] },
  });
  return `n${number}`;
}

/** Remove node `id` and every edge that ends at it. */
export function deleteNode(graph, id) {
  graph.nodes = graph.nodes.filter((n) => n.id !== id);
  graph.edges = graph.edges.filter((e) => ![e.from, e.to].some((end) => end.split(".")[0] === id));
}
