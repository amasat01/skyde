// The pages of the sharing listener: the phone remote (body.remote) and the audience viewer (body.viewer). The token comes from the URL fragment and is the first WebSocket message.
import { applyLook, deviceTheme, DEFAULT_SEED } from "./look.js";
const $ = (i) => document.getElementById(i), role = document.body.classList.contains("viewer") ? "viewer" : "remote", tok = location.hash.slice(1);
let ws, last = null, t0 = 0, wait = 1000;
// The phone's own look (its platform's theme, its light or dark); the audience page switches to the
// presenter's look once a slide arrives, because it shows the presenter's default slides.
const wear = (theme, mode, accent) => applyLook(document.documentElement, { theme, mode, material: "tinted", accent, seed: accent || DEFAULT_SEED });
wear(deviceTheme(), "system", null);
const msg = (t) => { $("msg").textContent = t; };
function open() {
  ws = new WebSocket(`wss://${location.host}/ws`);
  ws.onopen = () => { ws.send(JSON.stringify({ token: tok })); wait = 1000; msg(""); };
  ws.onmessage = (e) => { const m = JSON.parse(e.data); if (!m.refused) draw(m); }; // {refused: reason} answers a command the listener will not pass on
  ws.onclose = (e) => { if (e.code === 4403) return msg("This link is no longer valid. Scan the code again."); if (e.code === 4429) return msg("Too many viewers."); msg("Reconnecting..."); setTimeout(open, wait = Math.min(wait * 2, 8000)); };
}
const cmd = (o) => ws?.readyState === 1 && ws.send(JSON.stringify(o));
function fit() {
  if (role !== "viewer" || !last) return;
  const v = $("viewport"); $("stage").style.transform = `translate(-50%, -50%) scale(${Math.min(v.clientWidth / last.w, v.clientHeight / last.h)})`;
}
function draw(m) {
  last = m;
  if (role === "remote") { $("pos").textContent = `${m.i + 1} / ${m.n}${m.steps ? ` · ${m.step}/${m.steps}` : ""}`; $("notes").textContent = m.notes || ""; t0 = Date.now() - m.el * 1000; return; }
  if (m.look) wear(m.look.theme, m.look.dark ? "dark" : "light", m.look.accent);
  document.documentElement.style.setProperty("--stage-w", m.w + "px"); document.documentElement.style.setProperty("--stage-h", m.h + "px");
  const s = $("stage"); s.style.cssText = m.vars; s.innerHTML = m.html; document.title = m.title || "Slides"; fit();
}
setInterval(() => cmd({ hb: 1 }), 20000); // the listener closes idle sockets
if (role === "remote") {
  $("go").onsubmit = (e) => { e.preventDefault(); const n = parseInt($("n").value, 10); if (n >= 1) { cmd({ cmd: "goto", n }); $("n").value = ""; $("n").blur(); } };
  $("prev").onclick = () => cmd({ cmd: "prev" }); $("next").onclick = () => cmd({ cmd: "next" });
  setInterval(() => { const s = Math.max(0, Math.floor((Date.now() - t0) / 1000)); $("timer").textContent = `${String(Math.floor(s / 60)).padStart(2, "0")}:${String(s % 60).padStart(2, "0")}`; }, 1000);
  let x0 = null; // a swipe left goes to the next slide, right to the previous
  document.addEventListener("touchstart", (e) => { x0 = e.touches[0].clientX; }, { passive: true });
  document.addEventListener("touchend", (e) => { const d = e.changedTouches[0].clientX - x0; if (x0 !== null && Math.abs(d) > 60) cmd({ cmd: d < 0 ? "next" : "prev" }); x0 = null; });
}
addEventListener("resize", fit);
open();
