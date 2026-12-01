// Side panes: comments, accessibility audit, outline, layouts list, speaker notes. Imported by
// editor.js, find.js and menus.js. Comments live in <deck>.comments.json behind the slides
// service's comments methods (optimistic versioning, one retry on 409); the audit combines
// a11y.js source checks with colours measured on the rendered stage. Module state: cm (comments),
// commentsVersion (their version), layoutNames. Reads D.deckPath.
import { host } from "./host.js";
import { itemId } from "./deck.js";
import { audit, order as readOrder } from "./a11y.js";
import { getTheme } from "./theme.js";
import { order } from "./arrange.js";
import { app, done, keyOf, sel, select, stage, BUILTIN } from "./editcore.js";
import { $, D } from "./deckstate.js";

// --- comments: <deck>.comments.json through /api/comments ({itemId: [{id, text, ts, resolved}]});
// a pin on each commented item in Edit mode, a panel to list, reply, resolve, delete and jump
/** Load the deck's comments and their version from the host (empty when none or on error). */
export async function cmLoad() {
  if (!D.deckPath) return void ((commentMap = {}), (commentsVersion = null)); // no deck is open
  const r = await host.api("comments", { path: D.deckPath }).catch(() => ({}));
  commentMap = r.comments || {};
  commentsVersion = r.version ?? null;
}
// read-modify-write: fresh read, apply `fn` to the comment map, PUT with the version we read. A 409
// (someone else wrote) retries once on fresh data.
async function cmEdit(fn, retry = 1) {
  // a fresh read, the change, a write with the version read; a stale write retries once
  await cmLoad();
  fn(commentMap);
  try {
    const r = await host.api("save_comments", {
      path: D.deckPath,
      comments: commentMap,
      version: commentsVersion ?? "new",
    });
    commentsVersion = r.version ?? commentsVersion;
  } catch (e) {
    if (e.status === 409 && retry) return cmEdit(fn, 0);
  }
  pins();
  cmShow();
}
/**
 * Redraw the comment count pin on every commented item of the stage (dimmed when all are
 * resolved).
 */
export function pins() {
  stage.querySelectorAll(".pin").forEach((p) => p.remove());
  for (const s of stage.querySelectorAll(".slot")) {
    const l = commentMap[keyOf(s)];
    if (l?.length)
      s.append(
        host.ui.h("b", {
          className: "pin" + (l.every((c) => c.resolved) ? " done" : ""),
          textContent: l.length,
          title: "Comments",
        }),
      );
  }
}
/**
 * Redraw the comments panel list: per item a jump button, its comments with Resolve/Delete, and
 * a reply box. Items that no longer exist are listed but disabled.
 */
export function cmShow() {
  const ids = new Set(
      app.deck().slides.flatMap((s) =>
        Object.values(s.regions)
          .flat()
          .filter((i) => i.type !== "md")
          .map(itemId),
      ),
    ),
    jump = (k) => {
      const i = app.deck().slides.findIndex((s) =>
        Object.values(s.regions)
          .flat()
          .some((it) => it.type !== "md" && itemId(it) === k),
      );
      Promise.resolve(app.show(i)).then(() => select(k));
    };
  $("cm-list").replaceChildren(
    ...Object.entries(commentMap)
      .filter(([, l]) => l.length)
      .map(([k, l]) =>
        host.ui.h(
          "div",
          { className: "cmt" },
          host.ui.h("button", {
            type: "button",
            className: "cm-item",
            textContent: ids.has(k) ? k : `${k} (item removed)`,
            disabled: !ids.has(k),
            onclick: () => jump(k),
          }),
          ...l.map((c) =>
            host.ui.h(
              "div",
              { className: "cm" + (c.resolved ? " done" : "") },
              host.ui.h("span", { textContent: c.text }),
              host.ui.h("button", {
                type: "button",
                textContent: c.resolved ? "Reopen" : "Resolve",
                onclick: () =>
                  cmEdit((d) => {
                    d[k].find((x) => x.id === c.id).resolved = !c.resolved;
                  }),
              }),
              host.ui.h("button", {
                type: "button",
                textContent: "Delete",
                onclick: () =>
                  cmEdit((d) => {
                    d[k] = d[k].filter((x) => x.id !== c.id);
                    if (!d[k].length) delete d[k];
                  }),
              }),
            ),
          ),
          host.ui.h("input", {
            className: "cm-reply",
            placeholder: "Reply",
            ariaLabel: "Reply",
            onchange: (e) => e.target.value.trim() && cmAdd(k, e.target.value),
          }),
        ),
      ),
  );
}
/** Add a comment to item `k`. Ids are time + random, so two writers rarely collide. */
export const cmAdd = (k, text) =>
  cmEdit((d) =>
    (d[k] ||= []).push({
      id: "k" + Date.now().toString(36) + Math.floor(Math.random() * 1e4).toString(36),
      text: text.trim(),
      ts: Date.now(),
      resolved: false,
    }),
  );
/**
 * Fill the Comments view (loading fresh comments); with `k` or `focus`, focus the new-comment box
 * for item `k`. Called when the view appears (sidebar.js).
 */
export async function cmOpen(k, focus) {
  await cmLoad();
  pins();
  cmShow();
  if (focus || k) {
    $("cm-new").dataset.k = k || "";
    $("cm-new").focus();
  }
}

// --- outline: the deck's sections and slide titles as a tree

/**
 * Redraw the Outline view: slides grouped under their section (slides before the first section
 * stand alone), each a button that goes to the slide; the current slide is marked. Titles and
 * sections are the parsed deck's own (app.titles).
 */
export function outline() {
  const titles = app.titles(),
    cur = app.cur(),
    row = (i) =>
      host.ui.h(
        "li",
        {},
        host.ui.h("button", {
          type: "button",
          className: "ol-slide",
          textContent: `${i + 1}. ${titles[i] || "Untitled"}`,
          ariaCurrent: i === cur ? "true" : "false",
          onclick: () => app.show(i),
        }),
      ),
    root = host.ui.h("ul");
  let into = root; // the list that new slide rows go to
  titles.forEach((_, i) => {
    const sec = titles.sections.find((s) => s.i === i);
    if (sec) {
      into = host.ui.h("ul");
      root.append(
        host.ui.h("li", { className: "ol-sec" }, host.ui.h("b", { textContent: sec.name }), into),
      );
    }
    into.append(row(i));
  });
  $("outline").replaceChildren(root);
}

// --- accessibility check: images without alt text and low contrast (the page's rendered colours on
// this slide, literal colours elsewhere), reading order of this slide [r, g, b, a] of any CSS
// colour, via a 1x1 canvas (the browser resolves names, rgb(), color-mix); the context is created
// once and cached in `rgbCtx`
/** @type {CanvasRenderingContext2D} */
let rgbCtx;
const rgbOf = (v) => {
  const c = (rgbCtx ||= Object.assign(document.createElement("canvas"), {
    width: 1,
    height: 1,
  }).getContext("2d", {
    willReadFrequently: true,
  }));
  c.clearRect(0, 0, 1, 1);
  c.fillStyle = "#000";
  c.fillStyle = v;
  c.fillRect(0, 0, 1, 1);
  return [...c.getImageData(0, 0, 1, 1).data];
};
// contrast problems of what is actually drawn on this slide (theme colours and CSS included), which
// the source-only audit cannot see. A transparent background is checked against white.
function rendered() {
  const out = [];
  for (const n of stage.querySelectorAll(".slide .block, .slide :is(h1, h2, h3)")) {
    const slot = n.closest(".slot"),
      fg = rgbOf(getComputedStyle(n).color);
    if (!n.textContent.trim() || (!slot && n.closest(".block")) || !fg[3]) continue;
    let bg = [0, 0, 0, 0];
    for (let e = n; e && !bg[3]; e = e.parentElement)
      bg = rgbOf(getComputedStyle(e).backgroundColor);
    const r = bg[3] ? host.ui.colour.ratio(fg, bg) : host.ui.colour.ratio(fg, [255, 255, 255]);
    if (r < host.ui.colour.MIN)
      out.push({
        slide: app.cur(),
        id: slot && keyOf(slot),
        kind: "contrast",
        text:
          `text contrast ${r.toFixed(1)}:1, below ${host.ui.colour.MIN}:1 ` +
          `("${n.textContent.trim().slice(0, 24)}")`,
      });
  }
  return out;
}
/**
 * Fill the Accessibility view: findings (source audit for all slides, rendered contrast for
 * this one) and this slide's reading order. Each entry jumps to its slide and item.
 */
export function a11y() {
  const cur = app.cur(),
    findings = [
      ...audit(app.deck()).filter((f) => f.kind === "alt" || f.slide !== cur),
      ...rendered(),
    ].sort((a, b) => a.slide - b.slide);
  const li = (text, slide, id) => {
    const l = document.createElement("li"),
      b = l.appendChild(
        Object.assign(document.createElement("button"), { type: "button", textContent: text }),
      );
    b.onclick = () => Promise.resolve(app.show(slide)).then(() => select(id ?? null));
    return l;
  };
  $("a11y-list").replaceChildren(
    ...(findings.length
      ? findings.map((f) => li(`Slide ${f.slide + 1}: ${f.text}`, f.slide, f.id))
      : [
          Object.assign(document.createElement("li"), {
            className: "ok",
            textContent: "No problems found",
          }),
        ]),
  );
  $("a11y-order").replaceChildren(
    ...readOrder(app.deck().slides[cur]).map((o) =>
      li(`${o.id} (${o.kind}${o.z ? `, z ${o.z}` : ""})`, cur, o.id),
    ),
  );
}
/**
 * Refresh the layout name lists (the toolbar's layout and new-slide selects) from the built-ins
 * plus the current theme's layouts and aliases.
 */
export function layouts() {
  const t = getTheme(),
    names = [
      ...new Set([
        ...BUILTIN,
        ...(t?.native ? ["docs"] : []),
        ...Object.keys(t?.layouts || {}),
        ...Object.keys(t?.aliases || {}),
      ]),
    ];
  layoutNames = names;
  for (const sel of [$("lay"), $("new")])
    if (sel.dataset.l !== names.join()) {
      sel.dataset.l = names.join();
      sel.replaceChildren(
        ...(sel.id === "new" ? [new Option("New slide", "")] : []),
        ...names.map((l) => new Option(l)),
      );
    }
}

// the notes pane grows with its text up to this share of the window height
const NOTES_MAX_FRACTION = 0.3;
/**
 * Show the current slide's notes in the notes pane (not while the user is typing there) and size
 * the pane to its text.
 */
export function notes() {
  // the notes pane follows the slide
  const n = $("notes-ed");
  if (document.activeElement !== n) n.value = app.deck().slides[app.cur()]?.notes ?? "";
  n.style.height = "0"; // collapse first, or scrollHeight can never shrink
  n.style.height = Math.min(n.scrollHeight, innerHeight * NOTES_MAX_FRACTION) + "px";
}

/**
 * Live bindings: the comment map {itemId: [{id, text, ts, resolved}]} and the available layout
 * names. Read only; changed by this module.
 */
export let commentMap = {},
  layoutNames = [];
let commentsVersion = null; // the comments' server version
