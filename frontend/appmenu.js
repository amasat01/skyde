// The page side of the app window's menu bar. The window has no File tab: its File menu lists the
// backstage's pages, so this module reports the page list to the host (`/api/app/menu`) at start
// and whenever an entry is added or shown or hidden, and carries out what the window tells the
// page, the DOM event `skyde-app-menu` (detail `{action, ...}`): open a backstage page, open a deck
// file or a folder (Open…), or open or create the workspace in a folder, or open a bundle into a
// folder, which the window asked the user for with its native panels. A workspace is entered by
// the Workspace page's own buttons.
// In a browser tab it does nothing. Wired by main.js (main window only).
import { fileInMenuBar, openBackstage } from "./backstage.js";
import { api } from "./net.js";
import { namedKind } from "./plugins.js";
import { $ } from "./state.js";
import { toggle as switchText } from "./textswitch.js";
import { openDeck, openFolder } from "./workspace.js";

const nav = $("bs-nav"),
  tabs = () => [...nav.querySelectorAll('[role="tab"]')];
let reported = ""; // the last list the host took

/** The backstage's entries as the menu shows them: a hidden entry is a disabled item. */
const pageList = () =>
  tabs().map((tab) => ({ name: tab.dataset.page, label: tab.textContent, enabled: !tab.hidden }));

/** Tell the host the page list, unless it already has this one; `toast` shows a refusal. */
async function report(toast) {
  const body = JSON.stringify({ pages: pageList() });
  if (body === reported) return;
  reported = body;
  try {
    const reply = await api("/api/app/menu", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body,
    });
    if (!reply.ok) throw new Error(await reply.text());
  } catch (e) {
    reported = ""; // the next change sends the list again
    toast(`The File menu could not be updated: ${e.message}`, { level: "error" });
  }
}

/** Press the Workspace page's button `button` over the folder `path` (and the bundle file). */
function enter(button, path, bundle) {
  $("ws-path").value = path;
  if (bundle !== undefined) $("bundle-path").value = bundle;
  $(button).click();
}

/** What the window can ask of the page, by the event's `action`. */
const actions = {
  page: ({ name }) => {
    const tab = tabs().find((t) => t.dataset.page === name);
    if (tab && !tab.hidden) openBackstage(name);
  },
  deck: ({ path }) => openDeck(path, namedKind(path, "deck")),
  folder: ({ path }) => openFolder(path),
  open: ({ path }) => enter("ws-open", path),
  new: ({ path }) => enter("ws-new", path),
  bundle: ({ bundle, path }) => enter("bundle-open", path, bundle),
  text: switchText,
};

/** In the app window: report the page list now and on each change, and obey the window's events. */
export function initAppMenu({ toast }) {
  if (!fileInMenuBar) return;
  new MutationObserver(() => report(toast)).observe(nav, {
    attributeFilter: ["hidden"],
    childList: true,
    subtree: true,
  });
  report(toast);
  document.addEventListener("skyde-app-menu", ({ detail }) => actions[detail.action]?.(detail));
}
