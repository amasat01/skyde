import test from "node:test";
import assert from "node:assert/strict";
import { expand, collapse, includes } from "../page/include.js";
import { parse } from "../page/deck.js";
const D = "# A\n\n---\n```{include} o.md\n```\n\n---\n# C\n",
  O = "# X\n\n---\n# Y\n";

test("include expands to slides and collapses back byte-exact", () => {
  assert.deepEqual(
    includes(D).map((p) => p.file),
    ["o.md"],
  );
  const x = expand(D, { "o.md": O });
  assert.equal(parse(x.text).slides.length, 4);
  assert.equal(collapse(x.text, x.regions).text, D);
  const edited = x.text.replace("# C", "# C2");
  assert.equal(collapse(edited, x.regions).text, D.replace("# C", "# C2"));
  assert.equal(collapse(x.text + x.regions[0].rt, x.regions).bad, "o.md");
  assert.equal(collapse(x.text.replace("# Y", "# Z"), x.regions).bad, "o.md");
});

test("include refuses recursion and missing files with a visible slide", () => {
  assert.ok(expand(D, { "o.md": D }).text.includes("recursive include: o.md"));
  assert.ok(
    expand(D, { "o.md": "# q\n\n---\n```{include} z.md\n```\n" }).text.includes(
      "recursive include",
    ),
  );
  assert.ok(
    expand("```{include} talk.md\n```\n", {}, "talk.md").text.includes("recursive include"),
  );
  assert.ok(expand(D, {}).text.includes("file not loaded"));
});
