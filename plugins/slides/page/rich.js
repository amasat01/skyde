// Maths ($..$, $$..$$ via KaTeX) and ```mermaid fences (lazy bundle) inside rendered Markdown.
// slides.js installs mathPlugin into markdown-it and calls enrich() on each rendered .md element
// after sanitising; diagramstyle.js reuses renderDiagram for its preview. Mermaid is loaded on
// first use only. Reads theme colours through theme.js; no S state.
import katex from "./vendor/katex.js";

/**
 * markdown-it plugin: `$..$` and `$$..$$` become <span class="math" data-tex data-d>
 * placeholders; `\$` stays a dollar sign (the escape rule takes it first), code spans never
 * reach this rule.
 */
export function mathPlugin(md) {
  md.inline.ruler.before("escape", "math", (st, silent) => {
    const s = st.src,
      p = st.pos;
    if (s[p] !== "$") return false;
    const d = s[p + 1] === "$",
      o = p + (d ? 2 : 1);
    let e = o;
    for (; (e = s.indexOf(d ? "$$" : "$", e)) >= 0 && s[e - 1] === "\\"; e++);
    const tex = e < 0 ? "" : s.slice(o, e);
    if (
      e < 0 ||
      !tex.trim() ||
      (!d && (/^\s|\s$/.test(tex) || /\d/.test(s[e + 1] || "") || tex.includes("\n\n")))
    )
      return false;
    if (!silent) {
      const t = st.push("html_inline", "", 0);
      t.content =
        `<span class="math" data-d="${d ? 1 : ""}" ` +
        `data-tex="${md.utils.escapeHtml(tex)}"></span>`;
    }
    st.pos = e + (d ? 2 : 1);
    return true;
  });
  const fence = md.renderer.rules.fence;
  md.renderer.rules.fence = (tk, i, ...r) =>
    tk[i].info.trim() === "mermaid"
      ? `<div class="mermaid" data-src="${encodeURIComponent(tk[i].content)}"></div>\n`
      : fence(tk, i, ...r);
}

import { parseAttrs } from "./deck.js";
import { host } from "./host.js";
// Mermaid: ONE theme-derived style (themeVars), then the deck key `mermaid:`, then the block's own
// attributes (most specific wins).
/** The attribute names a diagram style can carry, on the deck (`mermaid:`) and on a block. */
export const MERMAID_KEYS = ["look", "curve", "palette", "radius", "line", "font", "fit"];
let mm,
  seq = 0,
  queue = Promise.resolve(),
  deckStyle = "";
// cache: JSON [src, cfg] -> svg markup, because mermaid.render is slow and slides are re-mounted
// often
const done = new Map();
// diagrams render one at a time (see `queue`): render() is not re-entrant with initialize(), and
// each diagram may use a different config
/**
 * The deck default (`mermaid: look=handDrawn curve=step`), set by the app before it builds
 * slides.
 */
export const setDeckMermaid = (s) => {
  deckStyle = s || "";
};
/** Effective diagram attributes: deck default overridden by `own` (a block's attributes). */
const mmAttrs = (own) => ({
  ...parseAttrs(deckStyle),
  ...Object.fromEntries(
    MERMAID_KEYS.filter((k) => own?.[k] != null && own[k] !== "").map((k) => [k, own[k]]),
  ),
});
// a CSS colour expression resolved on element `at` to a concrete rgb() string (khroma, mermaid's
// colour library, cannot parse var() or color-mix())
const tok = (expr, at) => {
  const [r, g, b] = host.ui.colour.parseHex(host.theme.resolve(expr, at));
  return `rgb(${r},${g},${b})`;
};
/**
 * The Mermaid themeVariables from the slide's tokens (khroma needs concrete colours):
 * transparent background, panel/accent-tint nodes, accent borders and arrows, --fg text, the
 * theme's body font.
 */
function themeVars(at, a = {}) {
  const A = (i) => `var(--accent${i}, var(--accent1, var(--accent)))`,
    mix = (c, p) => tok(`color-mix(in srgb, ${c} ${p}%, var(--surface, var(--bg)))`, at),
    acc = tok(A(1), at),
    fg = tok("var(--fg, var(--text))", at);
  const v = {
    background: "transparent",
    primaryColor: mix(A(1), 16),
    secondaryColor: mix(A(2), 16),
    tertiaryColor: mix(A(3), 16),
    primaryBorderColor: acc,
    secondaryBorderColor: acc,
    tertiaryBorderColor: acc,
    lineColor: acc,
    clusterBorder: acc,
    primaryTextColor: fg,
    secondaryTextColor: fg,
    tertiaryTextColor: fg,
    textColor: fg,
    nodeTextColor: fg,
    titleColor: fg,
    labelTextColor: fg,
    edgeLabelBackground: tok("var(--bg)", at),
    clusterBkg: tok("color-mix(in srgb, var(--surface, var(--bg)) 70%, var(--bg))", at),
    fontFamily: a.font || getComputedStyle(at).fontFamily,
  };
  for (let i = 0; i < 12; i++) {
    v["cScale" + i] = mix(A((i % 6) + 1), 30);
    v["pie" + (i + 1)] = tok(A((i % 6) + 1), at);
  }
  return v;
}
// palette=accents: give each node/cluster its own accent colour in turn (six accents, repeating)
const cycle = (box, at) =>
  [...box.querySelectorAll(".node, .cluster")].forEach((n, i) => {
    const c = `var(--accent${(i % 6) + 1}, var(--accent1, var(--accent)))`;
    for (const e of n.querySelectorAll("rect, polygon, circle, ellipse, path")) {
      e.style.fill = `color-mix(in srgb, ${c} 22%, var(--surface, var(--bg)))`;
      e.style.stroke = c;
    }
  }); // palette=accents
// render one diagram into `box`: effective style, mermaid config, then SVG (cached by
// source+config). A syntax error is shown as the first line of the message in the box.
async function run(box, src, own) {
  mm ||= (await import("./vendor/mermaid.js")).default;
  const at = box.closest(".slide") || document.getElementById("stage") || document.body,
    a = mmAttrs(own);
  const cfg = {
    startOnLoad: false,
    securityLevel: "strict",
    suppressErrorRendering: true,
    theme: "base",
    themeVariables: themeVars(at, a),
    look: a.look === "handDrawn" ? "handDrawn" : "classic",
    flowchart: { curve: ["basis", "linear", "step"].includes(a.curve) ? a.curve : "basis" },
  };
  box.dataset.fit = a.fit === "natural" ? "natural" : "contain";
  box.dataset.pal = a.palette === "accents" ? "accents" : "mono";
  const r = parseFloat(a.radius),
    w = parseFloat(a.line);
  box.style.setProperty(
    "--mmd-r",
    (r >= 0 ? r : parseFloat(getComputedStyle(at).getPropertyValue("--exhibit-radius")) || 0) +
      "px",
  );
  if (w > 0) {
    box.dataset.line = "";
    box.style.setProperty("--mmd-w", w + "px");
  } else delete box.dataset.line;
  const k = JSON.stringify([src, cfg]);
  try {
    if (!done.has(k)) {
      mm.initialize(cfg);
      done.set(k, (await mm.render("mmd" + ++seq, src)).svg);
    }
    box.classList.remove("err");
    box.innerHTML = done.get(k);
    if (box.dataset.pal === "accents") cycle(box, at);
  } catch (e) {
    document.getElementById("dmmd" + seq)?.remove();
    box.classList.add("err");
    box.textContent = String(e.message || e).split("\n")[0];
  }
}
// Diagrams whose box was not in the document when their turn came: a detached element has no
// computed style, so its colours would all read as black. Each is drawn when its box is attached;
// weak references, so a box that is thrown away never attached is not kept alive.
const unattached = new Set();
let attachWatch = null;
function drawWhenAttached(box, src, own) {
  unattached.add({ box: new WeakRef(box), src, own });
  attachWatch ||= new MutationObserver(() => {
    for (const job of unattached) {
      const waiting = job.box.deref();
      if (!waiting) unattached.delete(job);
      else if (waiting.isConnected) {
        unattached.delete(job);
        renderDiagram(waiting, job.src, job.own);
      }
    }
    if (!unattached.size) {
      attachWatch?.disconnect();
      attachWatch = null;
    }
  });
  attachWatch.observe(document.documentElement, { childList: true, subtree: true });
}
/**
 * Draw `src` into `box` with the block attributes `own` (serial; the panel's preview uses it
 * too). A box that is not in the document yet is drawn once it is attached.
 */
export const renderDiagram = (box, src, own) =>
  (queue = queue
    .then(() => (box.isConnected ? run(box, src, own) : drawWhenAttached(box, src, own)))
    .catch(() => {}));
/** Resolves when every diagram queued so far is drawn (or shows its error). */
export const diagramsDrawn = () => queue;
/**
 * Fill the placeholders of a rendered .md element (after sanitising): formulas now, diagrams
 * when the lazy bundle is in.
 */
export function enrich(el, opts) {
  for (const m of el.querySelectorAll("span.math[data-tex]"))
    m.innerHTML = katex.renderToString(m.dataset.tex, {
      displayMode: !!m.dataset.d,
      throwOnError: false,
      output: "htmlAndMathml",
    });
  const boxes = [...el.querySelectorAll(".mermaid[data-src]")];
  if (boxes.length) el.classList.add("mmd");
  for (const b of boxes) renderDiagram(b, decodeURIComponent(b.dataset.src), opts);
}
