// The output strip under a code editor: what a run of the file or the selection printed, shown as
// plain text (streams, results, tracebacks) with the run's end status. The kernel's events of one
// run reach `output(ev)` and `done(status)`; a new run clears the strip first.
import { el, h } from "./dom.js";
import { AnsiUp } from "./vendor/ansi_up.js";

const ansi = new AnsiUp();

/** Build the strip into `parent`; hidden until the first run. */
export function createStrip(parent) {
  const strip = el("div", "ed-out", "", parent),
    body = el("div", "ed-out-body"),
    status = el("span", "ed-out-status"),
    close = Object.assign(el("button", "", "Close"), {
      type: "button",
      ariaLabel: "Close the output",
      onclick: () => (strip.hidden = true),
    });
  strip.hidden = true;
  strip.append(
    h("div", { className: "ed-out-head" }, el("span", "", "Output"), status, close),
    body,
  );
  let last = null; // the <pre> a following stream of the same name appends to

  const text = (t, cls) => {
    const pre = el("pre", cls);
    pre.innerHTML = ansi.ansi_to_html(t);
    body.append(pre);
    return pre;
  };
  return {
    /** Clear the strip and show it for a new run. */
    start() {
      body.replaceChildren();
      status.textContent = "running";
      last = null;
      strip.hidden = false;
    },
    /** Show one kernel `output` event. */
    output({ type, content: c }) {
      if (type === "stream") {
        if (last?.dataset.name === c.name) last.innerHTML += ansi.ansi_to_html(c.text);
        else (last = text(c.text, c.name === "stderr" ? "err" : "")).dataset.name = c.name;
        return;
      }
      last = null;
      if (type === "error") text((c.traceback || [`${c.ename}: ${c.evalue}`]).join("\n"), "error");
      else if (c.data?.["text/plain"] !== undefined) text(c.data["text/plain"]);
    },
    /** The run ended: `status` is the kernel's (ok, error, timeout, ...). */
    done(finished) {
      status.textContent = finished;
    },
    /** Show a run that could not start, and why. */
    refuse(why) {
      this.start();
      status.textContent = "not run";
      text(why, "error");
    },
  };
}
