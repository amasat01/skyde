// The media cut-off of Clear all outputs (frontend/media.js): what a slot shows after a clear,
// and a clear made before the host has listed its folder.
import assert from "node:assert/strict";
import test from "node:test";

globalThis.location = { search: "?token=t" }; // net.js reads the page token at import
globalThis.document = {
  createElement: (tag) => ({ tag, dataset: {}, remove() {}, set src(v) {} }),
};
const media = await import("../../frontend/media.js");

const file = (name, mtime) => ({ name, mtime, kind: "image", url: `/media/${name}` });
// a slot that records the file it was last told to show (media.js draws into it)
const slot = () => {
  const s = {
    dataset: { media: "*" },
    isConnected: true,
    current: null,
    querySelector: () => s.current,
    append(el) {
      s.current = el;
    },
  };
  return s;
};

test("a clear made before any listing stays pending and the first listing sets its cut-off", () => {
  const item = media.fill(slot(), "*", [file("old.png", 3)]);
  media.clear();
  assert.equal(media.clearedThrough(), "pending");
  assert.equal(item.file(), null);
  media.hello([file("old.png", 3), file("older.png", 2)]);
  assert.equal(media.clearedThrough(), 3);
  assert.equal(item.file(), null);
  media.add(file("new.png", 4)); // made after the clear: shows again
  assert.equal(item.file().name, "new.png");
});

test("a kept pending cut-off applied after a listing cuts at that listing", () => {
  media.clear(null);
  media.hello([file("a.png", 7)]);
  media.clear("pending");
  assert.equal(media.clearedThrough(), 7);
});
