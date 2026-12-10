// Export: PDF (print stylesheet, one 16:9 slide per page), a handout PDF (notes under each slide),
// one self-contained HTML file, slide pictures, and a PowerPoint spec, a notebook and a markdown
// bundle built by the host. All are static copies with the cells' last outputs. Wired by
// index.js (initExport wires the Export page of the File backstage). Reads the live stage for
// theme colours and cell outputs; pictures for items PowerPoint cannot draw natively (icons,
// diagrams, QR) are rendered here to PNG. Reads D.stageSize, D.cur and D.workspace.
import { base64Of, blobOf } from "./deckblob.js";
import { mediaFor, mediaUrl } from "./deckdoc.js";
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

// The box of a cell's slot as the stage draws it: one cell frame holding the code and, unless the
// output has a box of its own, the output under it; `:show:` picks code, output or both, as live.
function cellBox(slot, output) {
  const box = Object.assign(document.createElement("div"), { className: "cell" });
  box.dataset.show = slot.item.opts.show || "both";
  box.append(slot.querySelector("pre.static"));
  if (output) box.append(output);
  return box;
}

// the static view of slide `s` (number `i`): the stage's DOM with each cell's code and last output
// in its slot
function filledView(a, d, codes, s, i) {
  const v = preview(s, codes, i, d.slides.length);
  const out = (id) => {
    const o = a.outFor(id);
    return o ? o.cloneNode(true) : null;
  };
  for (const slot of /** @type {NodeListOf<any>} */ (v.querySelectorAll("[data-for]"))) {
    const boxed = v.querySelector(`[data-output="${slot.dataset.for}"]`);
    slot.append(cellBox(slot, boxed ? null : out(slot.dataset.for)));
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

// the height a handout sheet adds below the slide for its notes (deck-modes.css .handout-notes)
const HANDOUT_NOTES_PX = 400;

// PDF: in the app, the app draws each page as the screen does into the PDF (host.stills); in a
// browser the pages go in a .deck-print sheet that the host prints alone. With `handout` each
// slide's notes go below it.
async function pdf(a, handout = false) {
  const sheets = [...(await finishedPages(a, handout)).children],
    { w, h } = D.stageSize;
  if (host.stills) {
    await host.stills({
      document: await stillDocument(sheets),
      width: w,
      height: handout ? h + HANDOUT_NOTES_PX : h,
      count: sheets.length,
      form: "pdf",
      name: `${deckName()}${handout ? "-handout" : ""}.pdf`,
    });
    return;
  }
  const sheet = Object.assign(document.createElement("div"), { className: "deck-print" });
  sheet.append(...sheets);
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
// `fontLimit` characters (then the export uses system fonts)
async function styles(fontLimit = FONT_LIMIT) {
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
  return [...rules, ...(size <= fontLimit ? inlined : [])].join("\n");
}

/**
 * The first frame of the video at `url` as a PNG data URI, what its slide shows when it opens,
 * shaped as the stage shapes the video (deck.css): corners rounded by `radius` and edges fading
 * out over `soft`, both in pixels of a 1400 px wide picture as a kernel's pictures count them.
 * The shape is in the picture's own pixels: WebKit's PDF drawing paints a CSS-masked picture
 * black.
 */
const firstFrame = (url, radius, soft) =>
  new Promise((done, failed) => {
    const video = Object.assign(document.createElement("video"), {
      muted: true,
      preload: "auto",
      src: url,
    });
    video.onloadeddata = () => {
      const width = video.videoWidth,
        height = video.videoHeight,
        unit = width / 1400,
        canvas = Object.assign(document.createElement("canvas"), { width, height }),
        paint = /** @type {CanvasRenderingContext2D} */ (canvas.getContext("2d"));
      paint.drawImage(video, 0, 0);
      paint.globalCompositeOperation = "destination-in"; // each fill below keeps what it covers
      for (const [x, y, length] of [
        [width, 0, width],
        [0, height, height],
      ]) {
        const fade = Math.min(0.5, (soft * unit) / length),
          edges = paint.createLinearGradient(0, 0, x, y);
        edges.addColorStop(0, "transparent");
        edges.addColorStop(fade, "#000");
        edges.addColorStop(1 - fade, "#000");
        edges.addColorStop(1, "transparent");
        paint.fillStyle = edges;
        paint.fillRect(0, 0, width, height);
      }
      paint.beginPath();
      paint.roundRect(0, 0, width, height, radius * unit);
      paint.fill();
      done(canvas.toDataURL("image/png"));
    };
    video.onerror = () => failed(new Error(`the video ${url} could not be read`));
  });

// a slot's panel shape token (`radius` or `soft`): the deck's `panel` key, else the template's,
// else the default, as deck.css reads them
const panelToken = (slot, name, fallback) => {
  const style = getComputedStyle(slot),
    value = parseFloat(
      style.getPropertyValue(`--deck-panel-${name}`) || style.getPropertyValue(`--panel-${name}`),
    );
  return Number.isFinite(value) ? value : fallback;
};

// Fill the media slots of `holder` with the file each shows on the stage, a video as its shaped
// first frame; a video that cannot be read leaves its slot empty and is named in a message.
async function stillMedia(holder) {
  for (const slot of /** @type {NodeListOf<HTMLElement>} */ (
    holder.querySelectorAll(".slot[data-media]")
  )) {
    const file = mediaFor(slot.dataset.media || "*");
    if (!file) continue;
    const picture = Object.assign(document.createElement("img"), { alt: file.name });
    if (file.kind === "video")
      picture.src = await firstFrame(
        file.url,
        panelToken(slot, "radius", 22),
        panelToken(slot, "soft", 28),
      ).catch((e) => {
        host.toast(`Export: ${e.message}`, { level: "error" });
        return "";
      });
    else picture.src = file.url;
    if (picture.getAttribute("src")) slot.append(picture);
  }
}

// Draw the code of every QR slot of `holder` that has an address, as presenting shows it; a slot
// without one (a share link while nothing is shared) stays empty, as it is while presenting.
function stillCodes(holder) {
  // the slots carry `qrOpts` (set by slides.js), unknown to the DOM types
  for (const slot of /** @type {NodeListOf<any>} */ (holder.querySelectorAll(".slot[data-qr]"))) {
    const address = qrAddress(slot.qrOpts);
    if (!address) continue;
    const live = Object.assign(document.createElement("div"), { className: "qrlive" });
    slot.append(live);
    live.append(renderFor(address, qrRole(slot.qrOpts), live, slot));
  }
}

/**
 * The pages as they leave the page (PDF, pictures, HTML), in one detached holder: with `handout`
 * each slide has its notes below it. They are built in an off-screen holder in the document,
 * because a diagram is drawn only once its box is attached (rich.js) and a QR code reads the
 * theme it sits in; media slots get the file the stage shows. Then every image, every picture in
 * an SVG (a QR logo) and every inline background (a slide's `background`, the template
 * background) becomes a data: URI, so the pages need no network.
 */
async function finishedPages(a, handout = false) {
  const holder = Object.assign(document.createElement("div"), {
    style: `position:fixed;left:-99999px;top:0;width:${D.stageSize.w}px`,
  });
  // built and attached in one task: the diagrams queued while building find their boxes attached
  holder.append(...(handout ? handoutPages(a) : pages(a)));
  document.body.append(holder);
  try {
    stillCodes(holder);
    await diagramsDrawn();
    await embed.stillsReady();
    await stillMedia(holder);
  } finally {
    holder.remove();
    holder.removeAttribute("style");
  }
  const inlined = new Map(); // one read per address: a template background is on every slide
  const inline = (url) => {
    if (!inlined.has(url))
      inlined.set(
        url,
        dataUri(url).catch(() => url),
      );
    return inlined.get(url);
  };
  for (const img of /** @type {NodeListOf<HTMLImageElement>} */ (
    holder.querySelectorAll("img[src]")
  ))
    if (!img.src.startsWith("data:")) img.src = await inline(img.src);
  for (const image of holder.querySelectorAll("svg image[href]")) {
    const href = image.getAttribute("href") ?? "";
    if (!href.startsWith("data:")) image.setAttribute("href", await inline(href));
  }
  for (const el of /** @type {NodeListOf<HTMLElement>} */ (
    holder.querySelectorAll('[style*="url("]')
  )) {
    let style = el.getAttribute("style") ?? "";
    // a url(#id) names an element of the page (a QR code's gradient), not a file to read
    for (const [, url] of style.matchAll(/url\("([^"]+)"\)/g))
      if (!/^(data:|#)/.test(url)) style = style.replace(url, await inline(url));
    el.setAttribute("style", style);
  }
  return holder;
}

/**
 * The stills document's own script, run in the app's off-screen view (`/api/app/stills`):
 * `skydeStills.ready` once the fonts are in, `skydeStills.show(i)` leaves page i alone at the top
 * left with its layout done and its pictures decoded, ready to be drawn.
 */
function stillsScript() {
  const pages = /** @type {HTMLElement[]} */ ([...document.querySelector(".deck-print").children]);
  const show = async (/** @type {number} */ i) => {
    pages.forEach((page, n) => (page.style.display = n === i ? "" : "none"));
    void document.body.offsetHeight; // lay the page out now: the app draws right after
    // WebKit may drop the decoded pixels of hidden pictures and decode them again, without
    // waiting, once shown; the app draws as soon as show() resolves, so it waits for them here
    const pictures = /** @type {HTMLImageElement[]} */ ([...pages[i].querySelectorAll("img")]);
    await Promise.all(pictures.map((picture) => picture.decode().catch(() => {})));
  };
  window.skydeStills = {
    ready: (async () => {
      await document.fonts.ready;
      await show(0);
    })(),
    show,
  };
}

/**
 * A self-contained document of `pages` (finishedPages) for the app's stills route: the export
 * sheet with every CSS rule of the page (all fonts inlined: the drawing must use the deck's
 * fonts), the root element's theme tokens and look, and stillsScript.
 */
async function stillDocument(pages) {
  const css = await styles(Infinity),
    sheet = Object.assign(document.createElement("div"), { className: "deck-print" }),
    quoted = (v) => v.replaceAll("&", "&amp;").replaceAll('"', "&quot;"),
    root = [...document.documentElement.attributes]
      .map(({ name, value }) => `${name}="${quoted(value)}"`)
      .join(" ");
  sheet.append(...pages);
  return (
    `<!doctype html><html ${root}><head><meta charset="utf-8"><style>${css}\n` +
    `body{display:block;height:auto;margin:0;padding:0;overflow:hidden}</style></head>` +
    `<body>${sheet.outerHTML}<script>(${stillsScript})()</script></body></html>`
  );
}

// the complete self-contained HTML document: the pages, inlined images, CSS, and a tiny script that
// scales each page to its width
async function html(a) {
  const holder = await finishedPages(a),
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
 * One PNG per slide at the deck's picture size (`size:`, see PICTURE), as data URLs. In the app the
 * app draws each page as the screen does (host.stills); in a browser the page draws it through an
 * <svg> foreignObject (`toPng`) with the HTML export's inlined CSS, fonts and images. `slides`
 * (1-based numbers; default every slide) narrows it.
 */
async function slidePictures(a, { slides = null } = {}) {
  const holder = await finishedPages(a),
    [pw, ph] = PICTURE[sizeOf(parse(a.text()).meta)],
    total = holder.children.length,
    chosen = /** @type {HTMLElement[]} */ ([...holder.children])
      .map((page, i) => ({ page, number: i + 1 }))
      .filter(({ number }) => !slides || slides.includes(number));
  if (host.stills) {
    const { w, h } = D.stageSize,
      { pngs } = await host.stills({
        document: await stillDocument(chosen.map(({ page }) => page)),
        width: w,
        height: h,
        count: chosen.length,
        form: "png",
        pixels: [pw, ph],
      });
    return chosen.map(({ number }, i) => ({
      number,
      total,
      png: `data:image/png;base64,${pngs[i]}`,
    }));
  }
  // the stylesheet's :root tokens apply to the wrapper that carries the theme's own tokens
  const css = (await styles()).replaceAll(":root", ".frozen"),
    { w, h } = D.stageSize,
    theme = document.documentElement.style.cssText,
    out = [];
  for (const { page, number } of chosen) {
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
    out.push({ number, total, png });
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
  for (const row of /** @type {NodeListOf<HTMLElement>} */ (
    document.querySelectorAll("[data-export]")
  ))
    row.onclick = () => {
      host.backstage.close(); // the print and picture routes draw the editor's own page
      // the export runs for seconds on a large deck: a moving message says so until it ends, or
      // until its outcome (saved, downloaded, failed) replaces it
      const name = row.closest("li")?.querySelector("b")?.textContent ?? "the deck",
        end = host.busy(`Exporting ${name}…`);
      Promise.resolve()
        .then(formats[row.dataset.export ?? ""])
        .catch((e) => a.toast(`Export failed: ${e.message}`, { level: "error" }))
        .finally(end);
    };
}

/** Draw the Export page (manifest `backstage` "export") in the host's `box`: rows and preview. */
export function drawExportPage(box) {
  adopt(box, "bs-export");
  for (const row of document.querySelectorAll("#bs-formats [data-workspace]"))
    row.hidden = !D.workspace;
  drawPreview(hooks);
}
