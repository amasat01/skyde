import test from "node:test";
import assert from "node:assert/strict";
import { existsSync, readdirSync, readFileSync } from "node:fs";

// The page's modules: the host's (frontend/) and every plugin's page half (plugins/<id>/page/),
// each named by its path from the repository root.
const root = new URL("../../", import.meta.url);
const folders = [
  "frontend/",
  ...readdirSync(new URL("plugins/", root))
    .map((id) => `plugins/${id}/page/`)
    .filter((folder) => existsSync(new URL(folder, root))),
];
const sources = folders.flatMap((folder) =>
  readdirSync(new URL(folder, root))
    .filter((f) => f.endsWith(".js"))
    .map((f) => [folder + f, readFileSync(new URL(folder + f, root), "utf8")]),
);

test("one key router: one keydown listener, in keys.js; the Deck's keyup that ends Space", () => {
  const hits = sources.flatMap(([f, s]) =>
    (
      s.match(/addEventListener\(\s*["']key(down|up|press)["']|\.onkey(down|up|press)\s*=/g) || []
    ).map((m) => `${f} ${m.includes("up") ? "up" : "down"}`),
  );
  assert.deepEqual(hits, ["frontend/keys.js down", "plugins/slides/page/deckkeys.js up"]);
});

test("no window globals for cross-module calls (only hooks an outside caller uses)", () => {
  const hits = sources.flatMap(([f, s]) =>
    (s.match(/window\.(skyde\w+|__skyde\w+)\s*=(?!=)/g) || []).map((m) => `${f}:${m}`),
  );
  // the end-to-end tests' hook, and the one the app calls in the stills document it draws
  assert.deepEqual(hits, [
    "plugins/slides/page/export.js:window.skydeStills =",
    "plugins/slides/page/index.js:window.__skydeTest =",
  ]);
});
