// The document store (frontend/docstore.js) against a recording host: undo and redo, saving
// with the read hash, a save refused because the file changed, reading changes from disk, a
// codec's own transport, autosave, and releasing a document when its last user closes it.
import assert from "node:assert/strict";
import nodeTest from "node:test";
import * as store from "../../frontend/docstore.js";

// a reply that never comes (a wrong request) must fail the test, not hang the run
const test = (name, fn) => nodeTest(name, { timeout: 2000 }, fn);
const codec = {
  parse: (text) => JSON.parse(text),
  serialise: (v) => JSON.stringify(v),
};
const sent = [];
store.init({ send: (op) => (sent.push(op), true) });
const at = (path, root = "workspace") => ({ root, path });
const last = (name) => sent.findLast((op) => op.op === name);
const tick = () => new Promise((resolve) => setTimeout(resolve, 0)); // let promise callbacks run

async function opened(path, text, hash = "h1") {
  const pending = store.open(at(path), codec);
  assert.equal(last("read_file").tag, `doc:workspace:${path}`);
  store.event({ ev: "file", tag: `doc:workspace:${path}`, text, hash });
  return pending;
}

test("one model per path: a second open is the same document", async () => {
  const doc = await opened("a.json", '{"n":1}');
  assert.equal(await store.open(at("a.json"), codec), doc);
  assert.deepEqual(doc.value, { n: 1 });
  doc.close();
  doc.close();
});

test("two opens while the file is still being read get the same document", async () => {
  const before = sent.length,
    first = store.open(at("c.json"), codec),
    second = store.open(at("c.json"), codec);
  assert.equal(sent.slice(before).filter((op) => op.op === "read_file").length, 1);
  store.event({
    ev: "file",
    tag: "doc:workspace:c.json",
    text: '{"n":1}',
    hash: "h1",
  });
  const [a, b] = await Promise.all([first, second]);
  assert.equal(a, b);
  a.close();
  b.close();
});

test("each edit is one undo step; undo and redo walk the steps", async () => {
  const doc = await opened("b.json", '{"n":1}');
  assert.equal(
    doc.edit((v) => void (v.n = 2), "two"),
    true,
  );
  assert.equal(
    doc.edit((v) => void (v.n = 3), "three"),
    true,
  );
  assert.equal(
    doc.edit((v) => void (v.n = 3), "same"),
    false,
  ); // nothing changed: no step
  assert.equal(doc.undoLabel, "three");
  doc.undo();
  assert.equal(doc.value.n, 2);
  doc.undo();
  assert.equal(doc.value.n, 1);
  assert.equal(doc.undo(), false);
  doc.redo();
  assert.equal(doc.value.n, 2);
  doc.edit((v) => void (v.n = 9), "nine"); // a new edit drops the redo steps
  assert.equal(doc.redo(), false);
  doc.close();
});

test("change listeners hear edits, undo and redo; the version counts them", async () => {
  const doc = await opened("c.json", '{"n":1}');
  let heard = 0;
  const stop = doc.on("change", () => heard++);
  doc.edit((v) => void (v.n = 2));
  doc.undo();
  doc.redo();
  stop();
  doc.edit((v) => void (v.n = 5));
  assert.equal(heard, 3);
  assert.equal(doc.version, 4);
  doc.close();
});

test("save writes the model with the hash it was read at; the reply clears dirty", async () => {
  const doc = await opened("d.json", '{"n":1}', "hash-read");
  doc.edit((v) => void (v.n = 2));
  assert.equal(doc.dirty, true);
  const saving = doc.save();
  await tick();
  assert.deepEqual(last("write_file"), {
    op: "write_file",
    root: "workspace",
    path: "d.json",
    text: '{"n":2}',
    base: "hash-read",
  });
  store.event({
    ev: "file_saved",
    root: "workspace",
    path: "d.json",
    hash: "hash-new",
  });
  await saving;
  assert.equal(doc.dirty, false);
  doc.edit((v) => void (v.n = 3));
  const again = doc.save();
  await tick();
  assert.equal(last("write_file").base, "hash-new");
  store.event({
    ev: "file_saved",
    root: "workspace",
    path: "d.json",
    hash: "hash-3",
  });
  await again;
  doc.close();
});

test("a save refused as changed on disk is a conflict; reload takes the disk's text", async () => {
  const doc = await opened("e.json", '{"n":1}');
  doc.edit((v) => void (v.n = 2));
  let conflicts = 0;
  doc.on("conflict", () => conflicts++);
  const saving = doc.save();
  await tick();
  store.event({
    ev: "error",
    op: "write_file",
    root: "workspace",
    path: "e.json",
    msg: "e.json changed on disk since it was read",
  });
  await assert.rejects(saving, /changed on disk/);
  assert.equal(doc.conflict, "Changed on disk");
  assert.equal(conflicts, 1);
  const reloading = doc.reload();
  store.event({
    ev: "file",
    tag: "doc:workspace:e.json",
    text: '{"n":7}',
    hash: "h2",
  });
  await reloading;
  assert.equal(doc.value.n, 7);
  assert.equal(doc.dirty, false);
  assert.equal(doc.conflict, "");
  assert.equal(doc.undoLabel, "change on disk"); // the disk's text is one undo step
  assert.equal(doc.undo(), true);
  assert.equal(doc.value.n, 2);
  doc.close();
});

test("with two saves in flight a failed one is matched by its path, not by its order", async () => {
  const first = await opened("p.json", '{"n":1}'),
    second = await opened("q.json", '{"n":1}');
  first.edit((v) => void (v.n = 2));
  second.edit((v) => void (v.n = 2));
  const firstSaving = first.save(),
    secondSaving = second.save();
  await tick();
  store.event({
    ev: "error",
    op: "write_file",
    root: "workspace",
    path: "q.json",
    msg: "disk full",
  });
  await assert.rejects(secondSaving, /disk full/);
  store.event({
    ev: "file_saved",
    root: "workspace",
    path: "p.json",
    hash: "h-p",
  });
  await firstSaving;
  assert.equal(first.dirty, false);
  assert.equal(second.dirty, true);
  first.close();
  second.close();
});

test("a failed read rejects the open of its own path only", async () => {
  const other = store.open(at("other.json"), codec),
    present = store.open(at("here.json"), codec);
  store.event({
    ev: "error",
    op: "read_file",
    root: "workspace",
    path: "here.json",
    tag: "doc:workspace:here.json",
    msg: "here.json: binary",
  });
  await assert.rejects(present, /binary/);
  store.event({
    ev: "file",
    tag: "doc:workspace:other.json",
    text: '{"n":1}',
    hash: "h1",
  });
  (await other).close();
});

test("overwrite keeps the model and saves it over the changed file", async () => {
  const doc = await opened("f.json", '{"n":1}');
  doc.edit((v) => void (v.n = 2));
  const overwriting = doc.overwrite();
  store.event({
    ev: "file",
    tag: "doc:workspace:f.json",
    text: '{"n":5}',
    hash: "h-disk",
  });
  await tick();
  assert.equal(doc.value.n, 2);
  assert.deepEqual([last("write_file").text, last("write_file").base], ['{"n":2}', "h-disk"]);
  store.event({
    ev: "file_saved",
    root: "workspace",
    path: "f.json",
    hash: "h-new",
  });
  await overwriting;
  doc.close();
});

test("a change on disk replaces a clean model and is a conflict for a dirty one", async () => {
  const doc = await opened("g.json", '{"n":1}', "h1");
  store.event({
    ev: "file_changed",
    root: "workspace",
    path: "g.json",
    hash: "h2",
  });
  assert.equal(last("read_file").tag, "doc:workspace:g.json");
  store.event({
    ev: "file",
    tag: "doc:workspace:g.json",
    text: '{"n":4}',
    hash: "h2",
  });
  await tick();
  assert.equal(doc.value.n, 4);
  doc.edit((v) => void (v.n = 6));
  store.event({
    ev: "file_changed",
    root: "workspace",
    path: "g.json",
    hash: "h3",
  });
  assert.equal(doc.conflict, "Changed on disk");
  assert.equal(doc.value.n, 6);
  doc.close();
});

test("a file the codec refuses rejects the open with the codec's message", async () => {
  const pending = store.open(at("h.json"), codec);
  store.event({
    ev: "file",
    tag: "doc:workspace:h.json",
    text: "not json",
    hash: "h",
  });
  await assert.rejects(pending, SyntaxError);
  const missing = store.open(at("gone.json"), codec);
  store.event({
    ev: "error",
    op: "read_file",
    root: "workspace",
    path: "gone.json",
    tag: "doc:workspace:gone.json",
    msg: "file not found in the workspace: gone.json",
  });
  await assert.rejects(missing, /file not found/);
});

test("the watched paths of every owner are merged into one watch_files per root", () => {
  store.setWatch("code", "workspace", ["x.py"]);
  assert.deepEqual(last("watch_files").paths.includes("x.py"), true);
  store.setWatch("docs", "workspace", ["y.json"]);
  assert.deepEqual(new Set(last("watch_files").paths), new Set(["x.py", "y.json"]));
  store.setWatch("code", "workspace", []);
  assert.deepEqual(last("watch_files").paths, ["y.json"]);
});

test("a watched path carries the hash its owners hold, or an unmatched one if they differ", () => {
  store.setWatch("code", "workspace", ["x.py", "y.json", "z.txt"], undefined, {
    "x.py": "h1",
    "y.json": "h2",
  });
  store.setWatch("docs", "workspace", ["y.json"], undefined, {
    "y.json": "other",
  });
  assert.deepEqual(last("watch_files").hashes, { "x.py": "h1", "y.json": "" });
  store.setWatch("docs", "workspace", [], undefined, {});
  store.setWatch("code", "workspace", [], undefined, {});
});

test("the last user to close a document releases it, so the next open reads again", async () => {
  const first = await opened("r.json", '{"n":1}'),
    second = await store.open(at("r.json"), codec);
  assert.equal(first, second);
  first.close(); // one user is left
  assert.equal(await store.open(at("r.json"), codec), first);
  second.close();
  first.close(); // the third and last close
  const before = sent.length,
    reopened = store.open(at("r.json"), codec);
  assert.equal(sent.slice(before).filter((op) => op.op === "read_file").length, 1);
  store.event({
    ev: "file",
    tag: "doc:workspace:r.json",
    text: '{"n":9}',
    hash: "h9",
  });
  const fresh = await reopened;
  assert.notEqual(fresh, first);
  assert.equal(fresh.value.n, 9);
  fresh.close();
  assert.equal(last("watch_files").paths.includes("r.json"), false);
});

test("edits with one merge key in a row are one undo step", async () => {
  const doc = await opened("m.json", '{"n":1}');
  doc.edit((v) => void (v.n = 2), "type", "typing");
  doc.edit((v) => void (v.n = 3), "type", "typing");
  doc.edit((v) => void (v.n = 4), "other");
  assert.equal(doc.undoSteps.length, 2);
  doc.undo();
  assert.equal(doc.value.n, 3);
  doc.undo();
  assert.equal(doc.value.n, 1);
  doc.close();
});

test("setText follows a live text without an undo step", async () => {
  const doc = await opened("s.json", '{"n":1}');
  doc.setText('{"n":5}');
  assert.equal(doc.dirty, true);
  assert.equal(doc.undo(), false);
  doc.close();
});

test("a codec's transport reads and saves instead of the host ops", async () => {
  const calls = [],
    transport = {
      read: async (path) => (
        calls.push(["read", path]),
        { text: '{"n":1}', hash: "t1", outputs: 7 }
      ),
      write: async (path, text, base) => (calls.push(["write", path, text, base]), { hash: "t2" }),
    },
    before = sent.length,
    doc = await store.open(at("t.json"), { ...codec, transport });
  assert.equal(doc.read.outputs, 7);
  doc.edit((v) => void (v.n = 2));
  await doc.save();
  assert.deepEqual(calls.at(-1), ["write", "t.json", '{"n":2}', "t1"]);
  assert.equal(doc.hash, "t2");
  assert.equal(
    sent.slice(before).some((op) => op.op === "read_file" || op.op === "write_file"),
    false,
  );
  doc.close();
});

test("saves of one document queue: the second is based on the first one's answer", async () => {
  const bases = [];
  let release;
  const held = new Promise((resolve) => (release = resolve)),
    transport = {
      read: async () => ({ text: '{"n":1}', hash: "b0" }),
      write: async (path, text, base) => {
        bases.push(base);
        if (bases.length === 1) await held; // the first answer is still on its way
        return { hash: `b${bases.length}` };
      },
    },
    doc = await store.open(at("q2.json"), { ...codec, transport });
  doc.edit((v) => void (v.n = 2));
  const first = doc.save();
  await tick();
  doc.edit((v) => void (v.n = 3));
  const second = doc.save();
  await tick();
  assert.deepEqual(bases, ["b0"]); // the second waits for the first's answer
  release();
  await Promise.all([first, second]);
  assert.deepEqual(bases, ["b0", "b1"]);
  assert.equal(doc.dirty, false);
  doc.close();
});

test("autosave saves after the idle time: not while postponed, not on a conflict", async () => {
  let wrote = 0,
    postponed = true;
  const transport = {
      read: async () => ({ text: '{"n":1}', hash: "a0" }),
      write: async () => (wrote++, { hash: `a${wrote}` }),
    },
    doc = await store.open(
      at("auto.json"),
      { ...codec, transport },
      {
        autosave: 30,
        postpone: () => postponed,
      },
    );
  doc.edit((v) => void (v.n = 2));
  await new Promise((r) => setTimeout(r, 60));
  assert.equal(wrote, 0); // postponed: the owner is being typed into
  postponed = false;
  await new Promise((r) => setTimeout(r, 1100));
  assert.equal(wrote, 1);
  assert.equal(doc.dirty, false);
  doc.setConflict("Changed on disk");
  doc.edit((v) => void (v.n = 3));
  await new Promise((r) => setTimeout(r, 60));
  assert.equal(wrote, 1); // a conflict holds the autosave
  doc.setAutosave(0);
  doc.close();
});

test("a refused autosave is reported as a failure event", async () => {
  const transport = {
      read: async () => ({ text: '{"n":1}', hash: "f0" }),
      write: async () => Promise.reject(new Error("disk full")),
    },
    doc = await store.open(at("fail.json"), { ...codec, transport }, { autosave: 10 });
  let heard = "";
  doc.on("failure", (d) => (heard = d.failure));
  doc.edit((v) => void (v.n = 2));
  await new Promise((r) => setTimeout(r, 60));
  assert.equal(heard, "disk full");
  doc.setAutosave(0);
  doc.close();
});

test("a file that changes while it is being read is taken once the document exists", async () => {
  let release,
    reads = 0;
  const held = new Promise((resolve) => (release = resolve)),
    transport = {
      read: async () => {
        reads++;
        if (reads === 1) await held; // the first read is answered after the change
        return { text: `{"n":${reads}}`, hash: `w${reads}` };
      },
      write: async () => ({}),
    },
    pending = store.open(at("w.json"), { ...codec, transport });
  assert.equal(last("watch_files").paths.includes("w.json"), true); // watched before the read ends
  store.event({
    ev: "file_changed",
    root: "workspace",
    path: "w.json",
    hash: "w2",
  });
  release();
  const doc = await pending;
  await tick();
  assert.equal(doc.value.n, 2); // the second read took the newer text
  assert.equal(doc.conflict, "");
  doc.close();
});

test("a forced save writes a document whose text did not change", async () => {
  const writes = [],
    transport = {
      read: async () => ({ text: '{"n":1}', hash: "z0" }),
      write: async (path, text, base) => (writes.push(base), { hash: `z${writes.length}` }),
    },
    doc = await store.open(at("z.json"), { ...codec, transport });
  await doc.save();
  assert.equal(writes.length, 0); // clean: nothing to write
  await doc.save(true);
  assert.deepEqual(writes, ["z0"]);
  doc.close();
});

const ssh = { kind: "ssh", host: "alpha" };
const targetAt = (path) => ({ root: "target", path, target: ssh });

test("one model per root: the same path in the workspace and the target are two", async () => {
  const mine = await opened("same.json", '{"n":1}'),
    pending = store.open(targetAt("same.json"), codec);
  assert.deepEqual(
    [last("read_file").root, last("read_file").target, last("read_file").tag],
    ["target", ssh, "doc:target:same.json"],
  );
  store.event({
    ev: "file",
    tag: "doc:target:same.json",
    text: '{"n":2}',
    hash: "ht",
  });
  const theirs = await pending;
  assert.notEqual(mine, theirs);
  assert.deepEqual(
    [theirs.root, mine.root, theirs.value.n, mine.value.n],
    ["target", "workspace", 2, 1],
  );
  mine.close();
  theirs.close();
});

test("a target document is read, saved and watched with its root and target", async () => {
  const pending = store.open(targetAt("w/t.json"), codec);
  assert.deepEqual(last("watch_files"), {
    op: "watch_files",
    root: "target",
    target: ssh,
    paths: ["w/t.json"],
  });
  store.event({
    ev: "file",
    tag: "doc:target:w/t.json",
    text: '{"n":1}',
    hash: "h1",
  });
  const doc = await pending;
  doc.edit((v) => void (v.n = 2));
  const saving = doc.save();
  await tick(); // a save starts when the one before it has answered
  assert.deepEqual(
    [last("write_file").root, last("write_file").target, last("write_file").path],
    ["target", ssh, "w/t.json"],
  );
  store.event({
    ev: "file_saved",
    root: "target",
    path: "w/t.json",
    hash: "h2",
  });
  await saving;
  // a change event of the same path in the other root is not this document's
  store.event({
    ev: "file_changed",
    root: "workspace",
    path: "w/t.json",
    hash: "other",
  });
  assert.equal(doc.hash, "h2");
  store.event({
    ev: "file_changed",
    root: "target",
    path: "w/t.json",
    hash: "h3",
  });
  assert.deepEqual(
    [last("read_file").root, last("read_file").tag],
    ["target", "doc:target:w/t.json"],
  );
  store.event({
    ev: "file",
    tag: "doc:target:w/t.json",
    text: '{"n":8}',
    hash: "h3",
  });
  await tick();
  assert.equal(doc.value.n, 8);
  doc.close();
  assert.deepEqual(last("watch_files").paths, []);
});

test("an untitled document edits and undoes, never saves itself and sends nothing", async () => {
  const before = sent.length,
    doc = store.untitled(codec, '{"n":1}');
  assert.ok(doc.untitled && !doc.dirty);
  doc.setAutosave(1);
  doc.edit((value) => void (value.n = 2));
  assert.ok(doc.dirty);
  await new Promise((resolve) => setTimeout(resolve, 20)); // past the autosave time
  assert.equal(doc.failure, ""); // no autosave was tried
  await assert.rejects(doc.save(), /no file yet/);
  doc.undo();
  assert.deepEqual(doc.value, { n: 1 });
  assert.equal(sent.length, before); // nothing went to the host
  doc.close();
});

test("undo(since) stops at a mark; forgetSince closes the steps after it", async () => {
  const doc = await opened("mark.json", '{"a":0,"b":0}');
  doc.edit((v) => void (v.a = 1), "before");
  const since = doc.mark();
  doc.edit((v) => void (v.b = 1), "one");
  doc.edit((v) => void (v.b = 2), "two");
  assert.equal(doc.undo(since), true);
  assert.equal(doc.undo(since), true);
  assert.equal(doc.undo(since), false); // "before" is out of reach
  assert.equal(doc.value.a, 1);
  doc.redo();
  doc.redo();
  doc.undo(since);
  assert.equal(doc.redoSteps.length, 1);
  // the older step keeps the closed edits: its text takes `b` from the text now
  doc.forgetSince(since, (text, was, now) => {
    assert.equal(was, '{"a":1,"b":0}');
    assert.equal(now, '{"a":1,"b":1}');
    return JSON.stringify({ ...JSON.parse(text), b: JSON.parse(now).b });
  });
  assert.equal(doc.redo(), false);
  assert.equal(doc.undoLabel, "before");
  doc.undo();
  assert.deepEqual(doc.value, { a: 0, b: 1 }); // "before" is undone, the closed edit is kept
  assert.equal(doc.undo(), false);
});

test("held joins the document open or being read and never reads a second one", async () => {
  assert.equal(store.held(at("held.json")), null);
  const pending = store.open(at("held.json"), codec),
    reads = sent.filter((op) => op.op === "read_file").length,
    joined = store.held(at("held.json"));
  assert.notEqual(joined, null);
  store.event({
    ev: "file",
    tag: "doc:workspace:held.json",
    text: '{"n":1}',
    hash: "h1",
  });
  const doc = await pending;
  assert.equal(await joined, doc);
  assert.equal(await store.held(at("held.json")), doc);
  assert.equal(sent.filter((op) => op.op === "read_file").length, reads);
  doc.close();
  doc.close();
  doc.close(); // the opener's use and the two joined ones: the last close releases it
  assert.equal(store.held(at("held.json")), null);
});
