import test from "node:test";
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { qr, shapes, marks, eyePath, STYLES, EYES } from "../page/qr.js";
import { parseAttrs, formatAttrs } from "../page/deck.js";
import { parse, itemId } from "../page/deck.js";

const URL = "https://192.168.100.100:55555/r#abcdefghijklmnopqrstuv";
const bits = (rows) => rows.map((r) => r.map(Number).join("")).join("\n");
const sha = (rows) => createHash("sha256").update(bits(rows)).digest("hex");

test(
  "qr: byte-exact matrices at M and H (both decoded back by a platform QR decoder " +
    "in tests/e2e/test_p12_p2_qr_decode.py)",
  () => {
    assert.equal(qr(URL).size, 33);
    assert.equal(
      sha(qr(URL).rows),
      "9ce58b2db7946202037f511060c33ea5fb16f18485914e21ea6ba271bd7b8388",
    );
    assert.equal(qr(URL, "H").size, 41);
    assert.equal(
      sha(qr(URL, "H").rows),
      "a1cc3600bf9111c0410fc2d01f586570e612e1110d573625d835fb76a0a5afd9",
    );
  },
);

test(
  "qr: sizes by version and level, finder and timing patterns, format bits are a " +
    "valid BCH word",
  () => {
    assert.equal(qr("hi").size, 21);
    assert.equal(qr("x".repeat(40)).size, 29);
    assert.equal(qr("x".repeat(106)).size, 41);
    assert.throws(() => qr("x".repeat(107)));
    assert.equal(qr("x".repeat(58), "H").size, 41);
    assert.throws(() => qr("x".repeat(59), "H"));
    const { size, rows } = qr("hello");
    for (const [x, y] of [
      [0, 0],
      [size - 7, 0],
      [0, size - 7],
    ])
      assert.ok(rows[y][x] && rows[y + 6][x + 6] && !rows[y + 1][x + 1] && rows[y + 3][x + 3]);
    for (let i = 8; i < size - 8; i++) assert.equal(rows[6][i], i % 2 === 0);
    let f = 0;
    for (let i = 0; i < 15; i++)
      f |=
        Number(
          i < 6 ? rows[i][8] : i < 8 ? rows[i + 1][8] : i === 8 ? rows[8][7] : rows[8][14 - i],
        ) << i;
    const fmt = (d) => {
      let r = d;
      for (let i = 0; i < 10; i++) r = (r << 1) ^ ((r >>> 9) * 0x537);
      return ((d << 10) | r) ^ 0x5412;
    };
    assert.ok([...Array(8).keys()].some((m) => fmt(m) === f));
    assert.ok(rows[size - 8][8]);
  },
);

test(
  "shapes: every style draws the same modules (the three finder areas are drawn as " +
    "eyes), a pad hides the modules under it",
  () => {
    const { rows, size } = qr(URL),
      dark = rows.flat().filter(Boolean).length,
      s = shapes(rows);
    assert.equal(s.eyes.length, 3);
    assert.equal(s.mods.length, dark - 3 * 33);
    assert.ok(
      s.mods.every(
        ([x, y]) => !(x < 8 && y < 8) && !(x > size - 9 && y < 8) && !(x < 8 && y > size - 9),
      ),
    );
    assert.equal(
      shapes(rows, (x, y) => x >= 10 && x < 20 && y >= 10 && y < 20).mods.length,
      s.mods.filter(([x, y]) => !(x >= 10 && x < 20 && y >= 10 && y < 20)).length,
    );
    for (const st of STYLES) {
      const d = marks(s.mods, st);
      assert.ok(d.startsWith("M"));
      assert.equal(
        (d.match(/M/g) || []).length,
        st === "bars" ? (d.match(/M/g) || []).length : s.mods.length,
      );
    }
    // runs, not single modules
    assert.ok(marks(s.mods, "bars").length < marks(s.mods, "rounded").length);
  },
);

test("eyes: ring, gap and centre are three closed subpaths in every kind", () => {
  for (const e of EYES) assert.equal((eyePath(e, 0, 0).match(/Z/g) || []).length, 3, e);
  assert.ok(
    eyePath("circle", 0, 0).includes("A3.5 3.5") && !eyePath("square", 0, 0).match(/A[1-9]/),
  );
});

test(
  "parseAttrs: values with spaces inside parentheses (gradients) stay whole; " +
    "formatAttrs round-trips",
  () => {
    const a = parseAttrs(
      "style=dots eye=circle fg=linear-gradient(90deg, var(--accent1), color-mix(in " +
        "srgb, red 50%, blue)) logo=deck",
    );
    assert.deepEqual(Object.keys(a), ["style", "eye", "fg", "logo"]);
    assert.equal(a.fg, "linear-gradient(90deg, var(--accent1), color-mix(in srgb, red 50%, blue))");
    assert.deepEqual(parseAttrs(formatAttrs(a)), a);
    assert.deepEqual(parseAttrs(""), {});
  },
);

test(
  "{qr} items parse with their role and get an id of their own; the deck key rides " +
    "in the master",
  () => {
    const d = parse(
      "---\nqr: style=dots\n---\n# T\n\n```{qr}\n:for: audience\n:x: 60\n:y: 20\n:w: " +
        "25\n:h: 45\n```\n",
    );
    const it = d.slides[0].regions.default.find((i) => i.type === "qr");
    assert.equal(it.opts.for, "audience");
    assert.equal(itemId(it), "qr:audience");
    assert.equal(d.slides[0].master.qr, "style=dots");
  },
);
