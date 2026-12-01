// A small QR encoder (byte mode, levels M and H, versions 1 to 6: up to 106 bytes at M, 58 at H),
// all eight masks scored; no network, no dependency. Also the pure drawing helpers (module and
// finder-eye shapes) that qrstyle.js renders. Used by qrstyle.js and qrpanel.js. No DOM, no S
// state. Written to ISO/IEC 18004: block tables (BLK), Reed-Solomon over GF(256) with polynomial
// 0x11d, function patterns, zig-zag placement, mask scoring. Block layout per error-correction
// level, indexed by version - 1: [data codewords, EC codewords per block, data codewords of each
// block]
const BLK = {
  M: [
    [16, 10, [16]],
    [28, 16, [28]],
    [44, 26, [44]],
    [64, 18, [32, 32]],
    [86, 24, [43, 43]],
    [108, 16, [27, 27, 27, 27]],
  ],
  H: [
    [9, 17, [9]],
    [16, 28, [16]],
    [26, 22, [13, 13]],
    [36, 16, [9, 9, 9, 9]],
    [46, 22, [11, 11, 12, 12]],
    [60, 28, [15, 15, 15, 15]],
  ],
};
// FMT: level -> the 2 format-info bits. EXP/LOG: antilog and log tables of GF(256), built just
// below.
const FMT = { M: 0, H: 2 },
  EXP = [],
  LOG = [];
for (let i = 0, x = 1; i < 255; i++) {
  EXP[i] = x;
  LOG[x] = i;
  x = (x << 1) ^ (x & 128 ? 0x11d : 0);
}
const mul = (a, b) => (a && b ? EXP[(LOG[a] + LOG[b]) % 255] : 0);
// Reed-Solomon: the `n` error-correction codewords of `data` (remainder of division by the
// generator polynomial)
function rs(data, n) {
  let g = [1];
  for (let i = 0; i < n; i++) {
    const h = Array(g.length + 1).fill(0);
    g.forEach((c, j) => {
      h[j] ^= c;
      h[j + 1] ^= mul(c, EXP[i]);
    });
    g = h;
  }
  const r = Array(n).fill(0);
  for (const b of data) {
    const f = b ^ r.shift();
    r.push(0);
    g.slice(1).forEach((c, j) => {
      r[j] ^= mul(c, f);
    });
  }
  return r;
}
// the eight data-mask predicates of the standard: a module is flipped where the predicate is true
const MASK = [
  (x, y) => (x + y) % 2 === 0,
  (x, y) => y % 2 === 0,
  (x, y) => x % 3 === 0,
  (x, y) => (x + y) % 3 === 0,
  (x, y) => (Math.floor(x / 3) + Math.floor(y / 2)) % 2 === 0,
  (x, y) => ((x * y) % 2) + ((x * y) % 3) === 0,
  (x, y) => (((x * y) % 2) + ((x * y) % 3)) % 2 === 0,
  (x, y) => (((x + y) % 2) + ((x * y) % 3)) % 2 === 0,
];
// the interleaved data + error-correction bit stream of `text` at `level`, and the version v (size
// 21 + 4v)
function bitStream(text, level) {
  const bytes = [...new TextEncoder().encode(text)],
    tab = BLK[level],
    v = tab.findIndex(([c]) => c >= bytes.length + 2),
    bits = [];
  if (v < 0) throw new Error("QR text too long");
  const put = (x, n) => {
      for (let i = n - 1; i >= 0; i--) bits.push((x >> i) & 1);
    },
    [total, ecn, sizes] = tab[v];
  put(4, 4);
  put(bytes.length, 8);
  bytes.forEach((b) => put(b, 8));
  put(0, Math.min(4, total * 8 - bits.length));
  while (bits.length % 8) bits.push(0);
  const data = [];
  for (let i = 0; i < bits.length; i += 8) data.push(parseInt(bits.slice(i, i + 8).join(""), 2));
  // pad codewords alternate 0xEC, 0x11 up to the capacity
  for (let p = 0xec; data.length < total; p ^= 0xec ^ 0x11) data.push(p);
  let at = 0;
  const blocks = sizes.map((n) => data.slice(at, (at += n))),
    eccs = blocks.map((b) => rs(b, ecn)),
    cw = [];
  for (let i = 0; i < Math.max(...sizes); i++)
    for (const b of blocks) if (i < b.length) cw.push(b[i]);
  for (let i = 0; i < ecn; i++) for (const e of eccs) cw.push(e[i]);
  return { v, stream: cw.flatMap((b) => [7, 6, 5, 4, 3, 2, 1, 0].map((i) => (b >> i) & 1)) };
}
// the empty matrices of a version-v code: m (modules) and fn (which modules are function patterns),
// with the timing, finder and alignment patterns drawn
function functionPatterns(v, size) {
  const grid = () => Array.from({ length: size }, () => Array(size).fill(false)),
    m = grid(),
    fn = grid();
  const set = (x, y, d) => {
    if (x >= 0 && y >= 0 && x < size && y < size) {
      m[y][x] = d;
      fn[y][x] = true;
    }
  };
  for (let i = 0; i < size; i++) {
    set(6, i, i % 2 === 0);
    set(i, 6, i % 2 === 0);
  }
  for (const [cx, cy] of [
    [3, 3],
    [size - 4, 3],
    [3, size - 4],
  ])
    for (let dy = -4; dy <= 4; dy++)
      for (let dx = -4; dx <= 4; dx++)
        set(cx + dx, cy + dy, ![2, 4].includes(Math.max(Math.abs(dx), Math.abs(dy))));
  if (v)
    for (let dy = -2; dy <= 2; dy++)
      for (let dx = -2; dx <= 2; dx++)
        set(size - 7 + dx, size - 7 + dy, Math.max(Math.abs(dx), Math.abs(dy)) !== 1);
  return { m, fn, set };
}
// 15 format bits (the level, the mask), BCH-protected, in both copies; w(x, y, dark) writes one
// module
function writeFormat(w, level, mask, size) {
  const d = (FMT[level] << 3) | mask;
  let r = d;
  for (let i = 0; i < 10; i++) r = (r << 1) ^ ((r >>> 9) * 0x537);
  const b = ((d << 10) | r) ^ 0x5412,
    g = (i) => ((b >>> i) & 1) === 1;
  for (let i = 0; i <= 5; i++) w(8, i, g(i));
  w(8, 7, g(6));
  w(8, 8, g(7));
  w(7, 8, g(8));
  for (let i = 9; i < 15; i++) w(14 - i, 8, g(i));
  for (let i = 0; i < 8; i++) w(size - 1 - i, 8, g(i));
  for (let i = 8; i < 15; i++) w(8, size - 15 + i, g(i));
  w(8, size - 8, true);
}
// place the bit stream in 2-column strips from the right, zig-zagging up and down, skipping the
// timing column 6 and function modules
function placeStream(m, fn, stream, size) {
  let k = 0;
  for (let right = size - 1; right >= 1; right -= 2) {
    if (right === 6) right = 5;
    for (let vert = 0; vert < size; vert++)
      for (let j = 0; j < 2; j++) {
        const x = right - j,
          y = ((right + 1) & 2) === 0 ? size - 1 - vert : vert;
        if (!fn[y][x] && k < stream.length) m[y][x] = stream[k++] === 1;
      }
  }
}
// mask quality score (lower is better): runs of 5+, 2x2 blocks, finder-like patterns, dark/light
// balance
function penalty(t, size) {
  let p = 0;
  const lines = [...t, ...t[0].map((_, x) => t.map((r) => r[x]))];
  for (const L of lines) {
    let run = 1;
    for (let i = 1; i <= size; i++) {
      if (i < size && L[i] === L[i - 1]) run++;
      else {
        if (run >= 5) p += run - 2;
        run = 1;
      }
    }
    p +=
      40 *
      (
        L.map(Number)
          .join("")
          .match(/(?=10111010000|00001011101)/g) || []
      ).length;
  }
  for (let y = 0; y < size - 1; y++)
    for (let x = 0; x < size - 1; x++)
      if (t[y][x] === t[y][x + 1] && t[y][x] === t[y + 1][x] && t[y][x] === t[y + 1][x + 1]) p += 3;
  return (
    p +
    10 *
      Math.floor(Math.abs(t.flat().filter(Boolean).length * 20 - size * size * 10) / (size * size))
  );
}
// try all eight masks (with their format bits written) and keep the rows with the lowest penalty
function bestMask(m, fn, level, size) {
  let best = null;
  for (let mask = 0; mask < 8; mask++) {
    const t = m.map((r, y) => r.map((d, x) => d !== (!fn[y][x] && MASK[mask](x, y))));
    writeFormat(
      (x, y, d) => {
        t[y][x] = d;
      },
      level,
      mask,
      size,
    );
    const p = penalty(t, size);
    if (!best || p < best.p) best = { p, rows: t };
  }
  return best.rows;
}
/**
 * The module matrix of `text` at error-correction `level` ("M", or "H" for a logo): {size, rows}
 * with rows[y][x] true for a dark module.
 */
export function qr(text, level = "M") {
  const { v, stream } = bitStream(text, level),
    size = 21 + 4 * v,
    { m, fn, set } = functionPatterns(v, size);
  writeFormat(set, level, 0, size);
  placeStream(m, fn, stream, size);
  return { size, rows: bestMask(m, fn, level, size) };
}

// --- shapes (pure: SVG path data in module units)
/** Module and finder-eye shape names offered by the QR style panel. */
export const STYLES = ["square", "rounded", "dots", "diamond", "bars"],
  EYES = ["square", "rounded", "circle", "leaf"];
/**
 * A rectangle with per-corner radii [tl, tr, br, bl] as path data.
 * @param {number} x
 * @param {number} y
 * @param {number} w
 * @param {number} h
 * @param {number[]} radii
 */
const rr = (x, y, w, h, [a, b, c, d]) =>
  `M${x + a} ${y}H${x + w - b}A${b} ${b} 0 0 1 ${x + w} ${y + b}V${y + h - c}` +
  `A${c} ${c} 0 0 1 ${x + w - c} ${y + h}H${x + d}A${d} ${d} 0 0 1 ${x} ${y + h - d}` +
  `V${y + a}A${a} ${a} 0 0 1 ${x + a} ${y}Z`;
// corner radii [tl, tr, br, bl] per finder-eye shape, for a square of side s
const EYE_RADII = {
  square: () => [0, 0, 0, 0],
  rounded: (s) => Array(4).fill(s * 0.3),
  circle: (s) => Array(4).fill(s / 2),
  leaf: (s) => [s * 0.45, 0, s * 0.45, 0],
};
/** A finder pattern at (x, y): ring, gap and centre as one even-odd path. */
export const eyePath = (kind, x, y) =>
  rr(x, y, 7, 7, EYE_RADII[kind](7)) +
  rr(x + 1, y + 1, 5, 5, EYE_RADII[kind](5)) +
  rr(x + 2, y + 2, 3, 3, EYE_RADII[kind](3));
// one module of `style` at (x, y); `bars` is drawn per column run by `marks`, so it has no entry
// here
const MARK = {
  square: (x, y) => `M${x} ${y}h1v1h-1z`,
  rounded: (x, y) => rr(x + 0.04, y + 0.04, 0.92, 0.92, Array(4).fill(0.3)),
  dots: (x, y) => `M${x + 0.04} ${y + 0.5}a.46 .46 0 1 0 .92 0a.46 .46 0 1 0 -.92 0`,
  diamond: (x, y) =>
    `M${x + 0.5} ${y - 0.04}L${x + 1.04} ${y + 0.5}L${x + 0.5} ${y + 1.04}L${x - 0.04} ${y + 0.5}Z`,
};
/**
 * The finder-eye origins, and the dark modules outside the three finder areas (and outside
 * `skip(x, y)`, e.g. a logo pad) as module origins.
 * @param {(x: number, y: number) => boolean} [skip]
 */
export function shapes(rows, skip = () => false) {
  const n = rows.length,
    eyes = [
      [0, 0],
      [n - 7, 0],
      [0, n - 7],
    ],
    inEye = (x, y) => eyes.some(([a, b]) => x >= a - 1 && x <= a + 7 && y >= b - 1 && y <= b + 7),
    mods = [];
  rows.forEach((r, y) =>
    r.forEach((d, x) => {
      if (d && !inEye(x, y) && !skip(x, y)) mods.push([x, y]);
    }),
  );
  return { eyes, mods };
}
/** Path data of the modules in `style`. */
export function marks(mods, style) {
  if (style !== "bars") return mods.map(([x, y]) => MARK[style](x, y)).join("");
  const col = new Map();
  for (const [x, y] of mods) (col.get(x) || col.set(x, []).get(x)).push(y);
  let d = "";
  for (const [x, ys] of col)
    for (let i = 0, s = 0; i < ys.length; i++)
      if (i === ys.length - 1 || ys[i + 1] !== ys[i] + 1) {
        d += rr(x + 0.1, ys[s], 0.8, ys[i] - ys[s] + 1, Array(4).fill(0.4));
        s = i + 1;
      }
  return d;
}
