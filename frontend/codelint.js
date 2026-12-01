// Lint markers of the code editor: one dot in the gutter of each line with a finding, its title the
// message(s), and a tint on the line. `markers` is the extension of an editor;
// `setFindings(view, findings)` replaces the markers with the `lint` event's findings. The markers
// follow the lines as the text is edited and are replaced by the next check (open and save).
import {
  Decoration,
  EditorView,
  gutter,
  GutterMarker,
  RangeSetBuilder,
  StateEffect,
  StateField,
} from "./vendor/codemirror.js";
import { el } from "./dom.js";

class Dot extends GutterMarker {
  /** @param {string} message what the linter said of this line (several findings: one per row) */
  constructor(message) {
    super();
    this.message = message;
  }
  eq(other) {
    return other.message === this.message;
  }
  toDOM() {
    return Object.assign(el("span", "cm-lint-dot"), { title: this.message });
  }
}

const replace = StateEffect.define();

// the findings grouped by line, as the gutter's and the line tints' sets
function build(doc, findings) {
  const byLine = new Map();
  for (const f of findings) {
    const at = doc.line(Math.min(Math.max(f.line, 1), doc.lines)).from;
    byLine.set(at, [...(byLine.get(at) ?? []), f.code ? `${f.message} (${f.code})` : f.message]);
  }
  /** @type {RangeSetBuilder<GutterMarker>} */
  const dots = new RangeSetBuilder();
  /** @type {RangeSetBuilder<import("./vendor/codemirror.js").Decoration>} */
  const tints = new RangeSetBuilder();
  for (const [at, messages] of [...byLine].sort((a, b) => a[0] - b[0])) {
    const text = messages.join("\n");
    dots.add(at, at, new Dot(text));
    tints.add(at, at, Decoration.line({ class: "cm-lint-line", attributes: { title: text } }));
  }
  return { dots: dots.finish(), tints: tints.finish() };
}

const field = StateField.define({
  create: () => build({ lines: 1, line: () => ({ from: 0 }) }, []),
  update(value, tr) {
    for (const e of tr.effects) if (e.is(replace)) return build(tr.state.doc, e.value);
    return tr.docChanged
      ? { dots: value.dots.map(tr.changes), tints: value.tints.map(tr.changes) }
      : value;
  },
  provide: (f) => [
    EditorView.decorations.from(f, (v) => v.tints),
    gutter({ class: "cm-lint-gutter", markers: (view) => view.state.field(f).dots }),
  ],
});

/** The editor extension holding the markers. */
export const markers = field;

/** Replace the markers of `view` with `findings`: [{line (1-based), message, code}]. */
export function setFindings(view, findings) {
  view.dispatch({ effects: replace.of(findings) });
}
