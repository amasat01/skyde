// Export: PDF (print stylesheet, one 16:9 slide per page), a handout PDF (notes under each slide),
// one self-contained HTML file, slide pictures, and a PowerPoint spec, a notebook and a markdown
// bundle built by the host. All are static copies with the cells' last outputs. Wired by
// index.js (initExport wires the Export page of the File backstage). Reads the live stage for
// theme colours and cell outputs; pictures for items PowerPoint cannot draw natively (icons,
// diagrams, QR) are rendered here to PNG. Reads D.stageSize, D.cur and D.workspace.
import { base64Of, blobOf } from "./deckblob.js";
import { mediaUrl } from "./deckdoc.js";
import { parse, place, sizeOf, splitTopLevel } from "./deck.js";
import { stageHex } from "./theme.js";
import { boxParts, preview } from "./slides.js";
import { union } from "./editcore.js";
import { diagramsDrawn } from "./rich.js";
import { host } from "./host.js";
import { sample } from "./sampler.js";
import { qrAddress, qrPlaceholder, qrRole, renderFor } from "./qrstyle.js";
import * as embed from "./embed.js";
import { $, adopt, D } from "./deckstate.js";

// ~1 MB of font files once base64-encoded; above that the export uses system fonts
const FONT_LIMIT = 1_400_000;

/**
 * Static page elements for every slide: code, blocks and the cells' current outputs. `a.text()`
 * deck text, `a.outFor(id)` the live `.out` node of a cell.
 */
function pages(a) {
  const d = parse(a.text()),
    codes = new Map(d.cells.map((c) => [c.id, c.code]));
  return d.slides.map((s, i) => {
    const page = document.createElement("div");
    page.className = "pv-frame page";
    page.append(filledView(a, d, codes, s, i));
    return page;
  });
}

// the static view of slide `s` (number `i`): the stage's DOM with each cell's code and last output
// in its slot
function filledView(a, d, codes, s, i) {
  const v = preview(s, codes, i, d.slides.length);
  const out = (id) => {
    const o = a.outFor(id);
    return o ? o.cloneNode(true) : null;
  };
  for (const slot of v.querySelectorAll("[data-for]")) {
    const o = out(slot.dataset.for);
    if (o && !v.querySelector(`[data-output="${slot.dataset.for}"]`)) slot.append(o);
  }
  for (const slot of v.querySelectorAll("[data-output]")) {
    const o = out(slot.dataset.output);
    if (o) slot.append(o);
  }
  return v;
}

// Items with no native PowerPoint form go as pictures drawn here (icons, mermaid diagrams, the QR
// while a share is live); the host draws a labelled placeholder otherwise.
// rasterise an <svg> element to a PNG data URL at w x h px; null when the browser cannot decode it
const toPng = (svg, w, h) =>
  new Promise((ok) => {
    // an <svg> element -> a PNG data URL
    svg.setAttribute("width", w);
    svg.setAttribute("height", h);
    const i = new Image(),
      c = Object.assign(document.createElement("canvas"), { width: w, height: h });
    i.onload = () => {
      c.getContext("2d").drawImage(i, 0, 0, w, h);
      ok(c.toDataURL("image/png"));
    };
    i.onerror = () => ok(null);
    i.src =
      "data:image/svg+xml;charset=utf-8," +
      encodeURIComponent(new XMLSerializer().serializeToString(svg));
  });
/**
 * A colour with theme tokens (var(--x), color-mix) as literal hex, also inside the stops of a
 * linear-gradient: the page has the tokens, the .pptx does not.
 */
function literal(v, stage) {
  if (!/var\(|color-mix\(/.test(v || "")) return v;
  const g = /^linear-gradient\((.*)\)$/.exec(v);
  if (!g) return host.theme.resolve(v, stage);
  return `linear-gradient(${splitTopLevel(g[1])
    .map((s) => {
      const m = /^(.*?)(\s+-?[\d.]+%)?$/.exec(s);
      return /^(-?[\d.]+deg|to )/.test(s) ? s : host.theme.resolve(m[1], stage) + (m[2] || "");
    })
    .join(", ")})`;
}
const ICON_PNG_PX = 256,
  QR_PNG_PX = 512; // picture sizes: large enough to stay sharp when scaled in PowerPoint
// a ```mermaid fence and its source
const FENCE = /^```mermaid\s*\n([\s\S]*?)^```/m;
// The percent of the slide `view` that `el` covers, as {x, y, w, h}; null without an element.
function rectIn(view, el) {
  if (!el) return null;
  const s = view.getBoundingClientRect(),
    r = el.getBoundingClientRect(),
    pct = (v, whole) => Math.round((v / whole) * 10000) / 100;
  return {
    x: pct(r.left - s.left, s.width),
    y: pct(r.top - s.top, s.height),
    w: pct(r.width, s.width),
    h: pct(r.height, s.height),
  };
}

// the paths of the images a Markdown text shows (fenced code does not show any)
const imagePaths = (text) =>
  [...text.replace(/^```[\s\S]*?^```/gm, "").matchAll(/!\[[^\]]*\]\(([^)\s]+)\)/g)].map(
    (m) => m[1],
  );

// the kinds of item whose slot the page fills with live content; an empty slot is not drawn
const LIVE_ONLY = new Set(["gauges", "web", "control", "terminal", "qr"]);

// Runs `measure` with the live content of item `it` mounted in its slot, the way the stage mounts
// it, so the slot has the size the live stage gives it; the content is taken out again before
// `measure` returns (the host's one gauges row and one terminal go back where they were).
function withLiveContent(view, it, measure) {
  const slot =
    LIVE_ONLY.has(it.type) && [...view.querySelectorAll(".slot")].find((x) => x.item === it);
  if (!slot) return measure();
  const row = document.querySelector({ gauges: ".gauges", terminal: ".term-host" }[it.type]),
    home = row && [row.parentNode, row.nextSibling],
    mounted =
      it.type === "qr"
        ? slot.append(qrPlaceholder())
        : host.outputs.mount(slot, { ...it, kind: it.type });
  try {
    return measure();
  } finally {
    if (home) home[0].insertBefore(row, home[1]);
    else {
      mounted?.release?.();
      slot.replaceChildren();
    }
  }
}

/**
 * Where the stage lays out one piece `part` ({role, text}) of item `it` of `region`, measured in
 * the slide's built view: `stage` the box of the piece (the layout box that holds it, less a title
 * it also holds, else the region, else the item's own slot), and for an item of text `images` the
 * box of each of its pictures and `diagram` that of its diagram. `taken` collects the picture
 * elements already given to a piece, so two pictures of one file are told apart in order.
 */
function laidOut(view, it, region, part, taken) {
  if (it.type !== "md") {
    const slot = [...view.querySelectorAll(".slot")].find((x) => x.item === it);
    return { stage: rectIn(view, slot) };
  }
  const box =
    (part.role && view.querySelector(`[data-box="${part.role}"]`)) ??
    view.querySelector(`.region[data-region="${region}"]`);
  const shown = [...view.querySelectorAll(".md img")].filter((i) => !i.closest(".slot"));
  const images = imagePaths(part.text ?? it.text ?? "").flatMap((path) => {
    const src = /^([a-z][\w+.-]*:|\/|#)/i.test(path) ? path : mediaUrl(decodeURI(path)),
      img = shown.find((i) => !taken.has(i) && i.getAttribute("src") === src);
    return img ? (taken.add(img), [rectIn(view, img)]) : [];
  });
  return { stage: box && union(boxParts(box).map((el) => rectIn(view, el))), images };
}

// {slide index: {item index: {pic, parts}}} for every item: `pic` the PNG data URL of an icon, QR
// code or diagram (a missing one means the host draws a placeholder), `parts` where the stage lays
// out each piece roleItems gives the item (see laidOut)
async function pictures(d, a) {
  // mermaid diagrams are drawn by the page's own (lazy) renderer in an off-screen copy of the slide
  const out = {},
    stage = document.getElementById("stage"),
    fg = getComputedStyle(stage).color,
    codes = new Map(d.cells.map((c) => [c.id, c.code])),
    offstage = Object.assign(document.createElement("div"), {
      style: `position:fixed;left:-9999px;top:0;width:${D.stageSize.w}px;height:${D.stageSize.h}px`,
    });
  document.body.append(offstage);
  try {
    for (const [si, s] of d.slides.entries()) {
      const items = Object.entries(s.regions).flatMap(([region, list]) =>
          list.map((it) => ({ it, region })),
        ),
        mm = items.some(({ it }) => FENCE.test(it.text || "")),
        view = filledView(a, d, codes, s, si),
        taken = new Set();
      offstage.replaceChildren(view);
      // preview() queued this slide's diagrams; no deadline under load
      if (mm) await diagramsDrawn();
      await Promise.all([...view.querySelectorAll("img")].map((i) => i.decode().catch(() => {})));
      const box = [...offstage.querySelectorAll(".mermaid[data-src]")];
      for (const [ii, { it, region }] of items.entries()) {
        let png = null,
          diagram = null;
        if (it.icon) {
          const n = host.ui.icon(it.opts);
          await host.ui.iconsLoaded();
          n.style.color = it.opts.color && /^#/.test(it.opts.color) ? it.opts.color : fg;
          png = await toPng(n, ICON_PNG_PX, ICON_PNG_PX);
        } else if (it.type === "embed") {
          png = await embed.still(it).catch(() => null); // a placeholder instead
        } else if (it.type === "qr" && qrAddress(it.opts)) {
          try {
            png = await toPng(
              renderFor(qrAddress(it.opts), qrRole(it.opts), stage, null),
              QR_PNG_PX,
              QR_PNG_PX,
            );
          } catch {
            /* a placeholder instead */
          }
        } else if (FENCE.test(it.text || "")) {
          const src = FENCE.exec(it.text)[1].trim(),
            b = box
              .find((x) => decodeURIComponent(x.dataset.src).trim() === src)
              ?.querySelector("svg");
          if (b) {
            const r = b.getBoundingClientRect();
            diagram = rectIn(view, b);
            png = await toPng(
              b.cloneNode(true),
              Math.round(r.width * 2) || 800,
              Math.round(r.height * 2) || 600,
            );
          }
        }
        const parts = withLiveContent(view, it, () =>
          roleItems(it, region).map((part) => laidOut(view, it, region, part, taken)),
        );
        if (diagram && parts.length) parts[parts.length - 1].diagram = diagram;
        (out[si] ||= {})[ii] = { pic: png, parts };
      }
    }
  } finally {
    offstage.remove();
  }
  return out;
}

// the open deck's file name without its .md, the stem of the downloaded export
const deckName = () =>
  (document.getElementById("file").textContent || "slides").replace(/\.md$/, "");

// hand a Blob to the browser as a download named `name`; a browser tab saves it in its own
// downloads folder and says so here (the app window asks for the place and names it itself)
function downloadBlob(blob, name) {
  const url = URL.createObjectURL(blob),
    l = Object.assign(document.createElement("a"), { href: url, download: name });
  document.body.append(l);
  l.click();
  l.remove();
  setTimeout(() => URL.revokeObjectURL(url), 10000);
  if (!window.skydeAppWindow) host.toast(`Downloaded ${name} to the browser's downloads folder`);
}

// ask the slides service to build export `kind` from `spec` (and the cells' `outputs`) and return
// the file it builds
async function build(kind, spec, outputs) {
  const reply = await host.api("export", { kind, spec, outputs, dir: D.deckDir }, { raw: true });
  return reply.blob();
}

// CSS keywords that stand for a font the browser picks (CSS Fonts 4 generic families, and the
// system-font aliases): a .pptx cannot name them, PowerPoint would fall back to its default
const BROWSER_PICKS = new Set([
  "serif",
  "sans-serif",
  "monospace",
  "cursive",
  "fantasy",
  "math",
  "emoji",
  "fangsong",
  "system-ui",
  "ui-serif",
  "ui-sans-serif",
  "ui-monospace",
  "ui-rounded",
  "-apple-system",
  "blinkmacsystemfont",
]);

// the first named family of a CSS font stack, unquoted: the name PowerPoint is given; "" when the
// stack names none (the export's own default font is used)
const familyOf = (stack) =>
  (stack ?? "")
    .split(",")
    .map((family) => family.trim().replace(/^["']|["']$/g, ""))
    .find((family) => family && !BROWSER_PICKS.has(family.toLowerCase())) ?? "";

/**
 * The look of the stage for the pptx post: the slide background, the heading, body and code font
 * families, and the `--hl-*` syntax colours, as the stage computes them in the mode in force.
 */
function pptxLook(stage) {
  const f = host.theme.read(stage, ["--font-head", "--font", "--font-code", "--font-code-user"]);
  const hl = ["keyword", "string", "number", "comment", "func", "type"];
  return {
    bg: stageHex("--bg"),
    fonts: {
      head: familyOf(f["--font-head"] || f["--font"]),
      body: familyOf(f["--font"]),
      code: familyOf(f["--font-code-user"] || f["--font-code"]),
    },
    hl: Object.fromEntries(hl.map((name) => [name, stageHex(`--hl-${name}`)])),
  };
}

// The pieces an item of a region is posted as, each with the `role` of the layout box it fills
// (title, body, left, right; none for a positioned item): the default region's first heading is
// its own piece, the title.
function roleItems(it, region) {
  const role = place(it) ? undefined : { default: "body", left: "left", right: "right" }[region];
  const heading = region === "default" && role && it.type === "md" && /^#{1,3}\s.*$/m.exec(it.text);
  if (!heading) return [{ role }];
  const rest = it.text.replace(heading[0], "").trim();
  return [{ role: "title", text: heading[0] }, ...(rest ? [{ role, text: rest }] : [])];
}

/**
 * What the deck says about a slide's layout pieces, resolved for the export: the layout's
 * `template_<layout>` members (places as [x, y, w, h] in percent, "hidden", text styles), the
 * slide's own `boxes:` over them.
 */
function resolvedTemplate(slide) {
  const {
      title_slot: _slot,
      ignored: _ignored,
      ...members
    } = { ...slide.template, ...slide.style },
    place = (r) => [r.x, r.y, r.w, r.h];
  return {
    ...Object.fromEntries(
      Object.entries(members).map(([k, v]) => [k, typeof v === "object" ? place(v) : v]),
    ),
    ...Object.fromEntries(Object.entries(slide.boxes).map(([k, r]) => [k, place(r)])),
  };
}
/**
 * The parsed deck as JSON for the host's python-pptx builder (the final state of every
 * reveal), with the cells' last outputs.
 */
async function pptx(a) {
  const d = parse(a.text());
  const laid = await pictures(d, a),
    stage = document.getElementById("stage");
  const spec = {
    template: d.meta.template || "",
    stage: D.stageSize, // the writer scales text sizes from the stage's width to the slide's
    panel: stageHex("--surface"),
    fg: stageHex("--text-2"), // the colour of the slides' text (`.slide` wears `--text-2`)
    ...pptxLook(stage),
    slides: d.slides.map((s, si) => ({
      notes: s.notes,
      layout: s.layout, // as the slide view reads it: `layout:`, else "default"
      title_slot: s.template.title_slot, // the template placeholder the deck gives the title
      template: resolvedTemplate(s),
      items: Object.entries(s.regions)
        .flatMap(([region, list]) => list.map((it) => ({ it, region })))
        .flatMap(({ it, region }, ii) =>
          roleItems(it, region).map((part, pi) => ({
            type: it.type,
            rect: place(it),
            ...laid[si]?.[ii]?.parts[pi], // stage, images, diagram
            text: part.text ?? it.text ?? "",
            role: part.role,
            id: it.cell?.id ?? it.id,
            code: it.cell?.code,
            for: it.for,
            shape: !!it.shape,
            icon: !!it.icon,
            pic: laid[si]?.[ii]?.pic,
            opts: Object.fromEntries(
              Object.entries(it.opts || {}).map(([k, v]) => [
                k,
                /^(fill|stroke|color)$/.test(k) ? literal(v, stage) : v,
              ]),
            ),
          })),
        )
        // what the stage does not show (a heading on a layout with no title box) is not exported
        .filter((item) => item.rect || item.stage),
    })),
  };
  downloadBlob(await build("pptx", spec, a.logs()), `${deckName()}.pptx`);
}

/**
 * The deck as the exports that carry cells show it: per slide its text, notes and the cells the
 * page displays, each with the code it shows (null when the cell is `:show: output` or `none`) and
 * its output events (none when `:show: code` or `none`, unless an `{output}` block of the slide
 * shows them).
 */
function frozen(a) {
  const d = parse(a.text()),
    logs = a.logs();
  return {
    name: deckName(),
    slides: d.slides.map((s) => {
      const text = [],
        cells = [];
      for (const it of Object.values(s.regions).flat()) {
        if (it.type === "md" || it.type === "block") text.push(it.text ?? "");
        const shown = it.type === "cell" ? it.opts.show || "both" : "output";
        if (it.type !== "cell" && it.type !== "output") continue;
        const id = it.cell?.id ?? it.for,
          code = it.type === "cell" && ["both", "code"].includes(shown) ? it.cell.code : null,
          events = shown === "both" || shown === "output" ? (logs[id] ?? []) : [];
        if (code !== null || events.length) cells.push({ id, code, events });
      }
      return { text: text.join("\n\n"), notes: s.notes, cells };
    }),
  };
}

// each page with its slide's speaker notes below it, on a taller sheet (deck-modes.css `.handout`)
function handoutPages(a) {
  const notes = parse(a.text()).slides.map((s) => s.notes);
  return pages(a).map((page, i) => {
    const sheet = Object.assign(document.createElement("div"), { className: "handout" });
    sheet.append(
      page,
      Object.assign(document.createElement("div"), {
        className: "handout-notes",
        textContent: notes[i],
      }),
    );
    return sheet;
  });
}

// PDF: build the pages in a .deck-print sheet and print it through the host, which shows only it
// while printing. With `handout` each slide's notes go below it.
async function pdf(a, handout = false) {
  const sheet = Object.assign(document.createElement("div"), { className: "deck-print" });
  sheet.append(...(handout ? handoutPages(a) : pages(a)));
  await embed.stillsReady();
  host.print(sheet);
}

// read a URL and return it as a data: URI, so the exported HTML needs no network
const dataUri = async (url) => {
  const b = await blobOf(url);
  return new Promise((res) => {
    const f = new FileReader();
    f.onload = () => res(f.result);
    f.readAsDataURL(b);
  });
};

// every CSS rule of the page as text, with web fonts inlined as data: URIs unless that would exceed
// FONT_LIMIT
async function styles() {
  const rules = [],
    faces = [];
  for (const ss of document.styleSheets) {
    let list;
    try {
      list = [...ss.cssRules];
    } catch {
      continue;
    }
    for (const r of list) {
      if (r instanceof CSSFontFaceRule) faces.push([r, ss.href || location.href]);
      else rules.push(r.cssText);
    }
  }
  const inlined = [];
  let size = 0;
  for (const [r, base] of faces) {
    let css = r.cssText;
    for (const m of [...css.matchAll(/url\("?([^")]+)"?\)/g)]) {
      if (m[1].startsWith("data:")) continue;
      const u = await dataUri(new URL(m[1], base)).catch(() => null);
      if (u) {
        size += u.length;
        css = css.replace(m[1], u);
      }
    }
    inlined.push(css);
  }
  return [...rules, ...(size <= FONT_LIMIT ? inlined : [])].join("\n");
}

// the pages in one holder, their images inlined as data: URIs so they need no network
async function inlinedPages(a) {
  const holder = document.createElement("div");
  holder.append(...pages(a));
  await embed.stillsReady();
  for (const img of /** @type {NodeListOf<HTMLImageElement>} */ (
    holder.querySelectorAll("img[src]")
  ))
    if (!img.src.startsWith("data:")) img.src = await dataUri(img.src).catch(() => img.src);
  return holder;
}

// the complete self-contained HTML document: the pages, inlined images, CSS, and a tiny script that
// scales each page to its width
async function html(a) {
  const holder = await inlinedPages(a),
    css = await styles(),
    title = document.getElementById("file").textContent || "slides",
    rootStyle = document.documentElement.style.cssText.replace(/"/g, "&quot;");
  return (
    `<!doctype html><html lang="en" style="${rootStyle}"><head><meta charset="utf-8">` +
    `<title>${title.replace(/</g, "&lt;")}</title>` +
    `<style>${css}\nbody{display:block;height:auto;overflow:auto;background:#222}` +
    `.pv-frame.page{width:min(96vw,1600px);margin:24px auto}</style></head>` +
    `<body>${holder.innerHTML}` +
    `<script>const fit=()=>document.querySelectorAll(".page").forEach((p)=>{` +
    `p.firstElementChild.style.transform="scale("+p.clientWidth/${D.stageSize.w}+")"});` +
    `addEventListener("resize",fit);fit()</script></body></html>`
  );
}

// build the HTML export and save it
async function download(a) {
  downloadBlob(new Blob([await html(a)], { type: "text/html" }), `${deckName()}.html`);
}

/** The picture size of the deck's `size:` setting: 3840 x 2160 for 4k, else 1920 x 1080. */
const PICTURE = { fhd: [1920, 1080], "4k": [3840, 2160] };

/**
 * One PNG per slide at the deck's picture size (`size:`, see PICTURE), as data URLs: the slide as
 * the HTML export has it (inlined CSS, fonts and images), drawn through an <svg> foreignObject by
 * `toPng`. `slides` (1-based numbers; default every slide) narrows it.
 */
async function slidePictures(a, { slides = null } = {}) {
  const holder = await inlinedPages(a),
    [pw, ph] = PICTURE[sizeOf(parse(a.text()).meta)],
    // the stylesheet's :root tokens apply to the wrapper that carries the theme's own tokens
    css = (await styles()).replaceAll(":root", ".frozen"),
    { w, h } = D.stageSize,
    theme = document.documentElement.style.cssText,
    out = [];
  const total = holder.children.length; // each page leaves the holder as it is drawn
  for (const [i, page] of /** @type {HTMLElement[]} */ ([...holder.children]).entries()) {
    if (slides && !slides.includes(i + 1)) continue;
    page.style.width = `${w}px`;
    const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg"),
      object = document.createElementNS("http://www.w3.org/2000/svg", "foreignObject"),
      frame = document.createElement("div"),
      sheet = document.createElement("style");
    svg.setAttribute("viewBox", `0 0 ${w} ${h}`);
    object.setAttribute("width", String(w));
    object.setAttribute("height", String(h));
    frame.setAttribute("xmlns", "http://www.w3.org/1999/xhtml");
    frame.className = "frozen";
    frame.style.cssText = `${theme};width:${w}px;height:${h}px`;
    sheet.textContent = css;
    frame.append(sheet, page);
    object.append(frame);
    svg.append(object);
    const png = await toPng(svg, pw, ph);
    if (!png) throw new Error("the browser could not draw a slide");
    out.push({ number: i + 1, total, png });
  }
  return out;
}

// build `kind` (notebook, images or markdown zip) on the host from the page's `payload()` and
// download it as <deck><suffix>; the workspace bundle has its own path (workspaceBundle)
async function exportFromHost(kind, suffix, payload) {
  downloadBlob(await build(kind, await payload()), `${deckName()}${suffix}`);
}

// the open workspace as a .skydebundle: unsaved edits are written first, the host commits what
// changed since the last version into the bundle
async function workspaceBundle(a) {
  downloadBlob(await host.workspace.bundle(), `${deckName()}.skydebundle`);
}

// Answer the slides service's page request `render {slide}`: draw that slide with the export
// renderer; the answer is {number, total, png} with the PNG as base64.
async function drawSlide(a, { slide }) {
  const [{ number, total, png }] = await slidePictures(a, { slides: [slide] });
  return { number, total, png: await base64Of(await blobOf(png)) };
}

// "Render slides for review": the slides service asks this page (see drawSlide) and writes the
// pictures into the workspace's .skyde/renders/; unsaved edits are written first
async function renderForReview(a) {
  await a.saveDeck();
  const { written } = await host.api("render", {});
  a.toast(`Rendered ${written.length} slides into .skyde/renders`);
}

/** Draw the current slide into the Export page's preview, as the picture export draws it. */
async function drawPreview(a) {
  const figure = $("bs-preview");
  figure.querySelector("img")?.remove();
  try {
    const [{ png }] = await slidePictures(a, { slides: [D.cur + 1] });
    figure.prepend(
      Object.assign(document.createElement("img"), { src: png, alt: "The current slide" }),
    );
  } catch (e) {
    a.toast(`The preview could not be drawn: ${e.message}`, { level: "error" });
  }
}

/** index.js's hooks (initExport's `a`), which the Export page's preview draws with. */
let hooks;

/** Wire the Export page's rows and the render requests. */
export function initExport(a) {
  a.handleRequest("render", (params) => drawSlide(a, params));
  a.handleRequest("sample", sample);
  hooks = a;
  const formats = {
    pdf: () => pdf(a),
    html: () => download(a),
    pptx: () => pptx(a),
    ipynb: () => exportFromHost("ipynb", ".ipynb", () => frozen(a)),
    handout: () => pdf(a, true),
    images: () =>
      exportFromHost("images", "-images.zip", async () => ({ slides: await slidePictures(a) })),
    markdown: () => exportFromHost("markdown", "-markdown.zip", () => frozen(a)),
    bundle: () => workspaceBundle(a),
    renders: () => renderForReview(a),
  };
  for (const row of document.querySelectorAll("[data-export]"))
    row.onclick = () => {
      host.backstage.close(); // the print and picture routes draw the editor's own page
      Promise.resolve()
        .then(formats[row.dataset.export])
        .catch((e) => a.toast(`Export failed: ${e.message}`, { level: "error" }));
    };
}

/** Draw the Export page (manifest `backstage` "export") in the host's `box`: rows and preview. */
export function drawExportPage(box) {
  adopt(box, "bs-export");
  for (const row of document.querySelectorAll("#bs-formats [data-workspace]"))
    row.hidden = !D.workspace;
  drawPreview(hooks);
}
