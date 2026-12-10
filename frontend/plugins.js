// The plugin host (docs/PLUGINS.md): loads the manifests of `GET /api/plugins` and each plugin's
// page half, draws what the manifests declare (ribbon tabs with the control kit, pane slots), opens
// a plugin's documents as view tabs (views.js) on the shared document store (docstore.js), and
// gives each plugin its host API object. Every call into a plugin runs inside an error boundary:
// a throw becomes an error card in that plugin's box and the frame and the other plugins go on.
// Plugin styles are loaded wrapped in `@scope ([data-plugin="<id>"])`, and every box handed to a
// plugin carries that attribute. Wired by main.js with `init`; runtime.js hands it bus and service
// events, agent.js its page tools. Contract 1.1 adds the quick-access items, side panels, backstage
// pages, slot controls and second windows a manifest declares, and host calls that delegate to the
// host's own modules (kernel, outputs, toast, store, ui kit). On the wire a plugin's cell id is
// `<plugin id>.<id>`: the host adds the prefix on host.kernel.run and strips it from the events
// host.kernel.on hands the plugin. The host also answers the agents' page tool calls.
import { look, setDocumentAccent } from "./appearance.js";
import * as backstage from "./backstage.js";
import { createBus } from "./busclient.js";
import { codeLines, createCell } from "./cell.js";
import { findInEditor, onInsert, open as openCode } from "./codeedit.js";
import * as colour from "./colour.js";
import { applyAll } from "./control.js";
import * as docstore from "./docstore.js";
import { TARGET, WORKSPACE } from "./files.js";
import { el, h, inField, svgEl } from "./dom.js";
import { gripKey, wireGrip } from "./grip.js";
import { iconNode, iconsLoaded, picker } from "./icons.js";
import * as media from "./media.js";
import { answerPageRequest, api, authorised, fileUrl, isOpen, send, token } from "./net.js";
import { mountItem } from "./outputs.js";
import { floatPanel } from "./popover.js";
import * as search from "./search.js";
import * as sidebar from "./sidebar.js";
import * as sites from "./sites.js";
import { $, KERNEL_DEAD, S, store, windowName } from "./state.js";
import { HOST_TOKENS, hexOf, readTokens, resolveColour, setTokens, tokens } from "./tokens.js";
import { confirm as askTrust } from "./trust.js";
import DOMPurify from "./vendor/dompurify.js";
import { compile, keysOf } from "./when.js";
import * as views from "./views.js";
import * as workspace from "./workspace.js";

/**
 * A loaded plugin: its manifest, its page half's start() result (`half`, null until started),
 * the error that stopped it (`failed`), the box of its newest view (`box`, where errors outside
 * a mount are shown), its home view's tab (`homeTab`, if it has one), its ribbon controls and its
 * pane slots.
 * @typedef {{manifest: any, half: any, failed: Error | null, box: HTMLElement | null,
 *   homeTab?: any,
 *   controls: any[], panes: any[], quick: any[], slots: any[], places: any[],
 *   handlers: Map<string, (params: any) => any>, commandWhen: Map<string, (get: any) => boolean>,
 *   listeners: Map<string, Set<(ev: any) => void>>, kernelListeners: Set<(ev: any) => void>,
 *   kernelSettings: any, inserts: ((code: string) => void)[], runAlls: (() => void)[],
 *   clearAlls: (() => void)[]}}
 *   Record
 */

/** @type {Map<string, Record>} */
const plugins = new Map();
const tabs = new Map(); // docstore.keyOf(root, path) of a document -> its view tab
const documentOf = new WeakMap(); // view tab -> its document
/** Cells plugins mounted with `host.outputs.mount`, by full id; runtime.js routes outputs here. */
export const mounted = new Map();
const calls = new Map(); // id -> {resolve, reject, plugin, method, params}, not answered yet
let nextCall = 0;
// hooks from main.js: {confirm, toast, busy, kernel: {...}} (init names them); the host API's
// kernel, confirm, toast and busy delegate to them, so the plugin host imports no module that
// dispatches events back to it
let app;
const bus = createBus(send, (fn) => requestAnimationFrame(fn));

const pageUrl = (id, file) => `/plugins/${id}/page/${file}`;
const get = (key) => views.context.get(key);

/** Plugin id -> (topic -> the newest event addressed to it that arrived before it started). */
const held = new Map();
/** The newest kernel "pending" event that arrived before every plugin had started, else null. */
let heldPending = null;

/** The plugin whose view is in front, or null (a code tab, or no view yet). */
const front = () => plugins.get((get("view") ?? "").split(".")[0]) ?? null;
/** The plugin whose view was last in front: a code tab stands over it; its Insert goes there. */
let lastFront = null;
/** The plugin that offers Run all (`host.kernel.onRunAll`) and was the last of them in front. */
let lastOffering = null;

/**
 * Follow the view in front to the plugin that Run all goes to, and tell the context
 * (`kernel.runAll`: true while some plugin can take it).
 */
function syncRunAll() {
  const shown = front();
  if (shown?.runAlls.length) lastOffering = shown;
  if (!lastOffering?.runAlls.length)
    lastOffering = [...plugins.values()].find((r) => r.runAlls.length) ?? null;
  views.context.set("kernel.runAll", lastOffering !== null);
}

/** Run all in the plugin that offered it last in front; false when none can take it. */
export function runAll() {
  const take = lastOffering?.runAlls.at(-1);
  take?.();
  return !!take;
}

/**
 * Restart the kernel (the user may refuse: nothing runs then) and run Run all once it is ready
 * again: the kernel leaves its ready state, and the next ready `state` event starts the run.
 */
export function restartAndRunAll() {
  app.kernel.restart().then((agreed) => {
    if (!agreed) return;
    let down = false;
    const stop = app.kernel.on((ev) => {
      if (ev.ev !== "state") return;
      if (!app.kernel.ready()) down = true;
      else if (down) {
        stop();
        runAll();
      }
    });
  });
}

/** Clear all outputs in the plugin that Run all goes to (its newest `onClearAll` taker). */
export function clearAll() {
  lastOffering?.clearAlls.at(-1)?.();
}

/** Hand the kernel the settings of the view in front (none: the host's); resend plot theming. */
function applyKernelSettings() {
  app.kernel.document(front()?.kernelSettings ?? null);
  app.kernel.refreshPlots();
}

/** Resolves when every plugin has been loaded (or has failed to), so `claims` can be asked. */
export let ready = Promise.resolve();

// --- the error boundary

/** Replace the content of `box` by the card that says plugin `record` stopped, and why. */
function showCard(record, box, error) {
  console.error(`plugin ${record.manifest.id}:`, error);
  if (!box)
    return app.toast(`Plugin ${record.manifest.name}: ${error.message}`, { level: "error" });
  const card = el("div", "plugin-error");
  card.setAttribute("role", "alert");
  card.append(
    el("strong", "", `Plugin ${record.manifest.name} stopped`),
    el("p", "", error.message),
  );
  box.replaceChildren(card);
}

/**
 * Run `fn` for plugin `record`; a throw (or a rejection) is shown as a card in `box`. Returns
 * what `fn` returns, or undefined after a failure.
 */
function guard(record, box, fn) {
  try {
    const result = fn();
    result?.catch?.((e) => showCard(record, box, e));
    return result;
  } catch (e) {
    showCard(record, box, e);
  }
}

// --- the ribbon control kit

/** A ribbon button: `label` (with an optional Lucide `icon` name) that calls `run` when pressed. */
export function button(label, run, icon) {
  const b = Object.assign(el("button", "", label), { type: "button", onclick: run });
  if (icon) {
    b.dataset.icon = icon; // the ribbon's own rule sizes a button's icon by this attribute
    b.prepend(iconNode({ name: icon }));
  }
  return b;
}

/** A ribbon toggle: a button that shows its value as `aria-pressed`; `run` flips the value. */
export function toggle(label, run, icon) {
  const b = button(label, run, icon);
  b.setAttribute("aria-pressed", "false");
  return b;
}

// --- what a manifest declares

/** Compile a condition of plugin `id`; a malformed one refuses the plugin by name. */
function condition(id, source, fallback) {
  if (source === undefined) return () => fallback;
  try {
    return compile(source);
  } catch (e) {
    throw new Error(`plugin ${id}: ${e.message}`, { cause: e });
  }
}

/** The condition "one of plugin `m`'s views is active", for a ribbon tab with no `when`. */
const ownViews = (m) => (m.views ?? []).map((v) => `view == '${m.id}.${v.id}'`).join(" || ");

/**
 * The control of `command`: a button, or a toggle for kind "toggle", with the command's `title` as
 * its tooltip and its `haspopup` as `aria-haspopup`; pressing it runs the command with the control,
 * so a menu can anchor on it.
 */
function commandControl(record, command, kind) {
  const run = () => runCommand(record, command.id, widget),
    widget = (kind === "toggle" ? toggle : button)(command.label, run, command.icon);
  widget.dataset.command = command.id;
  if (command.title) widget.title = command.title;
  if (command.haspopup) widget.setAttribute("aria-haspopup", command.haspopup);
  return widget;
}

/**
 * Add ribbon tab `tab` of plugin `id`, shown while `when` holds; answers its (hidden) panel. It
 * goes before the host tab its `before` names (Code when none). A contextual tab, one whose `when`
 * reads the selection kind, goes at the far right after the host's tabs, as it comes and goes with
 * the selection.
 */
function drawTab(id, tab, when) {
  const label = tab.tab,
    slug = `${id}-${label.toLowerCase().replace(/\W+/g, "-")}`,
    head = Object.assign(el("button", "", label), { id: `tab-${slug}`, type: "button" });
  head.setAttribute("role", "tab");
  Object.assign(head.dataset, { tab: slug, when });
  head.hidden = true;
  if (keysOf(when).has("selection.kind")) $("tab-view").parentElement.append(head);
  else $(`tab-${tab.before ?? "code"}`).before(head);
  const panel = el("div", "", "", $("rgroups"));
  panel.setAttribute("role", "tabpanel");
  panel.setAttribute("aria-labelledby", head.id);
  Object.assign(panel.dataset, { panel: slug });
  panel.hidden = true;
  return panel;
}

/**
 * Draw the ribbon tabs of `record`: its own tabs, and the groups it adds to a host tab (`into`).
 * A tab, and a group with a `when`, carry their condition as `data-when`: ribbon.js shows each
 * while it holds. A group joining a host tab is shown under its tab's condition too.
 */
function drawRibbon(record) {
  const m = record.manifest,
    commands = new Map((m.commands ?? []).map((c) => [c.id, c]));
  for (const c of commands.values()) record.commandWhen.set(c.id, condition(m.id, c.when, true));
  for (const tab of m.ribbon ?? []) {
    const when = tab.when ?? ownViews(m);
    condition(m.id, when, true); // refuse a malformed one now, not at the first context change
    const panel = tab.into
      ? document.querySelector(`#rgroups [data-panel="${tab.into}"]`)
      : drawTab(m.id, tab, when);
    for (const group of tab.groups) {
      const box = el("div", "rb-group", "", panel),
        shownWhen = [tab.into && when, group.when].filter(Boolean);
      box.setAttribute("role", "group");
      box.setAttribute("aria-label", group.label);
      if (shownWhen.length) {
        box.dataset.when = shownWhen.map((source) => `(${source})`).join(" && ");
        condition(m.id, box.dataset.when, true);
      }
      for (const control of group.controls) {
        if (control.kind === "slot") {
          const slot = el("span", "rb-slot", "", box);
          slot.dataset.plugin = m.id;
          record.slots.push({ id: control.slot, box: slot });
          continue;
        }
        const command = commands.get(control.command),
          widget = commandControl(record, command, control.kind);
        box.append(widget);
        record.controls.push({
          widget,
          command: command.id,
          enabled: condition(m.id, control.enable, true),
          value: control.value === undefined ? null : condition(m.id, control.value, false),
        });
      }
    }
  }
}

/** Draw the pane slots of `record`: one section each, in the dock, shown while `when` holds. */
function drawPanes(record) {
  const m = record.manifest;
  for (const pane of m.panes ?? []) {
    const section = el("section", "plugin-pane", "", $("pane-dock"));
    el("h2", "", pane.label, section);
    const body = el("div", "plugin-view", "", section);
    section.hidden = true;
    section.dataset.pane = `${m.id}.${pane.id}`;
    body.dataset.plugin = m.id;
    record.panes.push({ id: pane.id, section, body, when: condition(m.id, pane.when, true) });
  }
}

/** The strip item the next quick-access item of any plugin goes after (Save, Undo, Redo first). */
let lastQuick;

/** Draw the quick-access items of `record` after Redo: a command button or a slot to draw into. */
function drawQuickAccess(record) {
  const m = record.manifest,
    commands = new Map((m.commands ?? []).map((c) => [c.id, c]));
  lastQuick ??= $("redo-btn");
  for (const item of m.quickAccess ?? []) {
    let widget, when;
    if (item.slot) {
      widget = el("span", "plugin-slot");
      widget.dataset.plugin = m.id;
      record.slots.push({ id: item.slot, box: widget });
      when = condition(m.id, item.when, true);
    } else {
      const command = commands.get(item.command);
      widget = commandControl(record, command, "button");
      when = condition(m.id, item.when ?? command.when, true);
    }
    lastQuick.after(widget);
    lastQuick = widget;
    record.quick.push({ widget, when });
  }
}

/** Add the side panels and backstage pages of `record`; each is drawn when it is shown. */
function drawPlaces(record) {
  const m = record.manifest;
  for (const panel of m.panels ?? []) {
    const name = `${m.id}.${panel.id}`;
    record.places.push({
      name,
      event: "skyde-view",
      box: sidebar.addPanel({
        name,
        label: panel.label,
        icon: panel.icon,
        isDefault: panel.default === true,
      }),
      draw: (box) => record.half.panels[panel.id](box),
    });
  }
  for (const page of m.backstage ?? []) {
    const name = `${m.id}.${page.id}`;
    record.places.push({
      name,
      event: "skyde-backstage-page",
      box: backstage.addPage({
        name,
        label: page.label,
        plugin: m.id,
        isDefault: page.default === true,
      }),
      draw: (box) => record.half.backstage[page.id](box),
    });
  }
  for (const place of record.places) place.box.dataset.plugin = m.id;
}

/** Draw `place` of `record` into its box; a page half that failed to start shows its card. */
const drawPlace = (record, place) =>
  guard(record, place.box, () => {
    if (!record.half) throw record.failed;
    return place.draw(place.box);
  });

/** Draw the side panel or backstage page `name` (of kind `event`) that has just been shown. */
function drawShown(event, name) {
  for (const record of plugins.values())
    for (const place of record.places)
      // a place shown before its page half started is drawn when the half starts (drawShowing)
      if (place.event === event && place.name === name && (record.half || record.failed))
        drawPlace(record, place);
}

/** Draw the side panels of `record` that were already showing when its page half started. */
function drawShowing(record) {
  for (const place of record.places)
    if (place.event === "skyde-view" && sidebar.viewOpen(place.name)) drawPlace(record, place);
}
document.addEventListener("skyde-view", ({ detail }) => drawShown("skyde-view", detail.name));
document.addEventListener("skyde-backstage-page", ({ detail }) =>
  drawShown("skyde-backstage-page", detail),
);

/** Draw every slot of `record` once its page half has started. */
function drawSlots(record) {
  for (const { id, box } of record.slots)
    guard(record, box, () => {
      const draw = record.half.slots?.[id];
      if (!draw) throw new Error(`the page half has no slot ${id}`);
      return draw(box);
    });
}

/** Show or hide each control and pane by its condition over the context. */
function syncChrome() {
  for (const record of plugins.values()) {
    for (const item of record.quick) item.widget.hidden = !item.when(get);
    for (const c of record.controls) {
      c.widget.hidden = !record.commandWhen.get(c.command)(get);
      c.widget.disabled = !c.enabled(get);
      if (c.value) c.widget.setAttribute("aria-pressed", String(c.value(get)));
    }
    for (const pane of record.panes) {
      const show = !record.failed && pane.when(get);
      pane.section.hidden = !show;
      if (show) guard(record, pane.body, () => record.half.panes[pane.id](pane.body));
    }
  }
  $("pane-dock").hidden = !$("pane-dock").querySelector("section:not([hidden])");
}

/** Run command `id` of `record` with `control`, the ribbon or strip control that was pressed. */
function runCommand(record, id, control) {
  guard(record, record.box, () => {
    const run = record.half?.commands?.[id];
    if (!run) throw new Error(`the page half has no command ${id}`);
    return run(control);
  });
}

// --- the host API of one plugin

/** Send (or send again) the service call `call`; a refused send ends it. */
function sendCall(call) {
  const { reject, plugin, method, params } = calls.get(call);
  if (!send({ op: "service_call", id: call, method: `${plugin}/${method}`, params })) {
    calls.delete(call);
    reject(new Error("the host is not connected"));
  }
}

/**
 * The host refused service call `call` until the user trusts the plugin's service (it would run
 * on the connected machine): ask, remember the answer on the host and send the call again.
 */
async function trustThenRetry(call, u) {
  const { reject } = calls.get(call);
  const yes = await askTrust({
    title: `Trust plugin ${u.name}?`,
    lead: `Plugin ${u.name} ${u.version} wants to run its service on the connected host: `,
    command: u.command,
  });
  if (!yes) {
    calls.delete(call);
    return reject(new Error(`plugin ${u.plugin}: not trusted, nothing was run on the host`));
  }
  const answer = await api("/api/plugins/trust", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ plugin: u.plugin }),
  });
  if (answer.ok) return sendCall(call);
  calls.delete(call);
  reject(new Error(await answer.text()));
}

/** How long a still waits for a view's service calls and first bus values, in ms. */
const SETTLE_BOUND_MS = 2000;

/** Answer service call `method` of plugin `id` with `params`. */
const callService = (id, method, params) =>
  new Promise((resolve, reject) => {
    const call = ++nextCall;
    calls.set(call, { resolve, reject, plugin: id, method, params });
    sendCall(call);
  });

/**
 * The work of one mounted view: `ctx.service` and `ctx.bus` are the plugin's own, and each call
 * not answered yet and each subscription waiting for its first value is counted in `busy`, so
 * `settled()` waits for this view only, not for the plugin's other views.
 */
function mountScope(record) {
  const id = record.manifest.id,
    busy = new Set();
  const counted = (promise) => {
    const token = {};
    busy.add(token);
    return promise.finally(() => busy.delete(token));
  };
  return {
    service: { call: (method, params = {}) => counted(callService(id, method, params)) },
    bus: {
      declare: (topic, type) => bus.declare(id, topic, type),
      publish: (topic, value) => bus.publish(id, topic, value),
      subscribe(topic, mode, fn) {
        const token = {}; // waiting for its first value until fn has run once
        busy.add(token);
        const off = bus.subscribe(topic, mode, (message) => {
          guard(record, record.box, () => fn(message));
          busy.delete(token);
        });
        return () => (busy.delete(token), off());
      },
    },
    /** Resolves when the view waits for no service answer or first bus value (or at the bound). */
    async settled() {
      const end = performance.now() + SETTLE_BOUND_MS;
      while (busy.size && performance.now() < end)
        await new Promise((done) => setTimeout(done, 20));
    },
  };
}

/** The message of a refused call's body: `{error}` from a plugin's service, else the text. */
function refusalOf(text) {
  try {
    return JSON.parse(text).error ?? text;
  } catch {
    return text;
  }
}

/**
 * The host's UI kit: the DOM builders, colour maths, icons, floating panels, grips and the trust
 * question (`trust({title, lead, command})` resolves true for Trust) and the HTML sanitiser
 * (`sanitize(html, opts)`: DOMPurify's, with its options).
 */
const ui = Object.freeze({
  el,
  h,
  svgEl,
  colour,
  icon: iconNode,
  iconsLoaded,
  picker,
  floatPanel,
  wireGrip,
  gripKey,
  inField,
  trust: askTrust,
  sanitize: (html, opts) => DOMPurify.sanitize(html, opts),
});

/**
 * The host's context keys a plugin may set: `presenting`, true while the plugin's fullscreen view
 * presents (the host keeps a dropped connection retrying then).
 */
const PLUGIN_HOST_KEYS = new Set(["presenting"]);

/**
 * Plugin `record`'s search `find` inside its error boundary, the `show` of each hit too: a throw
 * becomes the plugin's error card and no hits.
 */
const guardedFind = (record, find) => (query, matchCase) =>
  (guard(record, record.box, () => find(query, matchCase)) ?? []).map((group) => ({
    ...group,
    hits: group.hits.map((hit) => ({
      ...hit,
      show: () => guard(record, record.box, hit.show),
    })),
  }));

/** Count of plugin cells and runs, so ids that plugins choose never meet. */
let nextRun = 0;

/** Send `interrupt` for the kernel of `lang` (default: Python). */
const interrupt = (lang) =>
  send({ op: "interrupt", ...(lang && lang !== "python" ? { lang } : {}) });

/**
 * The listener of host.kernel.on(event, fn) for plugin `id`: only this plugin's cells' events, with
 * the `<plugin id>.` prefix stripped from `cell` (and from the `cells` of "pending").
 */
function ownEvents(id, event, fn) {
  const own = `${id}.`,
    bare = (cell) => cell.slice(own.length);
  return (ev) => {
    if (ev.ev !== event) return;
    if (ev.ev === "pending")
      return fn({ ...ev, cells: ev.cells.filter((c) => c.startsWith(own)).map(bare) });
    if (!("cell" in ev)) return fn(ev);
    if (ev.cell?.startsWith(own)) fn({ ...ev, cell: bare(ev.cell) });
  };
}

/** The URL of plugin `id`'s second window `windowId` with `params`. */
const windowUrl = (id, windowId, params) =>
  `${location.pathname}?token=${encodeURIComponent(token)}&window=${id}.${windowId}` +
  `&params=${encodeURIComponent(JSON.stringify(params ?? null))}`;

function hostFor(record) {
  const id = record.manifest.id,
    scoped = (key) => `plugin.${id}.${key}`,
    wrap =
      (fn) =>
      (...args) =>
        guard(record, record.box, () => fn(...args));
  return {
    documents: {
      /**
       * The shared document of the workspace file `path`, a file of this plugin's kinds, read with
       * `codec` (default: the kind's codec of the page half's `files`); `options` as docstore.open
       * takes them.
       */
      open: (path, codec, options) => openDoc(record, { root: WORKSPACE, path }, codec, options),
      /**
       * A document with no file yet (`untitled` true), of this plugin's file `kind`, starting
       * from `text`, read with `codec` (default: the kind's codec). Its first save is the
       * plugin's: write it with `host.workspace.open(path, {text})`, then open that file.
       */
      untitled(kind, text, codec) {
        if (!codec && !record.half) throw record.failed;
        return docstore.untitled(codec ?? record.half.files[kind], text);
      },
      /** Write the new workspace file `path` with `text`; rejects (`conflict`) when it exists. */
      create: (path, text) => docstore.create({ root: WORKSPACE, path }, text),
      /**
       * The id of the plugin whose file kind claims `path` when the Explorer opens it, or null (a
       * code file, as is a file of a kind with `claim: "explicit"`).
       */
      claimedBy: (path) => claimedBy(path)?.manifest.id ?? null,
      /** The kind of `path` among this plugin's manifest `files`, or null. */
      kindOf: (path) => kindOf(record, path)?.kind ?? null,
      active: () => {
        const doc = documentOf.get(views.active());
        return doc &&
          tabs.get(docstore.keyOf(doc.root, doc.path)) === views.active() &&
          claimedBy(doc.path, record) === record
          ? doc
          : null;
      },
    },
    selection: {
      set(kind, ids = []) {
        views.context.set("selection.kind", kind);
        views.context.set("selection.ids", ids);
      },
    },
    context: {
      get,
      /** Set `key`: one under `<plugin id>.`, or a host key a plugin may set (PLUGIN_HOST_KEYS). */
      set(key, value) {
        if (!key.startsWith(`${id}.`) && !PLUGIN_HOST_KEYS.has(key))
          throw new Error(
            `plugin ${id} may set only context keys under "${id}." and ${[...PLUGIN_HOST_KEYS]}`,
          );
        views.context.set(key, value);
      },
      /** `fn(key)` after each change of a context key, any plugin's or the host's. */
      on: (fn) => views.context.on(wrap(fn)),
    },
    bus: {
      declare: (topic, type) => bus.declare(id, topic, type),
      publish: (topic, value) => bus.publish(id, topic, value),
      subscribe: (topic, mode, fn) => bus.subscribe(topic, mode, wrap(fn)),
    },
    service: { call: (method, params = {}) => callService(id, method, params) },
    theme: {
      /** `event` is "change": the appearance or the token set in force changed. */
      on(event, fn) {
        const listener = wrap(fn);
        document.addEventListener("skyde-appearance", listener);
        document.addEventListener("skyde-tokens", listener);
        return () => {
          document.removeEventListener("skyde-appearance", listener);
          document.removeEventListener("skyde-tokens", listener);
        };
      },
      /** This plugin's token set, in force while one of its views is active (null: none). */
      set: (set) => setTokens(id, set),
      /** The token set in force, by token name. */
      tokens,
      /** The names of the tokens the host's renderers read. */
      names: Object.freeze([...HOST_TOKENS]),
      /** The tokens `names` as element `el` computes them (tokens.js readTokens). */
      read: readTokens,
      /** CSS colour `css` (a var(), color-mix, a name) as #rrggbb, resolved at `el` (or body). */
      resolve: (css, el) => hexOf(resolveColour(css, el)),
      /** The look in force: {theme, mode, material, accent, seed, dark}. */
      look,
      /** The active document's accent (#rrggbb; null: none), over the user's accent and seed. */
      accent: setDocumentAccent,
    },
    ui,
    /** The host's message bar; `{level: "error"}` keeps a failure up until the user closes it. */
    toast: (text, options) => app.toast(text, options),
    busy: (text) => app.busy(text),
    /** Ask the user `text` (the host's one confirmation); run `run` on yes. */
    confirm: (text, run) => app.confirm(text, wrap(run)),
    events: {
      /** `fn(ev)` for each host event addressed to this plugin (`to: <id>`); answers off. */
      on(event, fn) {
        const listeners =
            record.listeners.get(event) ?? record.listeners.set(event, new Set()).get(event),
          listener = wrap(fn);
        listeners.add(listener);
        return () => listeners.delete(listener);
      },
    },
    editor: {
      find: findInEditor,
      /**
       * `fn(code)` takes the code editor's Insert action while this plugin's view is the one the
       * code tab stands over (the plugin view last in front) and `fn` its newest taker; -> off.
       */
      onInsert(fn) {
        const taker = wrap(fn);
        record.inserts.push(taker);
        return () => {
          const at = record.inserts.indexOf(taker);
          if (at >= 0) record.inserts.splice(at, 1);
        };
      },
    },
    search: {
      /**
       * This plugin's own search in the Search view, under `label`: `find(query, matchCase)`
       * answers `[{title, hits: [{snippet, show()}]}]`; a click on a hit runs its `show`.
       */
      source: (label, find) => search.source(id, label, guardedFind(record, find)),
    },
    store: {
      get: (key) => store.get(scoped(key)),
      set: (key, value) => store.set(scoped(key), value),
      remove: (key) => store.remove(scoped(key)),
    },
    kernel: {
      /** True while the page's connection to the host is open. */
      open: isOpen,
      ready: () => app.kernel.ready(),
      /**
       * The connection and kernel state the page holds: {conn, kernel, ...}, and `media`, true once
       * the host told the page of its media folder.
       */
      state: () => ({ ...S.state, media: media.reachable() }),
      /** The host's words for a stopped kernel (locked Run buttons, refused runs). */
      deadMessage: KERNEL_DEAD,
      /** The [status word, dot colour key] the host shows for state `s` (the pill's look). */
      look: (s) => app.kernel.look(s),
      /**
       * Run `code` as cell `opts.id` (default: a fresh one) of this plugin, with `opts.timeout`
       * (seconds) and `opts.lang`; answers the done status, rejects naming why nothing ran.
       */
      run: (code, opts = {}) => app.kernel.run(`${id}.${opts.id ?? `run${++nextRun}`}`, code, opts),
      /** Interrupt the kernel of `lang` (default: Python), as the sheet's Interrupt does. */
      interrupt,
      /**
       * `fn()` takes the Kernel view's Run all while this plugin is the one offering it that was
       * last in front, and `fn` is its newest taker; -> off. The view's button is off when no
       * plugin offers it.
       */
      onRunAll(fn) {
        const taker = wrap(fn);
        record.runAlls.push(taker);
        syncRunAll();
        return () => {
          const at = record.runAlls.indexOf(taker);
          if (at >= 0) record.runAlls.splice(at, 1);
          syncRunAll();
        };
      },
      /**
       * `fn()` takes the Kernel view's Clear all outputs while this plugin is the one that Run all
       * goes to, and `fn` is its newest taker; -> off.
       */
      onClearAll(fn) {
        const taker = wrap(fn);
        record.clearAlls.push(taker);
        return () => {
          const at = record.clearAlls.indexOf(taker);
          if (at >= 0) record.clearAlls.splice(at, 1);
        };
      },
      /** Set the kernel variable `name` to `value` (a control's change). */
      setVar: (name, value) => send({ op: "set_var", name, value }),
      /** Ask, then restart the kernel (memory is lost); resolves true on a yes. */
      restart: () => app.kernel.restart(),
      /** Restart as above; once the kernel is ready again, the offering plugin's Run all runs. */
      restartAndRunAll,
      /** Connect with the connection sheet's choices; false (the sheet says why) when not sent. */
      connect: () => app.kernel.connect(),
      /** Open or close the connection sheet. */
      sheet: (open) => app.kernel.sheet(open),
      /**
       * What this plugin's views ask of the kernel while one of them is in front: `envFile()` the
       * env file a connect loads, `plotRatio()` its figures' pixel ratio (null: no plot theming).
       * A tab switch applies the settings of the view in front.
       */
      document(hooks) {
        record.kernelSettings = hooks;
        if (front() === record) applyKernelSettings();
      },
      /** Send the plot theming again (the pixel ratio changed), while a view of it is in front. */
      refreshPlots: () => front() === record && app.kernel.refreshPlots(),
      /**
       * `event` is "state" (every state the page adopts), "output", "done", "metrics" or "pending"
       * (`cells`: the ids the host still runs after a connect); `fn` gets the event, with this
       * plugin's bare cell ids and no other plugin's cells. A new "metrics" listener first gets the
       * newest metrics the page holds, as a late reader would; a "pending" that arrived before the
       * plugin started is handed to the listeners it registered while starting.
       */
      on(event, fn) {
        const listener = wrap(ownEvents(id, event, fn));
        record.kernelListeners.add(listener);
        if (event === "metrics" && S.lastMetrics) listener(S.lastMetrics);
        const off = app.kernel.on(listener);
        return () => {
          record.kernelListeners.delete(listener);
          off();
        };
      },
    },
    outputs: {
      /**
       * Empty every media item and ignore the media files the host lists now (the files stay on the
       * host; only a newer one shows again). With a number, "pending" or null it applies a kept
       * cut-off instead (media.js `clear`).
       * @param {number | "pending" | null} [through]
       */
      clearMedia: (through) => media.clear(through),
      /** The cut-off to keep with the deck: a seconds mtime, "pending", or null (media.js). */
      mediaClearedThrough: () => media.clearedThrough(),
      /**
       * The file a media item of `glob` shows (`saved`: the files its owner kept), as
       * `{kind: "image" | "video", name, url}`, or null: for a copy of a slide that draws it
       * itself.
       * @param {string} glob
       * @param {object[]} [saved]
       */
      mediaShown: (glob, saved) => media.shown(glob, saved),
      /**
       * Show `item` in `box`: the cell `{id, code?, lang?}` (no `kind`, or "cell": editor, Run
       * button, outputs; its Run button runs it on the kernel; answers the cell), else the host
       * renderer of `item.kind` (outputs.js: a "media" item answers `{file()}`, the file it shows);
       * `onControl({name, value, runs})` takes a control's change.
       * @param {HTMLElement} box
       * @param {any} item
       * @param {{onControl?: (change: object) => void}} [opts]
       */
      mount(box, item, { onControl } = {}) {
        if ((item.kind ?? "cell") !== "cell")
          return mountItem(box, item, { onControl: onControl && wrap(onControl) });
        const { id: cellId, code = "", lang } = item;
        const key = `${id}.${cellId}`,
          cell = createCell({
            id: key,
            lang,
            onRun: (c) => {
              app.kernel
                .run(key, c.code, { lang })
                .catch((e) => app.toast(e.message, { level: "error" }));
              c.start();
            },
            onStop: () => interrupt(lang),
          });
        cell.code = code;
        mounted.set(key, cell);
        box.append(cell.el);
        return cell;
      },
      /**
       * A cell `{id, lang}` this plugin drives itself (editor, Run button, outputs; not placed):
       * `onRun(cell, advance)` and `onStop(cell)` take its buttons and keys, and the plugin hands
       * it its run's events from host.kernel.on.
       */
      cell: ({ id: cellId, lang, onRun, onStop }) =>
        createCell({ id: cellId, lang, onRun: wrap(onRun), onStop: wrap(onStop) }),
      /** Hand each control under `root` with its current value to `set(name, value)`, once each. */
      applyControls: applyAll,
      /**
       * `code` coloured as a cell of `lang` shows it, for a static copy of a cell: one <span> per
       * line, newline kept, to put in a <pre>.
       */
      codeLines,
    },
    files: {
      /** The URL that shows workspace file `path` (an image or video) in this page. */
      url: (path) => fileUrl(path.split("/").map(encodeURIComponent).join("/")),
      // Finder exists in the app window only; a browser tab has no `pick`, so a page offers its
      // Browse… only where it can open
      ...(backstage.fileInMenuBar && {
        /**
         * The path the user chooses in a Finder panel: `kind` "file", "folder" or "save" (where a
         * new file goes, `name` its suggested file name), `title` the panel's message,
         * `extensions` the file names it enables; "" when cancelled.
         */
        pick: (request) => workspace.pick(request),
      }),
    },
    panels: {
      /** Show this plugin's side panel `panel` (a manifest `panels` id), expanding the side bar. */
      open(panel) {
        if (!record.manifest.panels?.some((p) => p.id === panel))
          throw new Error(`plugin ${id} declares no panel ${panel}`);
        sidebar.openView(`${id}.${panel}`);
      },
      /** True while this plugin's side panel `panel` shows: chosen, and the panel not collapsed. */
      shown: (panel) => sidebar.viewOpen(`${id}.${panel}`),
    },
    backstage: {
      /** Show this plugin's backstage page `page` (a manifest `backstage` id). */
      open(page) {
        if (!record.manifest.backstage?.some((b) => b.id === page))
          throw new Error(`plugin ${id} declares no backstage page ${page}`);
        backstage.openBackstage(`${id}.${page}`);
      },
      /** Close the backstage; false when it was not open. */
      close: () => backstage.closeBackstage(),
    },
    web: {
      /**
       * Show `site` through the host's web proxy with `script` added; `{origin, token}`. A site
       * on a private network the user has not allowed rejects with `privateSite: {host, address}`.
       */
      open: sites.open,
      /** Remember that the user allowed the site host `name` on their private network. */
      async allowPrivate(name) {
        const reply = await api("/api/private-sites", {
          method: "POST",
          headers: { "content-type": "application/json" },
          body: JSON.stringify({ host: name }),
        });
        if (!reply.ok) throw new Error(await reply.text());
      },
    },
    pageRequests: {
      /** Answer the host's page requests of `kind`: `fn(params)` returns the result. */
      handle(kind, fn) {
        record.handlers.set(kind, fn);
        return () => record.handlers.delete(kind);
      },
    },
    /**
     * The plugin's service over its generic route: a JSON result, else the body as a Blob; with
     * `raw`, the reply itself, its body unread (a file whose type may be JSON). A refusal rejects
     * with the service's `error` message (else the body) and the reply's `status`.
     */
    api: async (method, params = {}, { raw = false } = {}) => {
      const reply = await api(`/plugins/${id}/api/${method}`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify(params),
      });
      if (!reply.ok)
        throw Object.assign(new Error(refusalOf(await reply.text())), { status: reply.status });
      if (raw) return reply;
      return reply.headers.get("content-type")?.includes("json") ? reply.json() : reply.blob();
    },
    windows: {
      /** Open the manifest's window `windowId` with `params` (the view's `ctx.params`). */
      open(windowId, params) {
        if (!record.manifest.windows?.some((w) => w.id === windowId))
          throw new Error(`plugin ${id} declares no window ${windowId}`);
        return window.open(
          windowUrl(id, windowId, params),
          `skyde-${id}-${windowId}`,
          "popup,width=1280,height=720",
        );
      },
    },
    views: {
      /**
       * Open `path` as a view tab of the plugin that claims it (this plugin's kinds with
       * `claim: "explicit"` included), or show its open tab.
       */
      open: (path) => open({ root: WORKSPACE, path }, record),
      /** Mount view `spec.view` of plugin `spec.plugin` into `box`, embedded (`mountEmbedded`). */
      embed: (spec, box, changed) => mountEmbedded(spec, box, changed),
      /** Bring this plugin's home view to the front (its tab is activated). */
      show() {
        if (!record.homeTab) throw new Error(`plugin ${id}: it has no home view`);
        views.activate(record.homeTab);
      },
      /**
       * Let this plugin's active view fill the window (`on`), or give the chrome back; `onLeave`
       * is called when the user takes the app window out of full screen meanwhile. Answers
       * whether the window does the full screen (the app window) rather than the page.
       */
      fullscreen(on, onLeave) {
        if (on && !get("view")?.startsWith(`${id}.`))
          throw new Error(`plugin ${id}: none of its views is active`);
        return views.fullscreen(on, onLeave && wrap(onLeave));
      },
    },
    /** `<plugin>.<window id>` in a plugin's second window (?window=...), else null. */
    windowName,
    /**
     * The open folder as the host answers it: {workspace ({id, kernel_cwd}, null: no workspace),
     * moved (the folder a plain start was made into, else null), open (the open documents' paths)}.
     * `on("change", fn)`: `fn` gets that answer after each change of the open folder;
     * `open(path, {text}?)` opens file `path` (inside the root: added to `open`; else a plain start
     * in its folder), writing `text` to it first when given (a first save);
     * `bundle()` answers the open workspace as a .skydebundle Blob (unsaved documents written
     * first).
     */
    workspace: Object.assign(() => workspace.read(), {
      on(event, fn) {
        if (event !== "change") throw new Error(`plugin ${id}: the workspace has no "${event}"`);
        return workspace.on(wrap(fn));
      },
      /** @param {string} path @param {{text?: string}} [options] */
      open(path, { text } = {}) {
        // opened by its plugin, a file opens as the plugin's kind, `claim: "explicit"` or not
        const kind = kindOf(record, path)?.kind;
        return workspace.open(path, kind && `${id}.${kind}`, text);
      },
      bundle: () => workspace.bundle(),
    }),
    /** The page's URL of `path`, one of this plugin's routes (`/plugins/<id>/...`). */
    url(path) {
      if (!path.startsWith(`/plugins/${id}/`))
        throw new Error(`plugin ${id} may build URLs only under /plugins/${id}/`);
      return authorised(path);
    },
    /** Resolves once every plugin of the page has loaded (or failed to) and the chrome is drawn. */
    ready: () => ready,
    /** A BroadcastChannel shared by this plugin's windows under `name`. */
    channel: (name) => new BroadcastChannel(`skyde-${id}-${name}`),
    /**
     * Print `node` alone: the host shows it in its page-level print root (chrome.css), opens the
     * print dialog and takes it out again once printing ends.
     */
    print(node) {
      const root = Object.assign(document.createElement("div"), { id: "print-root" });
      root.append(node);
      document.body.append(root);
      addEventListener("afterprint", () => root.remove(), { once: true });
      window.print();
    },
    /**
     * In the app window, the app draws the pages of a self-contained `document` as the screen
     * does (native/crates/app, `/api/app/stills`; the request's keys are listed there): a PDF
     * saved where the user picks, or PNG pictures. Null outside the app, where `print` and the
     * page's own pictures are the way. Resolves to the reply: `{path}`, `{cancelled}` or
     * `{pngs}` (base64); a failure throws.
     */
    stills:
      window.skydeAppWindow === true
        ? async (request) => {
            const reply = await api("/api/app/stills", {
              method: "POST",
              headers: { "Content-Type": "application/json" },
              body: JSON.stringify(request),
            });
            if (!reply.ok) throw new Error(await reply.text());
            const answer = await reply.json();
            if (answer.error) throw new Error(answer.error);
            if (answer.path)
              window.dispatchEvent(new CustomEvent("skyde-saved", { detail: answer }));
            return answer;
          }
        : null,
  };
}

// --- files and documents

const globs = new Map();
function matches(glob, name) {
  if (!globs.has(glob))
    globs.set(
      glob,
      new RegExp(
        `^${glob
          .split("*")
          .map((p) => p.replace(/[.+?^${}()|[\]\\]/g, "\\$&"))
          .join("[^/]*")}$`,
      ),
    );
  return globs.get(glob).test(name);
}

/** The file kind of plugin `record` whose glob matches the name of `path`, else undefined. */
function kindOf(record, path) {
  const name = path.split("/").pop();
  return (record.manifest.files ?? []).find((file) => matches(file.glob, name));
}

/**
 * The {record, file} of the plugin whose file kind claims `path` for a tab, or null: a code file.
 * Only a plugin with a page claims one. A kind with `claim: "explicit"` claims only for `by`, the
 * plugin that opens the file as its own kind; the Explorer, search and quick open ask without one.
 */
function claim(path, by) {
  for (const record of plugins.values()) {
    const file = record.manifest.page === false ? undefined : kindOf(record, path);
    if (file && (file.claim !== "explicit" || record === by)) return { record, file };
  }
  return null;
}

const claimedBy = (path, by) => claim(path, by)?.record;

/** The id of the plugin that claims `path` as the Explorer opens it, or null. */
export const claimantId = (path) => claimedBy(path)?.manifest.id ?? null;

/**
 * The file kind `<plugin>.<kind>` named `kind` whose glob matches `path`, or null. For an open
 * that already knows what the file is: the app's Open… asked for a deck, so a kind that opens
 * only when named (`claim: "explicit"`) is named.
 */
export function namedKind(path, kind) {
  const name = path.split("/").pop();
  for (const record of plugins.values()) {
    const file = (record.manifest.files ?? []).find(
      (f) => f.kind === kind && matches(f.glob, name),
    );
    if (file) return `${record.manifest.id}.${kind}`;
  }
  return null;
}

/** The display name of plugin `id`. */
export const pluginName = (id) => plugins.get(id)?.manifest.name;

/** True when a plugin claims the file kind of `path` as the Explorer opens it. */
export const claims = (path) => claim(path) !== null;

/**
 * The shared document at `address` for plugin `record`, read by `codec`, else by its file kind's
 * codec (`options`: docstore.open's autosave and postpone).
 */
function openDoc(record, address, codec, options) {
  const file = kindOf(record, address.path);
  if (!file) throw new Error(`plugin ${record.manifest.id} has no file kind for ${address.path}`);
  if (codec) return docstore.open(address, codec, options);
  if (!record.half) throw record.failed;
  return docstore.open(address, record.half.files[file.kind], options);
}

/**
 * Open a file (`{root, path, target, ...}` as the Explorer names it) in the view of the plugin
 * that claims its kind, from either root, else as a code file tab; a plugin that cannot open it
 * (the file does not parse) says why by rejecting. A file kind with `claim: "explicit"` (the
 * deck, whose codec brings its own transport) is never claimed here, so it opens as text.
 */
export async function openFile(file) {
  await ready;
  if (!claims(file.path)) return openCode(file);
  await open({
    root: file.root,
    path: file.path,
    ...(file.root === TARGET ? { target: file.target } : {}),
  });
}

/**
 * Open the file at `address` as a view tab of the plugin that claims it (`by`: as `claim` takes
 * it), or show its tab when it is open.
 */
export async function open(address, by) {
  const { path } = address,
    key = docstore.keyOf(address.root, path),
    found = claim(path, by);
  if (!found) throw new Error(`no plugin opens ${path}`);
  const view = found.record.manifest.views?.find((v) => v.files.includes(found.file.kind));
  if (view?.home)
    throw new Error(`${path}: the ${view.label} view shows the document the page opened only`);
  const known = tabs.get(key);
  if (known) return views.activate(known);
  // the tab keeps the strip place of the click while its file is read; a failed read gives it up
  const { record, file } = found,
    slot = views.reserve();
  let doc;
  try {
    doc = record.half ? await openDoc(record, address) : null;
  } catch (e) {
    views.removeTab(slot);
    throw e;
  }
  if (tabs.has(key)) {
    views.removeTab(slot);
    return views.activate(tabs.get(key));
  }
  addDocumentTab(record, file, address, key, doc, slot);
}

/** The strip tab, the host's bar and the plugin's box of one open document. */
function addDocumentTab(record, file, address, key, doc, slot) {
  const { path } = address,
    m = record.manifest,
    name = path.split("/").pop(),
    view = m.views.find((v) => v.files.includes(file.kind)),
    wrapper = el("section", "plugin-tab", "", $("view-area")),
    bar = el("div", "plugin-bar", "", wrapper),
    box = el("div", "plugin-view", "", wrapper);
  box.dataset.plugin = m.id;
  wrapper.hidden = true;
  let instance = null;
  const call = (name2) => guard(record, box, () => instance?.[name2]?.());
  const drawBar = () => {
    bar.hidden = !doc?.conflict;
    bar.replaceChildren(
      el("span", "", `${name}: ${doc?.conflict ?? ""}`),
      button("Reload", () => doc.reload()),
      button("Keep mine", () => doc.overwrite()),
    );
  };
  const tab = {
    label: name,
    title: path,
    viewId: `${m.id}.${view.id}`,
    source: address,
    dirty: () => !!doc?.dirty,
    show() {
      $("view-area").hidden = wrapper.hidden = false;
      record.box = box;
      call("resume");
    },
    hide() {
      call("pause");
      $("view-area").hidden = wrapper.hidden = true;
    },
    close() {
      const close = () => {
        views.removeTab(tab);
        call("unmount");
        off.forEach((stop) => stop());
        wrapper.remove();
        doc?.close();
        tabs.delete(key);
      };
      if (doc?.dirty) app.confirm(`Discard the unsaved changes to ${path}?`, close);
      else close();
    },
    undo: () => doc?.undo(),
    redo: () => doc?.redo(),
    save: () => doc?.save().catch((e) => app.toast(e.message, { level: "error" })),
  };
  const off = doc
    ? [
        doc.on("change", () => {
          drawBar();
          views.refresh();
          syncChrome();
        }),
        doc.on("conflict", drawBar),
      ]
    : [];
  tabs.set(key, tab);
  if (doc) documentOf.set(tab, doc);
  drawBar();
  views.addTab(tab, slot);
  record.box = box;
  instance = guard(record, box, () => {
    if (!record.half) throw record.failed;
    const { service, bus: viewBus } = mountScope(record),
      keys = (fn) => (tab.keys = (e) => guard(record, box, () => fn(e)) === true);
    return record.half.views[view.id].mount(box, { doc, service, bus: viewBus, keys });
  });
  views.activateIfLatest(tab, slot);
}

/**
 * The window's home view `view` of plugin `record`: a tab first in the strip with a box under the
 * other views (it stays laid out while they cover it). Its document is the one the page opened,
 * held by the view itself: its instance answers `dirty()`, `save(quiet)`, `undo()` and `redo()`.
 */
function addHomeTab(record, view) {
  const m = record.manifest,
    box = el("div", "plugin-view home-view");
  box.dataset.plugin = m.id;
  $("views").prepend(box);
  let instance = null;
  const call = (name, ...args) => guard(record, box, () => instance?.[name]?.(...args));
  const tab = {
    label: view.label,
    title: view.label,
    viewId: `${m.id}.${view.id}`,
    home: true,
    // the deck the page opened: the host's `#file` names it, in the workspace folder
    get source() {
      const path = $("file").textContent;
      return path ? { root: WORKSPACE, path } : null;
    },
    dirty: () => !!call("dirty"),
    show() {
      record.box = box;
      call("resume");
    },
    hide: () => call("pause"),
    close() {},
    undo: () => call("undo"),
    redo: () => call("redo"),
    save: (quiet) => call("save", quiet),
  };
  views.addTab(tab);
  record.homeTab = tab; // host.views.show() brings it forward
  record.box = box;
  instance = guard(record, box, () => {
    const { service, bus: viewBus } = mountScope(record),
      keys = (fn) => (tab.keys = (e) => guard(record, box, () => fn(e)) === true);
    return record.half.views[view.id].mount(box, { doc: null, service, bus: viewBus, keys });
  });
  views.activate(tab);
}

// --- embedded views

/**
 * An embedded view as a slide shows it: `{pause, resume, still, settled, close}` (each a no-op when
 * the view has no such member; `still()` answers the view's picture as a Blob). `settled()`
 * resolves when the plugin waits for no service answer and for no first value of a bus topic it
 * subscribed to, or after SETTLE_BOUND_MS (2 s): a view that calls and subscribes to nothing does
 * not wait.
 * @typedef {{pause: () => void, resume: () => void, still: () => Promise<Blob>,
 *   settled: () => Promise<void>, close: () => void}} Embedded
 */

/**
 * Mount the presented view `spec.view` of plugin `spec.plugin` into `box`. `spec.target` is a file
 * of the plugin's kinds (its shared document is handed to the view) or a topic; `spec.params` and
 * `spec.state` come from the slide item. The view gets `ctx.interact(name, fn)`, which runs `fn`
 * only when the manifest's `embeddable.interactions` declares `name`. The ribbon and panes are not
 * touched. `changed(state)` is called with the view's `state()` after each declared interaction
 * ran. Rejects when the plugin, the view or the document is not usable.
 * @returns {Promise<Embedded>}
 */
export async function mountEmbedded(spec, box, changed) {
  await ready;
  const record = plugins.get(spec.plugin),
    view = record?.manifest.views.find((v) => v.id === spec.view);
  if (!record) throw new Error(`no plugin ${spec.plugin}`);
  if (!view?.embeddable)
    throw new Error(`plugin ${spec.plugin}: view ${spec.view} cannot be embedded`);
  if (!record.half) throw record.failed;
  const scope = mountScope(record),
    declared = view.embeddable.interactions ?? [],
    // the document stays in the store: a tab of the same file shares it
    doc =
      claimedBy(spec.target, record) === record
        ? await openDoc(record, { root: WORKSPACE, path: spec.target })
        : null,
    ctx = {
      ...(doc ? { doc } : { topic: spec.target }),
      params: spec.params,
      state: spec.state,
      service: scope.service,
      bus: scope.bus,
      interact(name, fn) {
        if (!declared.includes(name)) return undefined;
        const result = fn();
        changed?.(instance?.state?.());
        return result;
      },
    };
  box.dataset.plugin = record.manifest.id;
  const instance = guard(record, box, () => record.half.views[view.id].mount(box, ctx)),
    call = (member) => guard(record, box, () => instance?.[member]?.());
  return {
    pause: () => call("pause"),
    resume: () => call("resume"),
    still: () => call("still"),
    settled: scope.settled,
    close: () => call("unmount"),
  };
}

// --- loading

/** Add the scoped style of plugin `id`'s page half and answer the half's `start`. */
async function loadPage(id) {
  const style = await fetch(pageUrl(id, "style.css"));
  if (style.ok)
    document.head.append(
      Object.assign(document.createElement("style"), {
        textContent: `@scope ([data-plugin="${id}"]) {\n${await style.text()}\n}`,
      }),
    );
  return (await import(pageUrl(id, "index.js"))).start;
}

/**
 * Link stylesheet `path` of plugin `id`'s page folder (a manifest `styles` entry), unscoped: the
 * plugin's own rules for its own markup. Resolves once it applies, so its half never paints
 * unstyled.
 */
function linkStyle(id, path) {
  return new Promise((resolve, reject) => {
    const link = Object.assign(document.createElement("link"), {
      rel: "stylesheet",
      href: pageUrl(id, path),
    });
    link.onload = resolve;
    link.onerror = () => reject(new Error(`its stylesheet ${path} could not be loaded`));
    document.head.append(link);
  });
}

/** Load one plugin: its conditions and chrome, its style, its page half; a failure is kept. */
async function loadPlugin(manifest) {
  const id = manifest.id,
    record = {
      manifest,
      half: null,
      failed: null,
      box: null,
      controls: [],
      panes: [],
      quick: [],
      slots: [],
      places: [],
      handlers: new Map(),
      commandWhen: new Map(),
      listeners: new Map(),
      kernelListeners: new Set(),
      kernelSettings: null,
      inserts: [],
      runAlls: [],
      clearAlls: [],
    };
  plugins.set(id, record);
  try {
    drawRibbon(record);
    drawPanes(record);
    drawQuickAccess(record);
    // a second window shows one view: no side panels, no File pages
    if (!windowName) drawPlaces(record);
  } catch (e) {
    plugins.delete(id);
    app.toast(e.message, { level: "error" });
    return;
  }
  if (manifest.page === false) return; // a service-only plugin has no page to load
  try {
    await Promise.all((manifest.styles ?? []).map((path) => linkStyle(id, path)));
    record.half = (await loadPage(id))(hostFor(record));
    handOver(record);
    drawSlots(record);
    drawShowing(record);
    // home views belong to the main window
    for (const view of windowName ? [] : (manifest.views ?? []))
      if (view.home) addHomeTab(record, view);
  } catch (e) {
    record.failed = e;
    app.toast(`Plugin ${manifest.name} did not start: ${e.message}`, { level: "error" });
  }
}

/**
 * Load every plugin the host lists; `hooks` = {confirm(text, run), toast(text), kernel: {ready(),
 * run(id, code, opts), on(fn) -> off, look(state), restart(), connect(), sheet(open),
 * document(hooks), refreshPlots()}} (runtime.js's kernel calls).
 */
export function init(hooks) {
  app = hooks;
  views.context.on(syncChrome);
  views.context.on((key) => key === "view" && applyKernelSettings());
  views.context.on((key) => key === "view" && (lastFront = front() ?? lastFront));
  views.context.on((key) => key === "view" && syncRunAll());
  onInsert((code) => lastFront?.inserts.at(-1)?.(code));
  const offEarly = app.kernel.on((ev) => ev.ev === "pending" && (heldPending = ev));
  ready = api("/api/plugins")
    .then((r) => r.json())
    .then(({ plugins: manifests }) => Promise.all(manifests.map(loadPlugin)))
    .then(syncChrome)
    .then(mountWindow)
    .catch((e) => app.toast(`The plugin list could not be read: ${e.message}`, { level: "error" }))
    .finally(() => {
      offEarly();
      heldPending = null;
      if (!windowName) sidebar.panelsAdded();
    });
}

// --- a second window

/**
 * In a plugin's second window (`?window=<plugin>.<id>`) mount only the window's view, as the
 * page's one content; the rest of the page stays hidden (chrome.css).
 */
function mountWindow() {
  if (!windowName) return;
  const [pluginId, windowId] = windowName.split("."),
    record = plugins.get(pluginId),
    spec = record?.manifest.windows?.find((w) => w.id === windowId);
  if (!spec) return app.toast(`No plugin window ${windowName}`);
  document.body.classList.add("plugin-window");
  const box = el("main", "plugin-view", "", document.body),
    params = JSON.parse(new URLSearchParams(location.search).get("params") ?? "null");
  box.dataset.plugin = pluginId;
  record.box = box;
  // the window's one view is its home tab: the context and the keys follow it
  const tab = {
    label: spec.view,
    title: windowName,
    viewId: `${pluginId}.${spec.view}`,
    home: true,
    dirty: () => false,
    show() {},
    hide() {},
    close() {},
  };
  views.addTab(tab);
  record.homeTab = tab; // host.views.show() brings it forward
  views.activate(tab);
  guard(record, box, () => {
    if (!record.half) throw record.failed;
    const { service, bus: viewBus } = mountScope(record),
      keys = (fn) => (tab.keys = (e) => guard(record, box, () => fn(e)) === true);
    return record.half.views[spec.view].mount(box, {
      params,
      window: true,
      service,
      bus: viewBus,
      keys,
    });
  });
}

// --- what the host and the agents reach

/** Answer a `page_request` of a service: the plugin's handler of that kind, or the failure. */
async function answerRequest(ev) {
  try {
    const run = plugins.get(ev.plugin)?.handlers.get(ev.kind);
    if (!run) throw new Error(`plugin ${ev.plugin} handles no page request "${ev.kind}"`);
    await answerPageRequest(ev.id, { result: await run(ev.params) });
  } catch (e) {
    // the refusal goes back to the host; when even that cannot be sent, the user is told
    await answerPageRequest(ev.id, { message: e.message }, true).catch((lost) =>
      app.toast(
        `The ${ev.kind} answer to a page request could not reach the host: ${lost.message}`,
      ),
    );
  }
}

/**
 * Answer an agent's tool call (`agent_request` {id, plugin?, tool, args}): plugin `plugin`'s page
 * tool, else the host's own `open_view {path}`; a refusal goes back with its reason.
 */
async function answerTool({ id, plugin, tool, args }) {
  try {
    let result;
    if (plugin) result = await callTool(plugin, tool, args);
    else if (tool === "open_view") {
      await openFile({ root: WORKSPACE, path: args.path });
      result = { opened: args.path };
    } else throw new Error(`the page has no tool "${tool}"`);
    await answerPageRequest(id, { result });
  } catch (e) {
    await answerPageRequest(id, { message: e.message }, true).catch((lost) =>
      app.toast(`The host did not take the answer to an agent request: ${lost.message}`),
    );
  }
}

/**
 * Hand a host event addressed to plugin `ev.to` to that plugin's host.events listeners; before
 * the plugin started, keep it (the newest per topic) for `handOver`.
 */
function deliver(ev) {
  const record = plugins.get(ev.to);
  if (record?.half) for (const fn of record.listeners.get(ev.ev) ?? []) fn(ev);
  else if (!record?.failed) {
    if (!held.has(ev.to)) held.set(ev.to, new Map());
    held.get(ev.to).set(ev.ev, ev);
  }
}

/** Give plugin `record`, just started, what came for it before: its events, the newest pending. */
function handOver(record) {
  const early = held.get(record.manifest.id);
  held.delete(record.manifest.id);
  if (heldPending) for (const fn of record.kernelListeners) fn(heldPending);
  for (const ev of early?.values() ?? []) deliver(ev);
}

/** A new socket: the host knows none of this page's bus topics, so they are followed again. */
export function hello() {
  bus.hello();
}

/**
 * Take a host event of the plugin platform: `bus`, `page_request`, `agent_request`,
 * `service_result`, or one addressed to a plugin (`to`).
 */
export function event(ev) {
  if (ev.to) return deliver(ev);
  if (ev.ev === "bus") return bus.event(ev);
  if (ev.ev === "agent_request") return answerTool(ev);
  if (ev.ev === "page_request") return answerRequest(ev);
  const call = calls.get(ev.id);
  if (ev.untrusted) return trustThenRetry(ev.id, ev.untrusted);
  calls.delete(ev.id);
  if (ev.error !== undefined) call?.reject(new Error(ev.error));
  else call?.resolve(ev.result);
}

/** Run page tool `tool` of plugin `id` (an `agent_request` with `plugin`); answers its value. */
export function callTool(id, tool, args) {
  const run = plugins.get(id)?.half?.tools?.[tool];
  if (!run) throw new Error(`plugin ${id} has no page tool "${tool}"`);
  return run(args);
}
