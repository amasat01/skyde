import test from "node:test";
import assert from "node:assert/strict";
import { guidesOf, guidesText, itemId, parse, place, serialise, sizeOf } from "../page/deck.js";

const T = `---
title: My talk
---
# First

sub

---
layout: two-cols
---
# Training
::left::
Text ![](fig.png)
::right::
\`\`\`{code-cell} python
:id: train
x = 1
print(x)
\`\`\`
\`\`\`js
---
::not::
\`\`\`
<!-- notes
here -->

---

# Last
\`\`\`{gauges}
\`\`\`
\`\`\`{code-cell} python
\`\`\`
`;

test("deck frontmatter, slides, per-slide frontmatter", () => {
  const d = parse(T);
  assert.deepEqual(d.meta, { title: "My talk" });
  assert.equal(d.slides.length, 3);
  assert.equal(d.slides[0].layout, "default");
  assert.equal(parse("---\nlayout: title\n---\n# x").slides[0].layout, "title");
  assert.equal(d.slides[1].layout, "two-cols");
});

test("regions, fences, notes, cells, gauges", () => {
  const [, s2, s3] = parse(T).slides;
  assert.deepEqual(Object.keys(s2.regions), ["default", "left", "right"]);
  assert.match(s2.regions.left[0].text, /fig\.png/);
  assert.equal(s2.regions.right[0].type, "cell");
  assert.equal(s2.regions.right[1].type, "md");
  // inside a plain fence: not a region, not a slide split
  assert.match(s2.regions.right[1].text, /::not::/);
  assert.equal(s2.notes, "notes\nhere");
  assert.deepEqual(
    s3.regions.default.map((i) => i.type),
    ["md", "gauges", "cell"],
  );
});

test("cell options, code, ids", () => {
  const d = parse(T);
  assert.equal(d.cells[0].id, "train");
  assert.equal(d.cells[0].code, "x = 1\nprint(x)");
  assert.equal(d.cells[0].lang, "python");
  assert.equal(d.cells[1].id, "c1");
  assert.equal(d.cells[1].code, "");
});

test("round trip is byte identical", () => {
  for (const t of [
    T,
    "",
    "plain",
    "# a\n---\n# b",
    "```{code-cell} python\nx\n```",
    T.replace(/\n/g, "\r\n"),
  ])
    assert.equal(serialise(parse(t)), t);
  const d = parse(T);
  assert.equal(serialise(d, { train: d.cells[0].code }), T);
});

test("a code edit changes only that cell's span", () => {
  const d = parse(T),
    out = serialise(d, { train: "y = 2" }),
    c = d.cells[0];
  assert.equal(out, T.slice(0, c.codeStart) + "y = 2" + T.slice(c.codeEnd));
  const out2 = serialise(d, { c1: "z" });
  assert.equal(out2, T.slice(0, d.cells[1].codeStart) + "z\n" + T.slice(d.cells[1].codeEnd));
  assert.equal(parse(out2).cells[1].code, "z");
  assert.equal(parse(out).slides.length, 3);
});

const P = `---
logo: l.png
footer: F
---
# A
::: block {#lg x=60 y=12.5 w=35}
hi
:::
\`\`\`{code-cell} python
:id: c
:x: 5
:show: code
print(1)
\`\`\`
\`\`\`{output} c
:x: 55
:w: 40
\`\`\`
\`\`\`{gauges}
:y: 70
\`\`\`

---
footer: false
---
::: block
auto
:::
`;

test("placed blocks, outputs, gauges, masters; round trip", () => {
  const d = parse(P),
    [s1, s2] = d.slides,
    it = s1.regions.default;
  assert.deepEqual(
    it.slice(1).map((i) => i.type),
    ["block", "cell", "output", "gauges"],
  );
  assert.deepEqual(place(it[1]), { x: 60, y: 12.5, w: 35, h: undefined });
  assert.equal(it[1].id, "lg");
  assert.equal(it[1].text, "hi");
  assert.equal(P.slice(it[1].attrs.s, it[1].attrs.e), "#lg x=60 y=12.5 w=35");
  assert.equal(it[2].opts.show, "code");
  assert.deepEqual(place(it[2]), { x: 5, y: undefined, w: undefined, h: undefined });
  assert.equal(P.slice(it[2].spans.x.s, it[2].spans.x.e), ":x: 5");
  assert.equal(it[3].for, "c");
  assert.equal(place(it[3]).w, 40);
  assert.equal(place(it[4]).y, 70);
  assert.equal(place(s2.regions.default[0]), null);
  assert.deepEqual(s1.master, {
    footer: "F",
    header: null,
    logo: "l.png",
    page_numbers: null,
    template_background: null,
    template_footer: null,
    template_header: null,
    qr: null,
  });
  assert.deepEqual(s2.master, {
    footer: null,
    header: null,
    logo: "l.png",
    page_numbers: null,
    template_background: null,
    template_footer: null,
    template_header: null,
    qr: null,
  });
  assert.equal(d.blocks[1].id, "b1");
  assert.equal(serialise(d), P);
  assert.equal(serialise(d, { c: "print(2)" }), P.replace("print(1)", "print(2)"));
});

test(
  "a cell whose code contains a backtick run is saved with longer fences and " + "round-trips",
  () => {
    const T = "# a\n```{code-cell} python\n:id: c\nx = 1\n```\n";
    const d = parse(T),
      out = serialise(d, { c: "s = '```'\nprint(s)" });
    assert.equal(out, "# a\n````{code-cell} python\n:id: c\ns = '```'\nprint(s)\n````\n");
    assert.equal(parse(out).cells[0].code, "s = '```'\nprint(s)");
    // already long enough: unchanged
    assert.equal(serialise(parse(out), { c: "s = '```'\nprint(s)" }), out);
  },
);

test("CRLF decks: cell code has no \\r, edits keep CRLF", () => {
  const T = "# a\r\n```{code-cell} python\r\n:id: c\r\nx = 1\r\n```\r\n";
  const d = parse(T);
  assert.equal(d.cells[0].code, "x = 1");
  assert.equal(
    serialise(d, { c: "y = 2\nz = 3" }),
    "# a\r\n```{code-cell} python\r\n:id: c\r\ny = 2\r\nz = 3\r\n```\r\n",
  );
});

test("a ::: inside a fence inside a block does not close the block", () => {
  const T = "# a\n::: block {#b x=1}\ntext\n```\n:::\n```\nmore\n:::\nafter\n";
  const d = parse(T),
    b = d.slides[0].regions.default.find((i) => i.type === "block");
  assert.match(b.text, /more/);
  assert.equal(serialise(d), T);
});

test("guides: the front matter value reads and writes as axis and point positions", () => {
  const text = guidesText([
    { axis: "x", at: -120 },
    { axis: "y", at: 40.5 },
  ]);
  assert.equal(text, "[{axis: x, at: -120}, {axis: y, at: 40.5}]");
  assert.deepEqual(guidesOf(text), [
    { axis: "x", at: -120 },
    { axis: "y", at: 40.5 },
  ]);
  assert.deepEqual(guidesOf(undefined), []);
  assert.equal(parse(`---\nguides: ${text}\n---\n# A\n`).meta.guides, text);
});

test("size: 4k is the only value that is not Full HD", () => {
  assert.equal(sizeOf({ size: "4k" }), "4k");
  assert.equal(sizeOf({ size: "fhd" }), "fhd");
  assert.equal(sizeOf({ size: "8k" }), "fhd");
  assert.equal(sizeOf({}), "fhd");
});

test("an {embed} item keeps its file or topic, its options and a stable id", () => {
  const text = [
    "# Slide",
    "",
    "```{embed} a.doc.json",
    ":plugin: echo",
    ":view: present",
    ":x: 10",
    ':params: {"zoom": 2}',
    "```",
    "",
  ].join("\n");
  const d = parse(text),
    item = Object.values(d.slides[0].regions)
      .flat()
      .find((it) => it.type === "embed");
  assert.equal(item.for, "a.doc.json");
  assert.deepEqual(
    [item.opts.plugin, item.opts.view, item.opts.params],
    ["echo", "present", '{"zoom": 2}'],
  );
  assert.equal(itemId(item), "embed:a.doc.json");
  assert.equal(itemId({ ...item, opts: { ...item.opts, id: "plot" } }), "embed:plot");
});
