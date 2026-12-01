// The graph plugin's page half: the `graph` file kind, its edit view (nodes and edges drawn as SVG,
// a node can be selected), its presented view for slides (select a node, a still picture), the
// live sparkline of every scope node, the Graph ribbon commands, the Inspector pane and the page
// tools an agent uses. Every edit goes through the shared document (`doc.edit`), so it is one undo
// step whoever makes it.
import { addNode, deleteNode, parse, serialise } from "./format.js";
import { sparkPoints, svgToPng } from "./spark.js";

const NODE_W = 140;
const NODE_H = 48;
const SPARK_H = 36; // a scope node has this much room under its labels for its sparkline
const heightOf = (node) => NODE_H + (node.kind === "scope" ? SPARK_H + 8 : 0);
const GRID = 20; // the step positions round to while "Snap to grid" is on

const svg = (tag, attrs = {}, text) => {
  const e = document.createElementNS("http://www.w3.org/2000/svg", tag);
  for (const [name, value] of Object.entries(attrs)) e.setAttribute(name, String(value));
  if (text) e.textContent = text;
  return e;
};

/** Start the page half with the host API `host`; answers the page half's members. */
export function start(host) {
  const selected = () => host.context.get("selection.ids") ?? [];
  const select = (id) => host.selection.set(id ? "graph.node" : "", id ? [id] : []);
  const snap = (v) => (host.context.get("graph.snap") ? Math.round(v / GRID) * GRID : v);

  /**
   * Draw `doc`'s graph into `box`: nodes marked by `selection()`, a sparkline polyline in every
   * scope node (stroked with the theme's accent, read now), `onSelect(id)` on a click.
   */
  function draw(box, doc, { selection, onSelect, error }) {
    const { nodes, edges } = doc.value,
      byId = new Map(nodes.map((n) => [n.id, n])),
      accent = getComputedStyle(box).getPropertyValue("--chrome-accent").trim(),
      canvas = svg("svg", { class: "graph-canvas", width: "100%", height: "100%" });
    canvas.addEventListener("click", () => onSelect(""));
    for (const { from, to } of edges) {
      const a = byId.get(from.split(".")[0]),
        b = byId.get(to.split(".")[0]);
      canvas.append(
        svg("line", {
          class: "edge",
          x1: a.x + NODE_W,
          y1: a.y + heightOf(a) / 2,
          x2: b.x,
          y2: b.y + heightOf(b) / 2,
        }),
      );
    }
    for (const node of nodes) {
      const g = svg("g", { class: "node", "data-id": node.id, tabindex: 0 });
      g.classList.toggle("selected", selection().includes(node.id));
      g.append(
        svg("rect", { x: node.x, y: node.y, width: NODE_W, height: heightOf(node), rx: 8 }),
        svg("text", { x: node.x + 12, y: node.y + 21 }, node.kind),
        svg("text", { class: "id", x: node.x + 12, y: node.y + 37 }, node.id),
      );
      if (node.kind === "scope")
        g.append(
          svg("polyline", {
            class: "spark",
            "data-node": node.id,
            transform: `translate(${node.x + 8} ${node.y + NODE_H})`,
            fill: "none",
            stroke: accent,
            "stroke-width": 1.5,
          }),
        );
      g.addEventListener("click", (e) => (e.stopPropagation(), onSelect(node.id)));
      canvas.append(g);
    }
    if (error) canvas.append(svg("text", { class: "error", x: 12, y: 20 }, error));
    box.replaceChildren(canvas);
  }

  let leases = 0; // numbers this page's views, so the service tells their leases apart

  /**
   * Show `ctx.doc` in `box` and keep it alive in the service while shown, through the mount's
   * own `ctx.service` and `ctx.bus` (a still waits for this view's work only): lease the graph
   * (`run`, again after every change), follow each scope topic into its sparkline, redraw on a
   * theme change (the sparkline stroke is a resolved colour). Answers the view's members.
   */
  function show(box, { doc, service, bus }, options) {
    const lease = `v${++leases}`;
    let offs = [],
      error = "";
    const redraw = () => draw(box, doc, { ...options, error }),
      unfollow = () => (offs.forEach((off) => off()), (offs = [])),
      run = () =>
        service
          .call("run", { doc: doc.path, view: lease, graph: doc.value })
          .then(({ topics }) => {
            unfollow();
            for (const [id, topic] of Object.entries(topics))
              offs.push(
                bus.subscribe(topic, "latest", ({ value }) =>
                  box
                    .querySelector(`.spark[data-node="${id}"]`)
                    ?.setAttribute("points", sparkPoints(value, NODE_W - 16, SPARK_H)),
                ),
              );
          })
          .catch((e) => ((error = e.message), redraw())),
      stop = () => (
        unfollow(),
        service.call("stop", { doc: doc.path, view: lease }).catch(() => {})
      ),
      changed = doc.on("change", () => (redraw(), run())),
      themed = host.theme.on("change", redraw);
    redraw();
    run();
    return {
      redraw,
      pause: stop,
      resume: () => (redraw(), run()),
      unmount: () => (changed(), themed(), stop()),
      still: () => svgToPng(box.querySelector("svg"), box.clientWidth, box.clientHeight),
    };
  }

  const edit = (label, fn) => host.documents.active()?.edit(fn, label);

  return {
    files: { graph: { parse, serialise } },
    views: {
      edit: {
        mount: (box, ctx) => show(box, ctx, { selection: selected, onSelect: select }),
      },
      present: {
        mount(box, ctx) {
          const { state, interact } = ctx;
          let chosen = state?.selected ?? "";
          const view = show(box, ctx, {
            selection: () => [chosen],
            // only the declared interaction "select" works on a slide
            onSelect: (id) => interact("select", () => ((chosen = id), view.redraw())),
          });
          return { ...view, state: () => ({ selected: chosen }) };
        },
      },
    },
    commands: {
      "graph.addnode": () => {
        const doc = host.documents.active();
        let id;
        doc.edit((g) => {
          const count = g.nodes.length;
          id = addNode(g, "sine", snap(40 + 37 * count), snap(40 + 23 * count));
        }, "Add node");
        select(id);
      },
      "graph.delete": () => {
        const [id] = selected();
        edit("Delete node", (g) => deleteNode(g, id));
        select("");
      },
      "graph.snap": () => host.context.set("graph.snap", !host.context.get("graph.snap")),
    },
    panes: {
      inspector(box) {
        const doc = host.documents.active(),
          node = doc?.value.nodes.find((n) => n.id === selected()[0]);
        if (!node) return box.replaceChildren();
        const rows = Object.entries(node.params).map(([name, value]) => {
          const input = Object.assign(document.createElement("input"), {
            type: "number",
            step: "any",
            value,
          });
          input.setAttribute("aria-label", name);
          input.addEventListener("change", () =>
            doc.edit((g) => {
              g.nodes.find((n) => n.id === node.id).params[name] = Number(input.value);
            }, `Set ${name}`),
          );
          const label = document.createElement("label");
          label.append(name, input);
          return label;
        });
        const title = document.createElement("p");
        title.textContent = `${node.kind} ${node.id}`;
        box.replaceChildren(title, ...(rows.length ? rows : ["No parameters."]));
      },
    },
    tools: {
      async read_graph({ path }) {
        return (await host.documents.open(path)).value;
      },
      async add_node({ path, kind, x, y }) {
        const doc = await host.documents.open(path);
        let id;
        doc.edit((g) => {
          id = addNode(g, kind, x, y);
        }, "Add node");
        await doc.save();
        return { id };
      },
    },
  };
}
