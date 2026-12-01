# Graph plugin

A minimal signal-graph view: the test plugin of the platform contract (`docs/PLUGINS.md`). Everything it
owns lives in this folder: `manifest.json`, the page half in `page/`, the service half in `service/`, its tests in `tests/`.

## Graph file (`*.graph.json`)

A JSON object; a file with another `format` or `version` is refused by name.

```json
{
  "format": "mv-graph",
  "version": 1,
  "nodes": [{ "id": "n1", "kind": "sine", "x": 40, "y": 40, "params": { "freq": 2 } }],
  "edges": [{ "from": "n1.out", "to": "n2.in" }]
}
```

`nodes[].kind` is `sine` (`freq`), `gain` (`factor`), `add` or `scope`; `id` is unique; `x`, `y` are numbers; `params`
is an object. An edge end is `<node id>.<port>` and the node must exist. The app writes the file with two-space
indentation and a final newline. `examples/demo.graph.json` is a small one.

## Views and service

`edit` is the tab view; `present` is the embeddable view (`{embed}` on a slide, declared interaction `select`, which
marks a node; `:state: {"selected": "n2"}` starts with one marked). Both draw the graph as SVG, give every `scope` node
a sparkline and implement `still()` as an SVG-to-PNG picture.

The service half (`service/service.py`, standard library only, placement `local`; a copy of the plugin with placement
`target` runs on the connected host) evaluates a leased graph 30 times a second. `graph/run {doc, view, graph}` leases
a graph for a view and answers `{topics: {<scope id>: <topic>}}`; `graph/stop {doc, view}` gives the lease back; a
document is evaluated while any view holds a lease. Each scope publishes the last second of its input as an f32 [256]
array on `graph/<doc>/<node id>` (characters a topic refuses become `_`). `sine` is `sin(2 pi freq t)`, `gain`
multiplies its input by `factor`, `add` and `scope` sum their inputs; an edge that closes a cycle contributes 0.
