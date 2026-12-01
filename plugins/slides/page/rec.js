// Recording: this tab (getDisplayMedia) plus the microphone into a webm that downloads when the
// recording stops. Called from present.js (the Record button and menu entry) and deckribbon.js
// (Slide Show > Record). Sets the deck root's `recording`, aria-pressed on [data-act=record] and
// fires `skyde-recording` so the ribbon follows. Permission failures are reported with a toast,
// never thrown; no S state.
import { root } from "./deckstate.js";
import { host } from "./host.js";

const CHUNK_MS = 1000; // MediaRecorder timeslice: flush data every second
let rec = null; // the active MediaRecorder, or null
/** True while a recording is in progress. */
export const recording = () => !!rec;
// reflect the recording state on the deck root (red dot styling) and on the record buttons
const mark = (on) => {
  root.classList.toggle("recording", on);
  for (const b of document.querySelectorAll("[data-act=record]"))
    b.setAttribute("aria-pressed", on);
  document.dispatchEvent(new Event("skyde-recording"));
};
/**
 * Start recording, or stop it (the file `<deck>-<date>.webm` then downloads). Permission errors
 * are said in a toast.
 */
export async function toggleRecord(app) {
  if (rec) return rec.stop();
  let screen, mic;
  try {
    screen = await navigator.mediaDevices.getDisplayMedia({
      video: true,
      audio: false,
      preferCurrentTab: true,
      selfBrowserSurface: "include",
    });
  } catch (e) {
    return app.toast(
      e.name === "NotAllowedError"
        ? "Recording needs permission to capture this tab, and it was denied."
        : `Cannot record: ${e.message}`,
    );
  }
  try {
    mic = await navigator.mediaDevices.getUserMedia({ audio: true });
  } catch {
    app.toast("No microphone permission: recording without sound.");
  }
  const stream = new MediaStream([
      ...screen.getVideoTracks(),
      ...(mic ? mic.getAudioTracks() : []),
    ]),
    chunks = [],
    recorder = new MediaRecorder(stream, { mimeType: "video/webm" });
  recorder.ondataavailable = (e) => e.data.size && chunks.push(e.data);
  recorder.onstop = () => {
    for (const t of stream.getTracks()) t.stop();
    rec = null;
    mark(false);
    const name =
        document.getElementById("file").textContent.trim().split("/").pop().replace(/\.md$/, "") ||
        "deck",
      a = Object.assign(document.createElement("a"), {
        href: URL.createObjectURL(new Blob(chunks, { type: "video/webm" })),
        download: `${name}-${new Date().toISOString().slice(0, 10)}.webm`,
      });
    a.click();
    setTimeout(() => URL.revokeObjectURL(a.href), 10000); // after the download has started
    // the app window asks for the place and names it itself
    if (!window.skydeAppWindow)
      host.toast(`Downloaded ${a.download} to the browser's downloads folder`);
  };
  // the browser's own "stop sharing"
  screen.getVideoTracks()[0].onended = () => recorder.state !== "inactive" && recorder.stop();
  recorder.start(CHUNK_MS);
  rec = recorder;
  mark(true);
}
