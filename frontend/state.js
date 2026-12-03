// The host's shared state: the one mutable object S, the page's id lookup, its local storage and
// the constants every module reads. There is no framework or store: modules read and write S
// directly, so each field below says who owns it. A plugin page keeps its own state.

/**
 * getElementById shorthand used everywhere (the page has fixed ids; there is no component tree).
 */
/**
 * The elements index.html declares as something richer than a plain HTMLElement, by id, so that
 * `$("host").value` or `$("prep").close()` type-check where the element is looked up.
 * @typedef {{
 *   "save-btn": HTMLButtonElement;
 *   "undo-btn": HTMLButtonElement;
 *   "redo-btn": HTMLButtonElement;
 *   "ed-switch": HTMLButtonElement;
 *   "vw-switch": HTMLButtonElement;
 *   "present": HTMLButtonElement;
 *   "file": HTMLButtonElement;
 *   "autosave": HTMLButtonElement;
 *   "pill": HTMLButtonElement;
 *   "tab-file": HTMLButtonElement;
 *   "tab-code": HTMLButtonElement;
 *   "tab-view": HTMLButtonElement;
 *   "rb-collapse": HTMLButtonElement;
 *   "interrupt": HTMLButtonElement;
 *   "restart": HTMLButtonElement;
 *   "term-btn": HTMLButtonElement;
 *   "ptoggle": HTMLButtonElement;
 *   "sheet": HTMLFormElement;
 *   "host": HTMLSelectElement;
 *   "python": HTMLInputElement;
 *   "cwd": HTMLInputElement;
 *   "browse": HTMLButtonElement;
 *   "kcwd": HTMLSelectElement;
 *   "session": HTMLInputElement;
 *   "connect": HTMLButtonElement;
 *   "disconnect": HTMLButtonElement;
 *   "shutdown": HTMLButtonElement;
 *   "chg-take": HTMLButtonElement;
 *   "chg-keep": HTMLButtonElement;
 *   "find-prev": HTMLButtonElement;
 *   "find-next": HTMLButtonElement;
 *   "find-one": HTMLButtonElement;
 *   "find-all": HTMLButtonElement;
 *   "find-x": HTMLButtonElement;
 *   "fins": HTMLButtonElement;
 *   "frun-selection": HTMLButtonElement;
 *   "frun-file": HTMLButtonElement;
 *   "ap-format": HTMLInputElement;
 *   "scm-diff": HTMLDialogElement;
 *   "scm-diff-close": HTMLButtonElement;
 *   "fcopy": HTMLButtonElement;
 *   "fmt-x": HTMLButtonElement;
 *   "fmt-bg": HTMLButtonElement;
 *   "fmt-cellb": HTMLButtonElement;
 *   "fmt-fill": HTMLButtonElement;
 *   "fmt-line": HTMLButtonElement;
 *   "fmt-color": HTMLButtonElement;
 *   "appearance-btn": HTMLButtonElement;
 *   "frefresh": HTMLButtonElement;
 *   "sr-form": HTMLFormElement;
 *   "sr-q": HTMLInputElement;
 *   "sr-case": HTMLButtonElement;
 *   "prep-continue": HTMLButtonElement;
 *   "prep-close": HTMLButtonElement;
 *   "gr-a": HTMLButtonElement;
 *   "gr-b": HTMLButtonElement;
 *   "gr-ok": HTMLButtonElement;
 *   "bg-pick": HTMLButtonElement;
 *   "bg-all": HTMLButtonElement;
 *   "bg-reset": HTMLButtonElement;
 *   "fmt-auto": HTMLButtonElement;
 *   "fmt-more": HTMLButtonElement;
 *   "pk-eye": HTMLButtonElement;
 *   "pk-ok": HTMLButtonElement;
 *   "pk-cancel": HTMLButtonElement;
 *   "bs-back": HTMLButtonElement;
 *   "ws-new": HTMLButtonElement;
 *   "ws-open": HTMLButtonElement;
 *   "cwd-fix": HTMLButtonElement;
 *   "bundle-open": HTMLButtonElement;
 *   "bs-make-workspace": HTMLButtonElement;
 *   "ver-save": HTMLButtonElement;
 *   "ver-restore": HTMLButtonElement;
 *   "ver-close": HTMLButtonElement;
 *   "ver-name": HTMLInputElement;
 *   "ws-path": HTMLInputElement;
 *   "bundle-path": HTMLInputElement;
 *   "appearance": HTMLFormElement;
 *   "ap-theme": HTMLSelectElement;
 *   "ap-mode": HTMLSelectElement;
 *   "ap-code-font": HTMLSelectElement;
 *   "ap-glass-accent": HTMLSelectElement;
 *   "ap-glass-colour": HTMLInputElement;
 *   "ap-seed": HTMLInputElement;
 *   "auth": HTMLDialogElement;
 *   "auth-form": HTMLFormElement;
 *   "auth-ok": HTMLButtonElement;
 *   "auth-cancel": HTMLButtonElement;
 * }} TypedElements
 */
/**
 * The element with this id; its type follows index.html (TypedElements), HTMLElement otherwise.
 * @template {keyof TypedElements} Id
 * @overload
 * @param {Id} id
 * @returns {TypedElements[Id]}
 */
/**
 * @overload
 * @param {string} id
 * @returns {HTMLElement}
 */
/** @param {string} id */
export function $(id) {
  return document.getElementById(id);
}
/** `<plugin>.<window id>` in a plugin's second window (?window=...), else null. */
export const windowName = new URLSearchParams(location.search).get("window");
/** Shown on locked Run buttons and in toasts when the kernel process has died. */
export const KERNEL_DEAD = "Kernel stopped. Restart it from the status menu.";

/**
 * Moves the settings an earlier release kept under the `mv.` prefix to `skyde.` (once: the old
 * key is removed), so a renamed app keeps each device's choices. A key already under the new
 * prefix wins over the old one.
 */
function migrateOldKeys() {
  try {
    for (const key of Object.keys(localStorage)) {
      if (!key.startsWith("mv.")) continue;
      const moved = "skyde." + key.slice("mv.".length);
      if (localStorage.getItem(moved) === null)
        localStorage.setItem(moved, localStorage.getItem(key));
      localStorage.removeItem(key);
    }
  } catch {
    /* storage unavailable */
  }
}
migrateOldKeys();

/**
 * localStorage under the `skyde.` prefix for the page's own settings (host, python, autosave,
 * draft, ...); reads give "" and writes and deletes are dropped when storage is unavailable.
 */
export const store = {
  get: (k) => {
    try {
      return localStorage.getItem("skyde." + k) || "";
    } catch {
      return "";
    }
  },
  set: (k, v) => {
    try {
      localStorage.setItem("skyde." + k, v);
    } catch {
      /* storage unavailable */
    }
  },
  remove: (k) => {
    try {
      localStorage.removeItem("skyde." + k);
    } catch {
      /* storage unavailable */
    }
  },
};

/**
 * The one shared gauges element; it moves into whichever slide has a {gauges} item or into the
 * overlay.
 */
export const gauges = Object.assign(document.createElement("div"), { className: "gauges" });
gauges.style.viewTransitionName = "gauges";

/**
 * The host's mutable state. Fields (owner in brackets): state {conn, kernel} host/kernel state,
 * lastMetrics the last metrics event (replayed to a late reader), plotSent the plot setup code the
 * kernel has, lastTarget / retryT / retryN the last connect target and the quiet reconnect timer
 * and attempts while presenting, hellos count of hello events (first vs reconnect), toastTimer
 * [runtime]; workspace {id, kernel_cwd} when the open folder is a workspace, else null; moved the
 * workspace folder a plain start was made into, else null [plugins: host.workspace()].
 */
export const S = {
  state: { conn: "disconnected", kernel: "none" },
  workspace: null,
  moved: null,
  lastMetrics: null,
  plotSent: /** @type {string | false} */ (false),
  lastTarget: null,
  retryT: null,
  retryN: 0,
  hellos: 0,
  toastTimer: undefined,
};
