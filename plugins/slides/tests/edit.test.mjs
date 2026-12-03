import test from "node:test";
import assert from "node:assert/strict";
import { parse, itemId, offstage, place, sectionsOf } from "../page/deck.js";
import * as E from "../page/edit.js";
import { audit, order } from "../page/a11y.js";
import * as colour from "../../../frontend/colour.js";
import { setHost } from "../page/host.js";

const { ratio, parseHex } = colour;
// the deck modules reach the host's colour maths through the host API's UI kit
setHost({ ui: { colour } });

const T = `---
title: Talk
layout: title
---
# One

::: block {#b w=5 x=1}
hello
:::
::: block
anon
:::
\`\`\`{code-cell} python
:id: c
:y: 2
x = 1
\`\`\`
\`\`\`{gauges}
\`\`\`
\`\`\`{output} c
\`\`\`
<!-- note one -->

---
layout: two-cols
---
# Two
::left::
left
::right::
\`\`\`{code-cell} python
print(2)
\`\`\`

---

# Three
`;
const items = (t, i) =>
  Object.values(parse(t).slides[i].regions)
    .flat()
    .filter((x) => x.type !== "md");
const same = (a, b, s, e) => {
  assert.equal(a.slice(0, s), b.slice(0, s));
  assert.equal(a.slice(a.length - (b.length - e)), b.slice(e));
}; // bytes outside [s, e) of b

test("setRect: option lines, block attrs, byte identity, round trip", () => {
  const out = E.setRect(
    E.setRect(E.setRect(T, 0, "b", { x: 10, y: 12.5, w: 30, h: 20 }), 0, "c", {
      x: 5,
      y: 6,
      w: 7,
      h: 8,
    }),
    0,
    "gauges",
    { x: 9, y: 9, w: 9, h: 9 },
  );
  assert.equal(
    out,
    T.replace("{#b w=5 x=1}", "{#b w=30 x=10 y=12.5 h=20}")
      .replace(
        "```{code-cell} python\n:id: c\n:y: 2\n",
        "```{code-cell} python\n:x: 5\n:w: 7\n:h: 8\n:id: c\n:y: 6\n",
      )
      .replace("```{gauges}\n", "```{gauges}\n:x: 9\n:y: 9\n:w: 9\n:h: 9\n"),
  );
  const d = items(out, 0);
  assert.deepEqual(
    [d[0], d[2], d[3]].map((i) => [i.opts.x, i.opts.y, i.opts.w, i.opts.h].join()),
    ["10,12.5,30,20", "5,6,7,8", "9,9,9,9"],
  );
  assert.match(
    E.setRect(T, 0, "b1", { x: 1, y: 2, w: 3, h: 4 }),
    /::: block \{x=1 y=2 w=3 h=4\}\nanon/,
  );
  assert.throws(() => E.setRect(T, 0, "nope", { x: 1, y: 1, w: 1, h: 1 }));
});

test("setMarkdown and setTitle touch only their span", () => {
  const out = E.setMarkdown(T, 0, "b", "**hi**\n\n- a\n- b");
  assert.equal(out, T.replace("hello\n", "**hi**\n\n- a\n- b\n"));
  assert.equal(parse(out).blocks[0].text, "**hi**\n\n- a\n- b");
  assert.equal(E.setMarkdown("::: block {#e}\n:::\n", 0, "e", "x"), "::: block {#e}\nx\n:::\n");
  assert.equal(E.setTitle(T, 1, "Zwei *2*"), T.replace("# Two", "# Zwei *2*"));
  assert.equal(E.titleOf(T, 0), "One");
  assert.equal(E.titleOf("::: block\n# no\n:::\n", 0), null);
  assert.equal(E.setTitle("body\n", 0, "T"), "# T\nbody\n");
  assert.equal(
    E.setMarkdown("::: block {#c}\r\nold\r\n:::\r\n", 0, "c", "a\nb"),
    "::: block {#c}\r\na\r\nb\r\n:::\r\n",
  );
});

test("insertBlock: every kind lands before the notes and parses back", () => {
  const rect = { x: 10, y: 20, w: 30, h: 40 };
  let t = T;
  for (const [kind, content] of [
    ["text", "hi"],
    ["image", "assets/a.png"],
    ["cell", "print(1)"],
    ["output", "c"],
    ["gauges", ""],
  ])
    t = E.insertBlock(t, 0, { kind, rect, content });
  assert.ok(t.indexOf("<!-- note one -->") > t.lastIndexOf("{gauges}"));
  const it = items(t, 0).slice(-5);
  assert.deepEqual(
    it.map((i) => i.type),
    ["block", "block", "cell", "output", "gauges"],
  );
  assert.match(it[0].id, /^text-[0-9a-f]{4}$/);
  assert.equal(it[1].text, "![](assets/a.png)");
  assert.equal(it[2].cell.code, "print(1)");
  assert.match(it[2].cell.id, /^cell-/);
  assert.equal(it[3].for, "c");
  assert.deepEqual([it[4].opts.x, it[4].opts.h], ["10", "40"]);
  // nothing else changed
  assert.equal(t.replace(/::: block \{#text[\s\S]*?\n```\n(?=<!--)/, ""), T);
  assert.equal(E.insertBlock("# a", 0, { kind: "gauges" }), "# a\n```{gauges}\n```\n");
  assert.match(
    E.insertBlock(T, 1, { kind: "cell", content: "s = '```'", id: "k" }),
    /````\{code-cell\} python\n:id: k\ns = '```'\n````\n\n---/,
  );
});

test("deleteItem removes the whole fence or block", () => {
  assert.equal(E.deleteItem(T, 0, "b"), T.replace("::: block {#b w=5 x=1}\nhello\n:::\n", ""));
  assert.equal(
    E.deleteItem(T, 0, "c"),
    T.replace("```{code-cell} python\n:id: c\n:y: 2\nx = 1\n```\n", ""),
  );
  assert.equal(E.deleteItem(T, 0, "output:c"), T.replace("```{output} c\n```\n", ""));
  assert.equal(E.deleteItem(T, 0, "gauges"), T.replace("```{gauges}\n```\n", ""));
});

test("ensureIds names anonymous cells and blocks, once", () => {
  const out = E.ensureIds(T),
    d = parse(out);
  assert.equal(
    out,
    T.replace("::: block\nanon", "::: block {#b1}\nanon").replace(
      "```{code-cell} python\nprint(2)",
      "```{code-cell} python\n:id: c1\nprint(2)",
    ),
  );
  assert.ok(d.cells.every((c) => c.opts.id) && d.blocks.every((b) => b.opts.id));
  assert.equal(E.ensureIds(out), out);
  assert.equal(E.ensureIds("::: block {w=3}\nx\n:::\n"), "::: block {#b1 w=3}\nx\n:::\n");
});

test("slide operations keep content, ids and the deck frontmatter on top", () => {
  const titles = (t) =>
    parse(t).slides.map((s) => s.regions.default?.[0]?.text?.match(/# (\w+)/)?.[1]);
  assert.deepEqual(titles(T), ["One", "Two", "Three"]);
  const mv = E.moveSlide(T, 2, 1);
  assert.deepEqual(titles(mv), ["One", "Three", "Two"]);
  assert.ok(mv.startsWith("---\ntitle: Talk\nlayout: title\n---\n# One"));
  assert.equal(E.moveSlide(mv, 2, 1), T);
  assert.throws(() => E.moveSlide(T, 1, 0), /deck frontmatter/); // slide 2 carries its own layout
  const m2 = E.moveSlide(T, 2, 0);
  assert.deepEqual(titles(m2), ["Three", "One", "Two"]);
  assert.ok(m2.startsWith("---\ntitle: Talk\nlayout: title\n---\n\n# Three"));
  const duplicated = E.duplicateSlide(T, 1);
  assert.equal(parse(duplicated).slides.length, 4);
  assert.equal(parse(duplicated).slides[2].layout, "two-cols");
  same(duplicated, T, T.indexOf("---\nlayout: two-cols"), T.length);
  assert.equal(E.deleteSlide(duplicated, 2), T);
  assert.deepEqual(titles(E.deleteSlide(T, 1)), ["One", "Three"]);
  assert.throws(() => E.deleteSlide("# a\n", 0));
  const add = E.addSlide(T, 1, "code");
  assert.deepEqual(
    parse(add).slides.map((s) => s.layout),
    ["title", "code", "two-cols", "default"],
  );
  assert.equal(parse(E.addSlide(T, 3)).slides.length, 4);
  assert.equal(parse(E.addSlide("# a", 1)).slides.length, 2);
  const dd = E.duplicateSlide(T, 0);
  assert.equal(parse(dd).slides.length, 4);
  assert.equal(parse(dd).meta.title, "Talk");
});

test("setLayout adds, replaces and removes the layout key", () => {
  assert.equal(E.setLayout(T, 1, "code"), T.replace("layout: two-cols", "layout: code"));
  assert.equal(E.setLayout(T, 1, "default"), T.replace("---\nlayout: two-cols\n---\n", "---\n"));
  assert.equal(
    E.setLayout(T, 2, "title"),
    T.replace("---\n\n# Three", "---\nlayout: title\n---\n\n# Three"),
  );
  assert.equal(E.setLayout(T, 0, "default"), T.replace("layout: title\n", ""));
  assert.equal(parse(E.setLayout("# a\n", 0, "title")).slides[0].layout, "title");
});

test("terminal and media blocks parse, insert, move and delete", () => {
  const t = "# a\n```{media} fig*.png\n:x: 1\n```\n```{terminal}\n```\n";
  const it = items(t, 0);
  assert.deepEqual(
    it.map((i) => [i.type, i.for]),
    [
      ["media", "fig*.png"],
      ["terminal", undefined],
    ],
  );
  assert.equal(
    E.setRect(t, 0, "media:fig*.png", { x: 5, y: 6, w: 7, h: 8 }),
    "# a\n```{media} fig*.png\n:y: 6\n:w: 7\n:h: 8\n:x: 5\n```\n```{terminal}\n```\n",
  );
  assert.equal(E.deleteItem(t, 0, "terminal"), "# a\n```{media} fig*.png\n:x: 1\n```\n");
  assert.equal(
    E.insertBlock("# a\n", 0, { kind: "media", rect: { x: 1, y: 2, w: 3, h: 4 } }),
    "# a\n```{media} *\n:x: 1\n:y: 2\n:w: 3\n:h: 4\n```\n",
  );
  assert.equal(E.insertBlock("# a\n", 0, { kind: "terminal" }), "# a\n```{terminal}\n```\n");
  assert.equal(items("```{media}\n```\n", 0)[0].for, "*");
});

const wrap = (md, word, kind, value) => {
  const s = md.indexOf(word),
    r = E.wrapSelection(md, s, s + word.length, kind, value);
  return [r.md, r.md.slice(r.s, r.e)];
};

test(
  "wrapSelection: each kind wraps, toggles off (outside and inside the markers) " +
    "and keeps the selection on the text",
  () => {
    for (const [kind, o, c] of [
      ["bold", "**", "**"],
      ["italic", "*", "*"],
      ["strike", "~~", "~~"],
      ["underline", "<u>", "</u>"],
      ["sub", "<sub>", "</sub>"],
      ["sup", "<sup>", "</sup>"],
    ]) {
      assert.deepEqual(wrap("a word b", "word", kind), [`a ${o}word${c} b`, "word"]);
      assert.deepEqual(wrap(`a ${o}word${c} b`, "word", kind), ["a word b", "word"]);
      const md = `a ${o}word${c} b`,
        s = md.indexOf(o),
        e = md.lastIndexOf(c) + c.length,
        r = E.wrapSelection(md, s, e, kind);
      assert.deepEqual([r.md, r.md.slice(r.s, r.e)], ["a word b", "word"]);
    }
    // runs of asterisks: bold and italic are independent
    assert.deepEqual(wrap("a ***word*** b", "word", "italic"), ["a **word** b", "word"]);
    assert.deepEqual(wrap("a ***word*** b", "word", "bold"), ["a *word* b", "word"]);
    assert.deepEqual(wrap("a **word** b", "word", "italic"), ["a ***word*** b", "word"]);
  },
);

test(
  "wrapSelection: colour, size and font make a span; the next one updates it " +
    "instead of nesting; empty value removes",
  () => {
    const a = wrap("a word b", "word", "color", "#ff0000");
    assert.deepEqual(a, ['a <span style="color:#ff0000">word</span> b', "word"]);
    const b = wrap(a[0], "word", "size", "40");
    assert.equal(b[0], 'a <span style="color:#ff0000;font-size:40px">word</span> b');
    const c = wrap(b[0], "word", "color", "var(--accent1)");
    assert.equal(c[0], 'a <span style="font-size:40px;color:var(--accent1)">word</span> b');
    assert.equal(
      wrap(c[0], "word", "size", "")[0],
      'a <span style="color:var(--accent1)">word</span> b',
    );
    assert.equal(wrap(wrap(a[0], "word", "color", "")[0], "word", "size", "")[0], "a word b");
    assert.equal(
      wrap("a word b", "word", "font", "Roboto Mono")[0],
      `a <span style="font-family:'Roboto Mono'">word</span> b`,
    );
    assert.equal(
      wrap("a word b", "word", "font", "var(--font-head)")[0],
      'a <span style="font-family:var(--font-head)">word</span> b',
    );
    assert.equal(wrap("a word b", "word", "size", "")[0], "a word b");
  },
);

test(
  "setAttrs adds, replaces and removes; quoted fonts and bare flags round trip; " +
    "other bytes stay",
  () => {
    const T = '# t\n::: block {#b x=1 font="Two Words" bold}\nhi\n:::\nrest\n';
    assert.equal(parse(T).blocks[0].opts.font, "Two Words");
    assert.equal(parse(T).blocks[0].opts.bold, "true");
    assert.equal(
      E.setAttrs(T, 0, "b", { size: "40", color: "var(--accent1)", italic: true }),
      T.replace("bold}", "bold size=40 color=var(--accent1) italic}"),
    );
    assert.equal(
      E.setAttrs(T, 0, "b", { font: "Roboto Mono", bold: null }),
      T.replace('font="Two Words" bold', 'font="Roboto Mono"'),
    );
    assert.equal(E.setAttrs(T, 0, "b", { x: "9" }), T.replace("x=1", "x=9"));
    const r = E.setAttrs(E.setAttrs(T, 0, "b", { font: "Mulish" }), 0, "b", { font: null });
    assert.equal(r, T.replace(' font="Two Words"', ""));
    assert.equal(
      E.setRect(T, 0, "b", { x: 2, y: 3, w: 4, h: 5 }),
      T.replace("x=1", "x=2").replace("bold}", "bold y=3 w=4 h=5}"),
    );
    assert.equal(
      E.setAttrs("::: block {#b bold}\nx\n:::\n", 0, "b", { bold: null }),
      "::: block\nx\n:::\n".replace("block", "block {#b}"),
    );
    assert.equal(
      E.setAttrs("::: block {bold}\nx\n:::\n", 0, "b1", { bold: null }),
      "::: block\nx\n:::\n",
    );
    assert.equal(
      E.setAttrs("::: block\nx\n:::\n", 0, "b1", { size: "30" }),
      "::: block {size=30}\nx\n:::\n",
    );
  },
);

// --- arrange: option lines through setAttrs, notes, copy / paste
const A =
  "# One\n\n::: block {#b x=1 y=2 w=10 h=5 group=g1}\nhi\n:::\n```{code-cell} " +
  "python\n:id: c\n:x: 5\n:y: 6\nprint(1)\n```\n```{gauges}\n```\n<!-- old -->\n\n" +
  "---\n# Two\n";
test("setAttrs on option lines: replace, add, remove; other bytes stay", () => {
  let t = E.setAttrs(A, 0, "c", { x: "7.5", z: "3", group: "g1" });
  assert.equal(t, A.replace(":id: c\n:x: 5", ":z: 3\n:group: g1\n:id: c\n:x: 7.5"));
  assert.equal(E.setAttrs(t, 0, "c", { z: null, group: null, x: "5" }), A);
  assert.equal(
    E.setAttrs(A, 0, "gauges", { step: "2" }),
    A.replace("{gauges}\n", "{gauges}\n:step: 2\n"),
  );
  assert.equal(
    E.setAttrs(A.replace(/\n/g, "\r\n"), 0, "c", { x: "9" }),
    A.replace(":x: 5", ":x: 9").replace(/\n/g, "\r\n"),
  );
  assert.equal(E.setAttrs(A, 0, "b", { group: null, z: "2" }), A.replace(" group=g1}", " z=2}"));
  assert.equal(E.setAttrs(A, 0, "b", { id: "q" }), A.replace("#b", "#q"));
});
test("setNotes adds, replaces, removes and leaves the rest", () => {
  assert.equal(E.setNotes(A, 0, "new"), A.replace("<!-- old -->", "<!-- new -->"));
  assert.equal(E.setNotes(A, 0, "old"), A);
  assert.equal(E.setNotes(A, 0, ""), A.replace("<!-- old -->\n", ""));
  assert.equal(E.setNotes(A, 1, "n2"), A + "\n<!-- n2 -->\n");
  assert.equal(E.setNotes(A, 0, "a\nb"), A.replace("<!-- old -->", "<!--\na\nb\n-->"));
  assert.equal(parse(E.setNotes(A, 1, "n2")).slides[1].notes, "n2");
  assert.equal(E.setNotes(A, 1, ""), A);
  assert.equal(
    E.setNotes(A.replace(/\n/g, "\r\n"), 0, ""),
    A.replace("<!-- old -->\n", "").replace(/\n/g, "\r\n"),
  );
});
test(
  "copyItems / pasteItems give fresh ids and group ids, offset x y, append before " + "the notes",
  () => {
    const src = E.copyItems(A, 0, ["b", "c", "gauges"]);
    assert.equal(src, A.slice(A.indexOf("::: block"), A.indexOf("```{gauges}")));
    const { text, ids } = E.pasteItems(A, 0, src, 2),
      d = parse(text),
      it = d.slides[0].regions.default.filter((x) => x.type !== "md");
    assert.equal(ids.length, 2);
    assert.equal(it.length, 5);
    assert.ok(text.startsWith(A.slice(0, A.indexOf("<!-- old -->") - 1)));
    assert.ok(
      text.includes("<!-- old -->") &&
        text.indexOf("<!-- old -->") > text.indexOf("print(1)", text.indexOf("print(1)") + 1),
    );
    const [b2, c2] = it.slice(3);
    assert.ok(b2.id !== "b" && c2.cell.id !== "c" && ids[0] === b2.id && ids[1] === c2.cell.id);
    assert.deepEqual([b2.opts.x, b2.opts.y, c2.opts.x, c2.opts.y], ["3", "4", "7", "8"]);
    assert.ok(b2.opts.group !== "g1" && b2.opts.group);
    assert.equal(new Set(d.cells.map((c) => c.id)).size, 2);
    assert.equal(E.pasteItems(A, 0, "plain text\n").text, A);
    assert.equal(E.copyItems(A, 0, ["nope"]), "");
  },
);

// --- shapes: `::: shape` blocks, output item ids, output paste
const SH =
  "# One\n\n::: shape {#s kind=ellipse x=1 y=2 w=3 h=4}\nhi\n:::\n```{code-cell} " +
  "python\n:id: c\n:x: 5\nprint(1)\n```\n```{output} c\n:x: 8\n```\n";
test("a shape is a block item: parsed, addressed, edited, inserted, copied", () => {
  const sl = parse(SH).slides[0],
    s = sl.regions.default.find((x) => x.type === "block");
  assert.equal(s.shape, true);
  assert.equal(s.id, "s");
  assert.equal(s.text, "hi");
  assert.equal(
    E.setAttrs(SH, 0, "s", { fill: "none", dash: true }),
    SH.replace("h=4}", "h=4 fill=none dash}"),
  );
  assert.equal(E.setMarkdown(SH, 0, "s", "yo"), SH.replace("hi", "yo"));
  const t = E.insertBlock("# A\n", 0, {
    kind: "shape",
    rect: { x: 1, y: 2, w: 3, h: 0 },
    id: "q",
    attrs: "kind=arrow",
  });
  assert.equal(t, "# A\n::: shape {#q x=1 y=2 w=3 h=0 kind=arrow}\n\n:::\n");
  assert.equal(parse(t).slides[0].regions.default[1].shape, true);
  assert.ok(E.copyItems(SH, 0, ["s"]).startsWith("::: shape {#s"));
});
test(
  "output items: own id wins; pasted with their cell they follow it, alone they " +
    "keep the original cell",
  () => {
    assert.equal(itemId(parse(SH).slides[0].regions.default.at(-1)), "output:c");
    const both = E.pasteItems(SH, 0, E.copyItems(SH, 0, ["c", "output:c"]), 2),
      d = parse(both.text),
      its = d.slides[0].regions.default.filter((x) => x.type !== "md");
    assert.equal(both.ids.length, 2);
    const [c2, o2] = its.slice(-2);
    assert.equal(o2.for, c2.cell.id);
    assert.notEqual(c2.cell.id, "c");
    assert.equal(o2.opts.id, both.ids[1]);
    assert.equal(itemId(o2), both.ids[1]);
    const alone = E.pasteItems(SH, 0, E.copyItems(SH, 0, ["output:c"])),
      o3 = parse(alone.text).slides[0].regions.default.filter((x) => x.type === "output");
    assert.equal(o3.length, 2);
    assert.equal(o3[1].for, "c");
    assert.notEqual(itemId(o3[0]), itemId(o3[1]));
    assert.equal(E.setAttrs(alone.text, 0, alone.ids[0], { x: "9" }).split(":x: 9").length, 2);
  },
);

// --- per-slide keys
test("setSlideKeys adds, replaces in place, removes; layout first; other bytes stay", () => {
  const A = "---\ntitle: Talk\n---\n# One\n\n---\nlayout: code\n---\n# Two\n\n---\n# Three\n";
  assert.equal(
    E.setSlideKeys(A, 0, { background: "#102030" }),
    A.replace("title: Talk\n", "title: Talk\nbackground: #102030\n"),
  );
  assert.equal(
    E.setSlideKeys(A, 1, { background: "linear-gradient(90deg, #f00, #00f)", text: "dark" }),
    A.replace(
      "layout: code\n",
      "layout: code\nbackground: linear-gradient(90deg, #f00, #00f)\ntext: dark\n",
    ),
  );
  assert.equal(
    E.setSlideKeys(A, 2, { background: "bg.png" }),
    A.replace("---\n# Three", "---\nbackground: bg.png\n---\n# Three"),
  );
  const B = E.setSlideKeys(A, 1, { background: "red", text: "light" });
  assert.equal(parse(B).slides[1].meta.background, "red");
  assert.equal(
    E.setSlideKeys(B, 1, { background: "blue" }),
    B.replace("background: red", "background: blue"),
  );
  assert.equal(E.setSlideKeys(B, 1, { background: null, text: null }), A);
  assert.equal(E.setSlideKeys(A, 2, { background: null }), A);
  assert.equal(E.setSlideKeys(A, 1, { layout: "title" }).includes("layout: title"), true);
  assert.equal(
    E.setSlideKeys(A, 2, { text: "dark", layout: "code" }).includes(
      "---\nlayout: code\ntext: dark\n---\n# Three",
    ),
    true,
  );
  assert.equal(
    E.setSlideKeys(A.replace(/\n/g, "\r\n"), 2, { background: "bg.png" }),
    A.replace("---\n# Three", "---\nbackground: bg.png\n---\n# Three").replace(/\n/g, "\r\n"),
  );
});

const TABLE_MD =
  "intro  \n\n| a | b |\n|:--|--:|\n| 1 | x\\|y |\n| 3 | 4 |\n\n```\n| no | t |\n" +
  "|--|--|\n```\ntail";

const FIND_DECK = `---
title: Talk
---
# Alpha one

alpha two
::: block {#b x=1 y=2 w=3 h=4 group=g1/g2}
Alpha three
:::
\`\`\`{code-cell} python
:id: c1
print("alpha")
\`\`\`

<!-- say alpha -->

---
section: Two
background: #ffffff
---
# Beta

![](pic.png) and ![fine](ok.png)
::: block {#d x=1 y=1 w=5 h=5 color=#cccccc}
text
:::
`;

const SRC = `::: block {#a x=10 y=10 w=10 h=10}
A
:::
::: block {#b x=40 y=10 w=10 h=10 path=ln}
B
:::
::: shape {#ln x=10 y=50 w=30 h=0 kind=arrow}
:::
::: shape {#cn kind=connector from=a to=b}
:::
::: shape {#half kind=connector from=a to=outside}
:::
`;

test("tables found outside fences, with alignment and escaped pipes", () => {
  const t = E.tables(TABLE_MD);
  assert.equal(t.length, 1);
  assert.deepEqual(t[0].rows, [
    ["a", "b"],
    ["1", "x|y"],
    ["3", "4"],
  ]);
  assert.deepEqual(t[0].align, ["left", "right"]);
});

test("setTable changes only the table's bytes", () => {
  const out = E.setTable(
    TABLE_MD,
    0,
    [
      ["a", "b", "c"],
      ["1", "2", "3"],
    ],
    ["left", "", "center"],
  );
  assert.equal(
    out,
    "intro  \n\n| a | b | c |\n| :--- | --- | :---: |\n| 1 | 2 | 3 |\n\n```\n| no | " +
      "t |\n|--|--|\n```\ntail",
  );
  assert.equal(
    E.setTable(TABLE_MD, 0, E.tables(TABLE_MD)[0].rows, E.tables(TABLE_MD)[0].align)
      .replace(/ +/g, " ")
      .includes("x\\|y"),
    true,
  );
  assert.throws(() => E.setTable(TABLE_MD, 1, [["a"]], [""]));
  assert.equal(E.tableMd([["h"], ["v"]], [""]), "| h |\n| --- |\n| v |");
});

test(
  "findAll: titles, text, block text, cell code and notes; never attribute or " + "fence lines",
  () => {
    const ms = E.findAll(FIND_DECK, "alpha");
    assert.deepEqual(
      ms.map((m) => m.slide),
      [0, 0, 0, 0, 0],
    );
    assert.deepEqual(
      ms.map((m) => FIND_DECK.slice(m.s, m.e)),
      ["Alpha", "alpha", "Alpha", "alpha", "alpha"],
    );
    assert.equal(E.findAll(FIND_DECK, "Alpha", true).length, 2);
    assert.equal(E.findAll(FIND_DECK, "section").length, 0); // the frontmatter is not text
    assert.equal(E.findAll(FIND_DECK, ":id:").length, 0);
    assert.equal(E.findAll(FIND_DECK, "a.c").length, 0); // regex characters are literal
  },
);

test("replaceMatches: one splice, every other byte stays", () => {
  const ms = E.findAll(FIND_DECK, "alpha"),
    out = E.replaceMatches(FIND_DECK, ms, "ZZ");
  assert.equal(
    out,
    FIND_DECK.replace(/alpha/gi, "ZZ").replace(
      "{#b x=1 y=2 w=3 h=4 group=g1/g2}",
      "{#b x=1 y=2 w=3 h=4 group=g1/g2}",
    ),
  );
  assert.equal(
    E.replaceMatches(FIND_DECK, ms.slice(1, 2), "q"),
    FIND_DECK.replace("alpha two", "q two"),
  );
  assert.equal(E.replaceMatches(FIND_DECK, [], "x"), FIND_DECK);
});

test("pasteItems gives every segment of a nested group a fresh id, shared across members", () => {
  const src =
      "::: block {#a x=1 y=1 w=1 h=1 group=p/q}\nx\n:::\n::: block {#b x=1 y=1 w=1 h=1 " +
      "group=p}\ny\n:::\n",
    out = E.pasteItems(FIND_DECK, 1, src).text;
  const gs = parse(out)
    .blocks.filter((b) => b.opts.group && !["p", "p/q", "g1/g2"].includes(b.opts.group))
    .map((b) => b.opts.group.split("/"));
  assert.equal(gs.length, 2);
  assert.equal(gs[0].length, 2);
  assert.equal(gs[1].length, 1);
  assert.equal(gs[0][0], gs[1][0]);
  assert.notEqual(gs[0][0], "p");
});

test("insertBlock web: url as the fence argument, a port as an option", () => {
  assert.match(
    E.insertBlock("# A\n", 0, {
      kind: "web",
      rect: { x: 1, y: 2, w: 3, h: 4 },
      content: "/",
      attrs: "8050",
    }),
    /```\{web\} \/\n:x: 1\n:y: 2\n:w: 3\n:h: 4\n:port: 8050\n```\n$/,
  );
  const p = parse(
    E.insertBlock("# A\n", 0, {
      kind: "web",
      rect: { x: 1, y: 2, w: 3, h: 4 },
      content: "https://example.org",
    }),
  ).slides[0].regions.default.find((i) => i.type === "web");
  assert.equal(p.for, "https://example.org");
});

test("the ribbon's table, qr, transition and morph-from keys round-trip through the parser", () => {
  const rect = { x: 1, y: 2, w: 3, h: 4 };
  let t = "# A\n\n---\n\n# B\n\n```{code-cell} python\n:id: c2\nb = 2\n```\n";
  t = E.insertBlock(t, 0, {
    kind: "table",
    rect,
    content: E.tableMd(
      [
        ["x", "y"],
        ["", ""],
      ],
      ["", ""],
    ),
    id: "t1",
  });
  t = E.insertBlock(t, 0, { kind: "qr", rect, attrs: "for", content: "audience" });
  t = E.insertBlock(t, 0, { kind: "qr", rect, attrs: "url", content: "https://example.org/a" });
  t = E.setSlideKeys(t, 1, { transition: "push" });
  t = E.setAttrs(t, 1, "c2", { "morph-from": "c1" });
  const [one, two] = parse(t).slides,
    items = one.regions.default;
  assert.equal(E.tables(items.find((i) => i.id === "t1").text)[0].rows.length, 2);
  const qrs = items.filter((i) => i.type === "qr");
  assert.deepEqual(
    qrs.map((q) => [q.opts.for, q.opts.url, itemId(q)]),
    [
      ["audience", undefined, "qr:audience"],
      [undefined, "https://example.org/a", "qr:https://example.org/a"],
    ],
  );
  assert.equal(two.meta.transition, "push");
  assert.equal(two.cells[0].opts["morph-from"], "c1");
  assert.equal(E.setSlideKeys(t, 1, { transition: null }).includes("transition"), false);
});

test("offstage: only a rect wholly outside the slide; sectionsOf lists the section starts", () => {
  assert.equal(offstage({ x: -30, y: 10, w: 20, h: 10 }), true);
  assert.equal(offstage({ x: 100, y: 10, w: 5, h: 5 }), true);
  assert.equal(offstage({ x: -10, y: 10, w: 20, h: 10 }), false);
  assert.equal(offstage({ x: 5, y: 5, w: 5 }), false);
  assert.equal(offstage(null), false);
  assert.deepEqual(sectionsOf(parse(FIND_DECK).slides), [{ name: "Two", i: 1 }]);
  assert.equal(
    offstage(place(parse("::: block {#a x=-40 y=0 w=20 h=10}\nx\n:::\n").blocks[0])),
    true,
  );
});

test(
  "pasteItems: a connector's ends and an item's path follow the copies; ends " +
    "outside the copied set keep the originals",
  () => {
    const out = E.pasteItems("# S\n", 0, SRC).text,
      bl = parse(out).blocks,
      by = (pred) => bl.find(pred),
      ids = new Set(bl.map((b) => b.id));
    const a = by((b) => b.text === "A"),
      b = by((b) => b.text === "B"),
      ln = by((b) => b.opts.kind === "arrow"),
      cn = by((b) => b.opts.from === a.id),
      half = by((b) => b.opts.to === "outside");
    assert.ok(!["a", "b", "ln"].includes(a.id) && ids.has(b.id) && ids.has(ln.id));
    assert.equal(b.opts.path, ln.id);
    assert.notEqual(b.opts.path, "ln");
    assert.deepEqual([cn.opts.from, cn.opts.to], [a.id, b.id]);
    // only one end in the set: both keep the originals
    assert.deepEqual([half.opts.from, half.opts.to], ["a", "outside"]);
  },
);

test("pasteItems: a lone connector keeps pointing at the originals", () => {
  const src = "::: shape {#cn kind=connector from=a to=b route=elbow}\n:::\n",
    out = E.pasteItems("# S\n", 0, src).text;
  const c = parse(out).blocks[0];
  assert.deepEqual([c.opts.from, c.opts.to, c.opts.route], ["a", "b", "elbow"]);
});

test("a11y: contrast maths, images without alt, literal contrast, reading order", () => {
  assert.equal(ratio([0, 0, 0], [255, 255, 255]), 21);
  assert.deepEqual(parseHex("#fa0"), [255, 170, 0]);
  assert.equal(parseHex("red"), null);
  const d = parse(FIND_DECK),
    f = audit(d);
  assert.deepEqual(
    f.map((x) => [x.slide, x.kind]),
    [
      [1, "alt"],
      [1, "contrast"],
    ],
  );
  assert.equal(f[1].id, "d");
  assert.match(f[1].text, /1\.6:1/);
  assert.deepEqual(
    order(d.slides[0]).map((o) => o.id),
    ["b", "c1"],
  );
});

test("setGauges rewrites only the gauges key and leaves out the default style", () => {
  const text = "---\ntitle: Talk\ngauges: 1 2 3 4 style=full size=40\n---\n# One\n";
  const moved = E.setGauges(text, { rect: { x: 5, y: 6, w: 7, h: 8 } });
  assert.equal(moved, "---\ntitle: Talk\ngauges: 5 6 7 8 style=full size=40\n---\n# One\n");
  assert.equal(
    E.setGauges(moved, { style: "strip", size: null }),
    "---\ntitle: Talk\ngauges: 5 6 7 8\n---\n# One\n",
  );
  assert.equal(E.setGauges(moved, null), "---\ntitle: Talk\n---\n# One\n");
  assert.equal(
    E.setGauges("# One\n", { rect: { x: 3, y: 92, w: 40, h: 6 } }),
    "---\ngauges: 3 92 40 6\n---\n# One\n",
  );
  assert.throws(() => E.setGauges("# One\n", { style: "full" }), /needs a rectangle/);
});
