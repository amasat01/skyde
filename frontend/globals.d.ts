// Types the page relies on that lib.dom does not state: the custom events the modules dispatch on
// `document`, the browser API the page feature-detects, and the properties it hangs on elements.
// Checked by `make type-check` (tsconfig.json); nothing here exists at run time.

interface DocumentEventMap {
  "skyde-view": CustomEvent<{ name: string; k?: string; focus?: boolean }>;
  "skyde-backstage-page": CustomEvent<string>;
  "skyde-app-menu": CustomEvent<{ action: string; name?: string; path?: string; bundle?: string }>;
  "skyde-app-window": CustomEvent<{ fullscreen: boolean }>;
  "skyde-agent-request": CustomEvent<any>;
  "skyde-render-request": CustomEvent<any>;
}

// Selectors in this page name elements it built itself, so a lookup yields an HTMLElement.
interface ParentNode {
  querySelector<E extends Element = HTMLElement>(selectors: string): E | null;
  querySelectorAll<E extends Element = HTMLElement>(selectors: string): NodeListOf<E>;
}

/** Chromium's colour picker; the page hides its button where the API is missing. */
declare class EyeDropper {
  open(): Promise<{ sRGBHex: string }>;
}
interface Window {
  EyeDropper?: typeof EyeDropper;
  /** Hooks the end-to-end tests call into the running page. */
  __skydeTest: object;
  /** True in the app window (set by its injected script): File is in its menu bar and saves go
   * through its save panel. */
  skydeAppWindow?: boolean;
  /** Set by the app window when it has an overlay title bar: where the traffic lights end, in px. */
  skydeTitleBar?: { lightsRight: number; lightsCentreY: number };
  /** Set in the stills document the app draws (the slides export.js, stillsScript). */
  skydeStills?: { ready: Promise<void>; show(i: number): Promise<void> };
}
interface DisplayMediaStreamOptions {
  preferCurrentTab?: boolean;
  selfBrowserSurface?: string;
}

// Same for the nearest ancestor: the page only asks for elements it built.
interface Element {
  closest<E extends Element = HTMLElement>(selectors: string): E | null;
}

interface HTMLElement {
  /** Popover panels (popover.js) close through this, set when the panel is shown. */
  close?: () => void;
  /** A control block's variable binding (control.js). */
  _ctl?: { name: string; value: () => unknown };
  /** A QR slot's loaded logo (qrpanel.js). */
  logoImage?: HTMLImageElement | null;
  /** A slot's parsed item: the plugin page that fills the slot sets it, its editor reads it. */
  item?: any;
  /** A thumbnail's shadow root (format.js). */
  root?: ShadowRoot;
}
