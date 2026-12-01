// ```{include} other.md as a slide's only content: that file's slides are spliced in, read-only.
// Called from deckdoc.js (load/bake) and index.js. Pure, apart from the injected `get` fetcher
// in fetchAll. `expand` makes the shown text, `collapse` maps an edited shown text back to the real
// file, so edits never reach included slides.
import { parse } from "./deck.js";
// the fence: ```{include} file  with nothing else inside
const INC = /^(`{3,})\{include\}[ \t]+(\S+)[ \t]*\n\1$/;
/**
 * The include placeholders of a deck text: [{file, s, e}] (the slide's span: separator head ..
 * end).
 */
export function includes(text) {
  return parse(text).slides.flatMap((sl) => {
    const it = Object.values(sl.regions).flat(),
      m = it.length === 1 && it[0].type === "md" && INC.exec(it[0].text.trim().replace(/\r/g, ""));
    return m ? [{ file: m[2], s: sl.span.h, e: sl.span.e }] : [];
  });
}
/**
 * The text the app shows: each placeholder slide replaced by the slides of files[file]
 * (undefined = not loaded). A file that is the deck itself or has includes of its own is refused
 * with a visible error slide. Regions keep the text they put in (rt) and the fence they replaced
 * (orig).
 */
export function expand(text, files, self = "") {
  let out = "",
    at = 0;
  const regions = [];
  for (const p of includes(text)) {
    const body = files[p.file],
      bad =
        p.file === self || (body !== undefined && includes(body).length)
          ? "recursive include"
          : body === undefined
            ? "file not loaded"
            : "";
    const src = bad
        ? `# include error\n\n${bad}: ${p.file}\n`
        : body.endsWith("\n")
          ? body
          : body + "\n",
      rt = /^---[ \t]*\r?\n/.test(src) ? src : (p.s > 0 ? "---\n" : "") + src;
    out += text.slice(at, p.s);
    regions.push({
      file: p.file,
      s: out.length,
      e: out.length + rt.length,
      rt,
      orig: text.slice(p.s, p.e),
    });
    out += rt;
    at = p.e;
  }
  return { text: out + text.slice(at), regions };
}
/**
 * The real text from an edited shown text: every region back to its fence. {text} or {bad: file}
 * when an edit touched an included slide.
 */
export function collapse(shown, regions) {
  let t = shown;
  for (const r of regions) {
    const i = t.indexOf(r.rt);
    if (i < 0) return { bad: r.file };
    t = t.slice(0, i) + r.orig + t.slice(i + r.rt.length);
  }
  // a copy of an included slide is an edit too
  for (const r of regions) if (t.includes(r.rt)) return { bad: r.file };
  return { text: t };
}
/**
 * Fetch every file the text includes (once each) into files; get(file) -> text. Failures stay
 * undefined (an error slide).
 */
export async function fetchAll(text, files, get) {
  await Promise.all(
    includes(text)
      .filter((p) => !(p.file in files))
      .map(async (p) => {
        files[p.file] = undefined;
        try {
          files[p.file] = await get(p.file);
        } catch {
          /* shown as an error slide */
        }
      }),
  );
}
