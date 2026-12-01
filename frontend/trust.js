// Trust before code runs: the modal question the host asks before a plugin's service runs on the
// connected host (plugins.js) and that plugins ask through host.ui.trust (a deck template that
// runs code). The caller remembers the answer; no S state.
import { el } from "./dom.js";
/**
 * The modal question `title`: `lead` says what would run, `command` is the command shown in code,
 * and the answer resolves true for the yes button (`yes`, else "Trust"), false for Not now.
 * @param {{title: string, lead: string, command: string, yes?: string}} question
 * @returns {Promise<boolean>}
 */
export function confirm({ title, lead, command, yes: yesLabel = "Trust" }) {
  return new Promise((done) => {
    const dlg = el("dialog", "", null, document.body);
    dlg.className = "ptrust";
    el("h3", "", title, dlg);
    const p = el("p", "", lead, dlg);
    el("code", "", command, p);
    p.append(`. ${title}`);
    const row = el("div", "", null, dlg);
    row.className = "row";
    let ok = false;
    const no = el("button", "", "Not now", row),
      yes = el("button", "", yesLabel, row);
    no.type = yes.type = "button";
    no.dataset.trust = "no";
    yes.dataset.trust = "yes";
    yes.onclick = () => {
      ok = true;
      dlg.close();
    };
    no.onclick = () => dlg.close();
    dlg.onclose = () => {
      dlg.remove();
      done(ok);
    };
    dlg.showModal();
    no.focus();
  });
}
