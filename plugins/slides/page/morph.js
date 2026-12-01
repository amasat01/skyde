// `:morph-from:` — the code of one cell animates token by token into another's: kept tokens move,
// new ones fade in, old ones fade out. Called from nav.js on slide change. Builds a temporary
// absolutely-positioned layer over the live editor, measured from the editor's own computed font so
// tokens land exactly where the real text is. No S state. split into tokens (words or single
// punctuation characters) with their offsets in the source; whitespace is not a token
const words = (s) =>
  [...s.matchAll(/\S+/g)].flatMap((m) =>
    [...m[0].matchAll(/\w+|[^\w]/g)].map((t) => ({ t: t[0], at: m.index + t.index })),
  );
/**
 * Token plan between two codes: {a, b, keep: [[i, j]...]} (LCS of the non-space tokens; i/j
 * index a and b).
 */
export function plan(from, to) {
  const a = words(from),
    b = words(to),
    L = Array.from({ length: a.length + 1 }, () => new Uint16Array(b.length + 1)),
    keep = [];
  for (let i = a.length - 1; i >= 0; i--)
    for (let j = b.length - 1; j >= 0; j--)
      L[i][j] = a[i].t === b[j].t ? L[i + 1][j + 1] + 1 : Math.max(L[i + 1][j], L[i][j + 1]);
  for (let i = 0, j = 0; i < a.length && j < b.length;) {
    if (a[i].t === b[j].t) keep.push([i++, j++]);
    else if (L[i + 1][j] >= L[i][j + 1]) i++;
    else j++;
  }
  return { a, b, keep };
}
// |tokens a| x |tokens b|: above this the LCS table is too slow, so skip the animation
const MAX_DIFF_CELLS = 90000;
/**
 * Animate `host` (a cell's .editor) from code `from` to `to`; the live editor is hidden
 * meanwhile. Resolves when done; nothing with reduced motion or a very large diff.
 */
export function morph(host, from, to, ms = 600) {
  const content = host.querySelector(".cm-content"),
    { a, b, keep } = plan(from, to);
  if (
    !content ||
    from === to ||
    a.length * b.length > MAX_DIFF_CELLS ||
    matchMedia("(prefers-reduced-motion: reduce)").matches
  )
    return Promise.resolve();
  const hr = host.getBoundingClientRect(),
    cr = content.getBoundingClientRect(),
    k = host.offsetWidth ? hr.width / host.offsetWidth : 1,
    cs = getComputedStyle(content);
  const layer = document.createElement("div");
  layer.className = "morph-layer";
  const lay = (code, toks) => {
    // the text laid out like the editor, each token in a span: its box in layer coordinates
    const pre = Object.assign(document.createElement("pre"), { className: "morph-pre" });
    let at = 0;
    pre.style.cssText =
      `left:${(cr.left - hr.left) / k}px;top:${(cr.top - hr.top) / k}px;font:${cs.font};` +
      `line-height:${cs.lineHeight};padding:${cs.padding};tab-size:4`;
    const sp = toks.map((w) => {
      pre.append(code.slice(at, w.at));
      at = w.at + w.t.length;
      return pre.appendChild(Object.assign(document.createElement("span"), { textContent: w.t }));
    });
    layer.append(pre);
    return {
      pre,
      pos: sp.map((e) => [e.offsetLeft + pre.offsetLeft, e.offsetTop + pre.offsetTop]),
    };
  };
  host.append(layer);
  const A = lay(from, a),
    B = lay(to, b);
  A.pre.remove();
  B.pre.remove();
  const kept = new Map(keep),
    used = new Set(keep.map((p) => p[1])),
    anims = [],
    tok = (w, [x, y], css) => {
      const e = Object.assign(document.createElement("span"), {
        textContent: w.t,
        className: "morph-tok",
      });
      e.style.cssText =
        `left:${x}px;top:${y}px;font:${cs.font};line-height:${cs.lineHeight};` + css;
      layer.append(e);
      return e;
    };
  const go = (e, kf) =>
    anims.push(e.animate(kf, { duration: ms, easing: "ease-in-out", fill: "both" }).finished);
  a.forEach((w, i) => {
    if (kept.has(i)) {
      const j = kept.get(i),
        e = tok(w, B.pos[j], "");
      go(e, [
        { transform: `translate(${A.pos[i][0] - B.pos[j][0]}px,${A.pos[i][1] - B.pos[j][1]}px)` },
        { transform: "none" },
      ]);
    } else go(tok(w, A.pos[i], ""), [{ opacity: 1 }, { opacity: 0 }]);
  });
  b.forEach((w, j) => {
    if (!used.has(j)) go(tok(w, B.pos[j], ""), [{ opacity: 0 }, { opacity: 1 }]);
  });
  host.dataset.morphing = "";
  const end = () => {
    layer.remove();
    delete host.dataset.morphing;
  };
  return Promise.all(anims).then(end, end);
}
