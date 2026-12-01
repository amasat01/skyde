// The presenter window (slides.presenter): current slide and next preview as static copies, notes,
// timer, kernel state, laser dot. Created by deckdoc.js. It never runs cells: it renders static
// previews and is driven by messages from the main window over host channels (deckstate.js
// `chan` for slide/step, `laser` for pointer, zoom and ink). deckdoc.js stores the result in
// D.cockpit.
import { host } from "./host.js";
import { preview, slideTitle } from "./slides.js";
import { nextShown } from "./present.js";
import { applyZoom } from "./zoom.js";
import { mirror } from "./ink.js";
import { $, D, root } from "./deckstate.js";

// two-digit zero padding for the mm:ss timer
const pad = (n) => String(n).padStart(2, "0");

// Mirror the main window's laser dot, zoom and ink drawing, which arrive on the `laser` channel
// as normalised coordinates (0..1 of the current-slide box).
function showLaser() {
  const dot = document.createElement("div");
  dot.className = "laser-dot";
  dot.hidden = true;
  $("presenter").append(dot); // a plugin window shows only what is inside its view's box
  host.channel("laser").onmessage = ({ data: m }) => {
    if (m && "zoom" in m) {
      $("pv-cur").parentElement.style.overflow = "hidden";
      return applyZoom($("pv-cur"), m.zoom);
    } // the main window's zoom
    if (m?.ink) return mirror(m.ink, m.vb);
    const r = $("pv-cur").getBoundingClientRect();
    dot.hidden = !m;
    if (m)
      dot.style.transform = `translate(${r.left + m.x * r.width}px,${r.top + m.y * r.height}px)`;
  };
}

/**
 * Turn this page into the presenter cockpit. `codes` maps cell id to code for the static
 * previews.
 */
export function initPresenter(codes) {
  root.classList.add("presenter");
  const startedAt = Date.now();
  setInterval(() => {
    const s = Math.floor((Date.now() - startedAt) / 1000);
    $("timer").textContent = `${pad(Math.floor(s / 60))}:${pad(s % 60)}`;
  }, 1000);
  showLaser();

  // Replace the contents of `el` with a static preview of slide i at the given step, scaled to fit
  // el
  const frame = (el, slides, i, step) => {
    el.replaceChildren();
    if (!slides[i]) return;
    const s = preview(slides[i], codes, i, slides.length, slides.map(slideTitle), step);
    el.append(s);
    // previews are laid out at the full stage width
    s.style.transform = `scale(${el.clientWidth / D.stageSize.w})`;
  };
  return {
    /**
     * Draw slide n at `step` (of `steps`), the next state (one more step, else the next
     * slide) and the notes.
     */
    render(slides, n, step = 0, steps = 0) {
      frame($("pv-cur"), slides, n, step);
      step < steps
        ? frame($("pv-next"), slides, n, step + 1)
        : frame($("pv-next"), slides, nextShown(slides, n), 0);
      $("notes").textContent = slides[n].notes;
    },
    /**
     * Show the QR codes and the certificate fingerprint while sharing is on (the share event
     * fills every .pv-share box).
     */
    share() {
      if (!document.querySelector(".pv-share")) {
        const b = document.createElement("div");
        b.className = "pv-share";
        $("notes").before(b);
      }
    },
    /** Show the kernel state word and its dot colour. */
    state(word, dot) {
      $("pv-state").textContent =
        word + (["idle", "busy", "starting"].includes(word) ? "" : " \u00b7 offline");
      $("pv-dot").dataset.s = dot;
    },
    /** Show CPU and first-GPU load from a metrics event. */
    metrics(ev) {
      $("pv-cpu").textContent = `CPU ${Math.round(ev.cpu.pct)}%`;
      $("pv-gpu").textContent = ev.gpus?.length ? `GPU ${Math.round(ev.gpus[0].util)}%` : "";
    },
  };
}
