// The Deck as the slides plugin's home document view (manifest `views` "edit"): the deck's work
// area (deckparts.js: stage, notes, format pane) moves into the box the host gives, the view's
// keys are the Deck's (deckkeys.js), its document is the deck (deckdoc.js), and its quick-access
// items (Present; the file name, Autosave and the slide position) and the ribbon's custom controls
// (deckparts.js) fill the plugin's slots. Its view `presenter` is the presenter window's cockpit;
// the side panels are editor.js's, the New, Open and Export pages decks.js's and export.js's.
// Handed to the host by start() in index.js.
import { host } from "./host.js";
import { $, adopt } from "./deckstate.js";
import { load, redo, save, undo } from "./deckdoc.js";
import { deckKey, initDeckKeys } from "./deckkeys.js";
import { drawNewPage, drawOpenPage } from "./decks.js";
import { sidePanels } from "./editor.js";
import { drawExportPage } from "./export.js";
import { drawSharePage } from "./share.js";

/** The Deck's panes beside the box: shown only while the Deck is the active view. */
const PANES = ["fmt", "fmt-grip", "notes-pane"];

/** Show or hide the Deck's panes (deck.css hides an `off-view` pane). */
const showPanes = (on) => PANES.forEach((id) => $(id).classList.toggle("off-view", !on));

/** Adopt the deck's ribbon control `id` into `box`, giving its `data-icon` buttons their icons. */
function ribbonPart(box, id) {
  const node = adopt(box, id);
  for (const button of node.querySelectorAll("[data-icon]"))
    button.prepend(host.ui.icon({ name: button.dataset.icon }));
}

/** The slides plugin's page half (docs/PLUGINS.md): the Deck view, slots, panels and pages. */
export const start = () => ({
  views: {
    edit: {
      mount(box, ctx) {
        adopt(box, "deck-root");
        ctx.keys(deckKey);
        return {
          resume: () => showPanes(true),
          pause: () => showPanes(false),
          dirty: () => !$("dirty").hidden,
          save,
          undo,
          redo,
        };
      },
    },
    // the presenter window's cockpit: it opens on `params.slide` and steps with the Deck's keys
    presenter: {
      mount(box, ctx) {
        box.append($("presenter"));
        ctx.keys(deckKey);
        initDeckKeys();
        history.replaceState(null, "", `#/${(ctx.params?.slide ?? 0) + 1}`); // the deck's position
        load();
      },
    },
  },
  slots: {
    present: (box) => box.append($("present")),
    file: (box) => box.append($("left")),
    "new-slide": (box) => ribbonPart(box, "new"),
    output: (box) => ribbonPart(box, "pick"),
    layout: (box) => ribbonPart(box, "lay"),
    size: (box) => ribbonPart(box, "rb-size"),
    zoom: (box) => ribbonPart(box, "rb-zoom"),
    "grid-spacing": (box) => ribbonPart(box, "rb-grid-pt"),
  },
  panels: sidePanels,
  backstage: { new: drawNewPage, open: drawOpenPage, export: drawExportPage, share: drawSharePage },
});
