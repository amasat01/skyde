// The page's modal questions: the trust question the host asks before a plugin's service runs on
// the connected host (plugins.js) and that plugins ask through host.ui.trust (a deck template that
// runs code), and the plain yes or no `ask` (the page's one confirmation, since the app's webview
// shows no browser dialogs). The caller remembers the answer; no S state.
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

/**
 * A modal yes or no question, resolving true for the yes button (`yes`, else "OK"). Cancel has
 * the focus: a destructive action is never one Enter away.
 * @param {string} text
 * @param {string} [yesLabel]
 * @returns {Promise<boolean>}
 */
export function ask(text, yesLabel = "OK") {
  return new Promise((done) => {
    const dlg = el("dialog", "", null, document.body);
    dlg.className = "ptrust";
    el("p", "", text, dlg);
    const row = el("div", "", null, dlg);
    row.className = "row";
    let ok = false;
    const no = el("button", "", "Cancel", row),
      yes = el("button", "", yesLabel, row);
    no.type = yes.type = "button";
    no.dataset.ask = "no";
    yes.dataset.ask = "yes";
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
