// Inline SVG arc gauges (CPU, memory, per-GPU load and memory) fed by `metrics` events; a gauge
// with no data for 5 s shows n/a. Mounted by main.js (initGauges, into the shared state.js `gauges`
// element); runtime.js calls updateGauges. Each gauge also keeps a 60 s sparkline. No S state.
const STALE_MS = 5000,
  HISTORY_MS = 60000;
const gauges = new Map();
let root;

// the markup of one gauge: arc (pathLength 100 so dashoffset is a percentage), centre text, labels,
// sparkline
const SVG =
  `<svg viewBox="0 0 100 100">` +
  `<circle class="track" cx="50" cy="50" r="40" fill="none" stroke-width="5"/>` +
  `<circle class="arc" cx="50" cy="50" r="40" fill="none" stroke-width="5" ` +
  `stroke-linecap="round" pathLength="100" stroke-dasharray="100" stroke-dashoffset="100" ` +
  `transform="rotate(-90 50 50)"/>` +
  `<text x="50" y="58">n/a</text></svg><div class="lab"></div><div class="sub"></div>` +
  `<svg class="spark" viewBox="0 0 120 24" preserveAspectRatio="none">` +
  `<polyline fill="none" stroke-width="1.5" vector-effect="non-scaling-stroke"/></svg>`;

const GB = 2 ** 30;
const gb = (bytes) => (bytes / GB).toFixed(1);
const gbTotal = (bytes) => String(+(bytes / GB).toFixed(1));
const pct = (fraction) => `${Math.round(100 * fraction)}%`;
const usage = (used, total) => `${gb(used)} of ${gbTotal(total)} GB`;

// create the gauge `key` (n/a until its first sample)
function make(key, label) {
  const d = document.createElement("div");
  d.className = "gauge na";
  d.dataset.key = key;
  d.innerHTML = SVG;
  d.querySelector(".lab").textContent = label;
  root.append(d);
  const g = { d, seen: 0, hist: [] };
  gauges.set(key, g);
  return g;
}

// draw the arc filled to `fraction` (clamped 0..1)
function setArc(g, fraction) {
  g.d
    .querySelector(".arc")
    .setAttribute("stroke-dashoffset", String(100 - 100 * Math.min(1, Math.max(0, fraction))));
}

// update (creating on first use) one gauge from a sample
function show(key, label, fraction, text, sub) {
  const g = gauges.get(key) || make(key, label);
  g.seen = Date.now();
  g.d.classList.remove("na");
  g.d.title = ""; // a good sample clears an earlier failure reason
  setArc(g, fraction);
  spark(g, fraction);
  g.d.querySelector("text").textContent = text;
  g.d.querySelector(".sub").textContent = sub;
}

/** Append a sample and redraw the 60 s sparkline (x = age, y = fraction of full scale). */
function spark(g, fraction) {
  const now = Date.now();
  g.hist.push([now, Math.min(1, Math.max(0, fraction))]);
  while (g.hist[0][0] < now - HISTORY_MS) g.hist.shift();
  g.d
    .querySelector(".spark polyline")
    .setAttribute(
      "points",
      g.hist
        .map(
          ([t, v]) =>
            `${(((t - now + HISTORY_MS) / HISTORY_MS) * 120).toFixed(1)},` +
            `${(22 - 20 * v).toFixed(1)}`,
        )
        .join(" "),
    );
}

// mark a gauge stale: n/a, empty arc
function expire(g) {
  g.d.classList.add("na");
  setArc(g, 0);
  g.d.querySelector("text").textContent = "n/a";
  g.d.querySelector(".sub").textContent = "";
}

/** Mount the gauge row into `el` and start the staleness check. */
export function initGauges(el) {
  root = el;
  make("cpu", "CPU");
  make("ram", "Memory");
  setInterval(() => {
    for (const g of gauges.values())
      if (Date.now() - g.seen > STALE_MS && !g.d.classList.contains("na")) expire(g);
  }, 1000);
}

/**
 * The metrics stream broke (`metrics_error`): every gauge shows n/a with the host's reason as
 * its sub-label and tooltip; the next good sample (show) clears it.
 */
export function metricsError(reason) {
  const why = String(reason || "metrics unavailable");
  for (const g of gauges.values()) {
    expire(g);
    g.d.querySelector(".sub").textContent = why;
    g.d.title = why;
  }
}

/** Show one `metrics` event: CPU, memory, and per GPU its utilisation and memory. */
export function updateGauges(m) {
  show("cpu", "CPU", m.cpu.pct / 100, `${Math.round(m.cpu.pct)}%`, `${m.cpu.n} cores`);
  show(
    "ram",
    "Memory",
    m.ram.used / m.ram.total,
    pct(m.ram.used / m.ram.total),
    usage(m.ram.used, m.ram.total),
  );
  const many = (m.gpus || []).length > 1;
  for (const g of m.gpus || []) {
    show(`gpu${g.i}`, many ? `GPU ${g.i}` : "GPU", g.util / 100, `${Math.round(g.util)}%`, g.name);
    show(
      `vram${g.i}`,
      many ? `GPU ${g.i} memory` : "GPU memory",
      g.vram_used / g.vram_total,
      pct(g.vram_used / g.vram_total),
      usage(g.vram_used, g.vram_total),
    );
  }
}
