// The host's item renderers other than the code cell: the newest kernel media file matching a glob,
// a web frame, a kernel-variable control, the shared gauges row and the terminal, each mounted into
// a box its caller owns. Behind `host.outputs.mount` (plugins.js), which any plugin page calls;
// the cell lives in cell.js.
import * as control from "./control.js";
import * as media from "./media.js";
import { gauges } from "./state.js";
import * as term from "./terminal.js";
import * as web from "./web.js";

/**
 * Mount item `item` into `box` by its `kind`: "media" (`glob`, and `saved`, the files its owner
 * kept; answers `{file()}`, the file it shows), "web" and "control" (the item's `opts` and `for`,
 * as docs/FORMATS.md gives them), "gauges" or "terminal" (answers `{release()}`, which sends
 * it back to the dock and answers null). A control's change goes to `onControl`
 * (control.js). Throws for another kind.
 * @param {HTMLElement} box
 * @param {any} item
 * @param {{onControl?: (change: {name: string, value: unknown, runs: string[]}) => void}} [opts]
 */
export function mountItem(box, item, { onControl } = {}) {
  if (item.kind === "media") return media.fill(box, item.glob ?? "*", item.saved);
  else if (item.kind === "web") web.fill(box, item);
  else if (item.kind === "control") control.fill(box, item, onControl);
  else if (item.kind === "gauges") box.append(gauges);
  else if (item.kind === "terminal") return term.place(box);
  else throw new Error(`no renderer for items of kind "${item.kind}"`);
}
