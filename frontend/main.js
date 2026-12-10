// Boot of the host page. Hands each host module only the hooks it needs (modules never import
// main.js): the Explorer, search, the document store, the plugin host, the code editor, web frames
// and the terminal; wires the connection sheet and the kernel controls, then opens the host
// socket. Every plugin's page code starts through the plugin host (its page/index.js). The same
// file runs in a plugin's second window (?window=...), which shows one plugin view.
import { initAppearance } from "./appearance.js";
import { initAppIcon } from "./appicon.js";
import { initAppMenu } from "./appmenu.js";
import { initAppTitle } from "./apptitle.js";
import { initBackstage } from "./backstage.js";
import * as codeedit from "./codeedit.js";
import * as docstore from "./docstore.js";
import * as restore from "./restore.js";
import * as files from "./files.js";
import { initGauges } from "./gauges.js";
import { initPageLog } from "./pagelog.js";
import * as kernelview from "./kernelview.js";
import "./keys.js";
import { api, connect, send } from "./net.js";
import * as plugins from "./plugins.js";
import { initRibbon } from "./ribbon.js";
import {
  confirmAction,
  connectFromSheet,
  dirs,
  kernelReady,
  listDir,
  listPythons,
  onEvent,
  onKernel,
  reconnectInDeckFolder,
  restartKernel,
  runCode,
  sendPlots,
  setDocumentKernel,
  setSheet,
  setState,
  sheet,
  stateLook,
  toast,
  busy,
} from "./runtime.js";
import * as scmview from "./scmview.js";
import * as search from "./search.js";
import { initSidebar } from "./sidebar.js";
import { $, S, gauges, store, windowName } from "./state.js";
import * as term from "./terminal.js";
import * as views from "./views.js";
import * as web from "./web.js";
import * as workspace from "./workspace.js";

// --- wiring

initPageLog(); // first, so the problems of the rest of the boot are kept too

// connection sheet and kernel controls
$("pill").onclick = () => setSheet(sheet.hidden);
document.addEventListener("pointerdown", (e) => {
  if (
    !sheet.hidden &&
    !sheet.contains(/** @type {Node} */ (e.target)) &&
    !$("pill").contains(/** @type {Node} */ (e.target))
  )
    setSheet(false);
});
sheet.onsubmit = (e) => {
  e.preventDefault();
  connectFromSheet();
};
$("disconnect").onclick = () => send({ op: "disconnect" });
$("interrupt").onclick = () => send({ op: "interrupt" });
$("kcwd").onchange = () => send({ op: "set_kernel_cwd", cwd: $("kcwd").value });
$("restart").onclick = restartKernel;
$("shutdown").onclick = () =>
  confirmAction("Shut down the kernel?", () => {
    send({ op: "shutdown" });
    setSheet(false);
  });

// the app window saved an export where the user chose (window.rs): name the place, offer Finder
window.addEventListener("skyde-saved", (/** @type {CustomEvent} */ e) => {
  const { path } = e.detail;
  toast(`Saved to ${path}`, {
    label: "Show in Finder",
    run: () =>
      api("/api/app/reveal", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ path }),
      }),
  });
});
// or could not write it (window.rs): the reason names the file
window.addEventListener("skyde-save-failed", (/** @type {CustomEvent} */ e) =>
  toast(e.detail.error, { level: "error" }),
);

/** Open a file in its plugin's view or as a code tab; a refusal is told in a toast. */
const openFile = (file) =>
  plugins.openFile(file).catch((e) => toast(e.message, { level: "error" }));

/** Start the plugin host: every window's page halves start through it. */
const initPlugins = () =>
  plugins.init({
    toast,
    busy,
    confirm: confirmAction,
    kernel: {
      ready: kernelReady,
      run: runCode,
      on: onKernel,
      look: stateLook,
      restart: restartKernel,
      connect: connectFromSheet,
      sheet: setSheet,
      document: setDocumentKernel,
      refreshPlots: sendPlots,
    },
  });

// Hooks for the host modules and the connection sheet's pickers (main window and plugin windows).
function wireModules() {
  // each module gets just the hooks it needs, as plain functions over S, so none of them has to
  // import main.js
  files.init({
    send,
    state: () => S.state,
    workspace: () => S.workspace,
    toast,
    openFile,
  });
  search.init({ send, workspace: () => S.workspace, openFile });
  docstore.init({ send });
  restore.init({ send, toast });
  initPlugins();
  codeedit.init({ send, toast, confirm: confirmAction, kernel: { run: runCode, on: onKernel } });
  web.init({ send, toast });
  term.init();
  $("host").onchange = () => {
    listPythons();
    $("cwd").value = store.get("cwd:" + $("host").value);
    dirs.hidden = true;
  };
  $("cwd-fix").onclick = reconnectInDeckFolder;
  $("browse").onclick = () => listDir($("cwd").value.trim() || ($("host").value ? "~" : ""));
}

wireModules(); // a plugin window needs the plugin host and the document store
if (!windowName) initSidebar();

// restore the connection sheet's fields; host names come from the SSH config the host reads
// (nothing connects until the user chooses)
$("python").value = store.get("python");
$("session").value = store.get("session") || "default";
api("/api/hosts")
  .then((r) => r.json())
  .then(({ hosts }) => {
    for (const h of hosts) $("host").add(new Option(h, h));
    $("host").value = store.get("host");
    $("cwd").value = store.get("cwd:" + $("host").value);
  })
  .catch(() => {}); // optional prefill: without the host list the user types the host
// start: open the socket (net.js reconnects with backoff; a closed socket shows `reconnecting`)
initGauges(gauges);
connect({
  onEvent, // a plugin window's view hears the kernel and the bus as the editor page does
  onClose: () => setState({ ...S.state, conn: "reconnecting", detail: "host socket closed" }),
});

// the appearance panel, the File backstage and the ribbon (main window only)
if (!windowName) {
  initAppearance({ toast });
  initBackstage();
  initAppMenu({ toast });
  initAppIcon({ toast });
  initAppTitle({ toast });
  workspace.init({ toast, confirm: confirmAction });
  // the quick-access strip acts on the active view's document
  initRibbon({
    save: () => views.active()?.save?.(),
    undo: () => views.active()?.undo?.(),
    redo: () => views.active()?.redo?.(),
  });
  // after the ribbon: both follow the view context, and the Kernel view reads what the ribbon shows
  kernelview.init({
    send,
    on: onKernel,
    look: stateLook,
    ready: kernelReady,
    state: () => S.state,
    workspace: () => S.workspace,
    restart: restartKernel,
    runAll: plugins.runAll,
    restartAndRunAll: plugins.restartAndRunAll,
    clearAll: plugins.clearAll,
  });
  scmview.init({
    send,
    on: onKernel,
    state: () => S.state,
    workspace: () => S.workspace,
    confirm: confirmAction,
  });
}
