// The document store: one model per file, shared by every view and tool that opens it. A file's
// address is `{root, path, target?}`: the Explorer root it lives in (the workspace, or the target
// folder on the kernel's host, which needs its `target`) and its path there. A
// document holds the parsed value of a file (through the codec of its file kind: `parse(text)`
// and `serialise(value)`), an undo history of serialised texts, and the file's hash for a save.
// Files are read and written through a transport: by default the host ops `read_file` and
// `write_file` with the address's root and target (the code editor uses the same ones), or the
// `transport` a codec brings (the deck is read with its outputs, and saved, through the slides
// service; it serves the workspace's deck only). Either way a save is refused
// as a conflict when the file changed on disk since it was read, the saves of one document run
// one after another, and a document may save itself after an idle time (autosave). Also merges
// the watched paths of every owner (the code editor, this store) into the one `watch_files` set
// the host keeps per root. Wired by main.js with `init`.

const UNDO_LIMIT = 100; // undo steps kept per document
const POSTPONE_MS = 1000; // wait before an autosave that `postpone` put off asks again

let send; // (op) -> bool, the host socket's
/**
 * Where a file lives: `root` as the Explorer names it, `path` as that root lists it, and for the
 * target root the `target` the host needs to reach the machine.
 * @typedef {{root: string, path: string, target?: object}} Address
 */
/** @type {Map<string, Doc>} */
const docs = new Map(); // key of an address -> its document
/** @type {Map<string, Promise<Doc>>} */
const opening = new Map(); // key -> the read that makes the document, until it is answered
const changedWhileOpening = new Map(); // key -> the newest hash the watch reported before the read
/** @type {Set<(doc: Doc) => boolean>} */
const takers = new Set(); // owners told of each document the store makes
const addresses = new Map(); // key -> the address of every document open or being read

/** The map key of a file: one model lives per root and path. */
export const keyOf = (rootName, path) => `${rootName}:${path}`;

/** Hand the store the socket's `send(op)`. */
export function init(hooks) {
  ({ send } = hooks);
}

// --- the host transport: a request is answered by the event that names its root and path

const reading = []; // {key, resolve, reject} of reads not answered yet, oldest first
const writing = []; // the same for saves

function ask(waiters, op) {
  return new Promise((resolve, reject) => {
    waiters.push({ key: keyOf(op.root, op.path), resolve, reject });
    if (!send(op)) {
      waiters.pop();
      reject(new Error("the host is not connected"));
    }
  });
}

/** Take the oldest waiter for `key` out of `waiters`; undefined when none waits. */
function takeWaiter(waiters, key) {
  const at = waiters.findIndex((w) => w.key === key);
  return at < 0 ? undefined : waiters.splice(at, 1)[0];
}

const CHANGED_ON_DISK = /changed on disk/;

/**
 * Reads and writes of a file kind. `read(path)` resolves `{text, hash, ...}` (the answer is kept
 * as `doc.read`, extras included); `write(path, text, base)` resolves `{hash}`. A write refused
 * because the file changed rejects with an error whose `conflict` is true.
 * @typedef {{read(path: string): Promise<any>, write(path: string, text: string, base: any):
 *   Promise<{hash: any}>}} Transport
 */
/**
 * The host's file ops for `address`. The target root's ops carry its `target`.
 * @param {Address} address
 * @returns {Transport}
 */
function hostTransport({ root, target }) {
  const where = { root, ...(target ? { target } : {}) };
  return {
    read: (path) =>
      ask(reading, { op: "read_file", ...where, path, tag: `doc:${keyOf(root, path)}` }),
    write: (path, text, base) => ask(writing, { op: "write_file", ...where, path, text, base }),
  };
}

/** Save every open document with unsaved changes; resolves when all are written. */
export async function saveAll() {
  for (const doc of docs.values()) if (doc.dirty) await doc.save();
}

/** Write the new file at `address`; rejects with `conflict` true when it already exists. */
export const create = (address, text) => hostTransport(address).write(address.path, text, null);

// --- watches: the host keeps one watched set per root, so owners' paths are merged here

const wanted = new Map(); // "owner|root" -> {root, paths, target}
const watching = new Set(); // the roots the host is told to watch
const watchedRoots = new Set(); // every root a document of this store lived in

/**
 * The hash per path the host should start each watch from: what the owners hold. Owners that
 * hold different versions of a path cannot all be current, so the path gets "", a hash no file
 * has: the host then reports the file as changed and a stale owner is never left without it.
 */
function heldHashes(mine) {
  const merged = {};
  for (const { hashes } of mine)
    for (const [path, hash] of Object.entries(hashes))
      merged[path] = path in merged && merged[path] !== hash ? "" : hash;
  return merged;
}

function sendWatch(rootName) {
  const mine = [...wanted.values()].filter((w) => w.root === rootName),
    paths = [...new Set(mine.flatMap((w) => w.paths))],
    target = mine.find((w) => w.target)?.target,
    hashes = heldHashes(mine);
  if (!paths.length && !watching.has(rootName)) return;
  send({
    op: "watch_files",
    root: rootName,
    ...(target ? { target } : {}),
    paths,
    ...(Object.keys(hashes).length ? { hashes } : {}),
  });
  watching[paths.length ? "add" : "delete"](rootName);
}

/**
 * Set the paths `owner` wants watched in `rootName` (`target` is what a host root needs).
 * `hashes` maps a path to the hash of the version the owner holds (none while it has not read it).
 */
export function setWatch(owner, rootName, paths, target, hashes = {}) {
  wanted.set(`${owner}|${rootName}`, { root: rootName, paths, target, hashes });
  sendWatch(rootName);
}

/** Tell the host every watched set again (it forgets them on a new connection or workspace). */
export function resync() {
  for (const rootName of new Set([...wanted.values()].map((w) => w.root))) sendWatch(rootName);
}

// --- documents

// the transport of a document that has no file yet: there is nothing to read or write
const noFile = () =>
  Promise.reject(new Error("this document has no file yet: its first save chooses one"));
const NO_FILE = { read: noFile, write: noFile };

/**
 * One file's model. Get it from `open` (or `untitled`); never construct it. Events: "change" (a
 * new value, or a save), "conflict" (the file and the model disagree: see `conflict`), "failure"
 * (an autosave was refused: see `failure`).
 */
class Doc {
  constructor(address, codec, read, options) {
    this.address = address;
    /** The Explorer root and the path in it: the file's identity. */
    this.root = address.root;
    this.path = address.path;
    this.codec = codec;
    this.transport = codec.transport ?? hostTransport(address);
    this.hash = read.hash;
    /** What the transport last read, with the extras it adds to `text` and `hash`. */
    this.read = read;
    this.savedText = read.text;
    this.version = 0;
    /** The reason the file and this model disagree ("" when they do not). */
    this.conflict = "";
    /** The reason the last autosave failed ("" when it did not). */
    this.failure = "";
    this.users = 0; // opens not yet closed
    this.undoSteps = []; // {text, label}, newest last
    this.redoSteps = [];
    this.merging = null; // the merge key of the last edit
    this.queue = Promise.resolve(); // the save in progress: the next one starts when it ends
    this.autosave = options.autosave ?? 0;
    this.postpone = options.postpone;
    this.timer = undefined;
    this.listeners = { change: new Set(), conflict: new Set(), failure: new Set() };
    this.text = read.text;
    this.value = codec.parse(read.text);
  }

  /** True for a document with no file yet (made by `untitled`): it never saves itself. */
  get untitled() {
    return this.transport === NO_FILE;
  }

  /** True when the model differs from what was last read or saved. */
  get dirty() {
    return this.text !== this.savedText;
  }

  /** The label of the step `undo` would take back, or "" when there is none. */
  get undoLabel() {
    return this.undoSteps.at(-1)?.label ?? "";
  }

  /** Listen to "change", "conflict" or "failure"; returns the function to stop. */
  on(event, fn) {
    this.listeners[event].add(fn);
    return () => this.listeners[event].delete(fn);
  }

  emit(event) {
    for (const fn of [...this.listeners[event]]) fn(this);
  }

  /**
   * Replace the model by the text `text`; a text that does not parse throws and changes nothing.
   * No undo step is taken: this is how a view hands in a text it keeps live (see `edit`).
   */
  setText(text) {
    const value = this.codec.parse(text);
    this.value = value;
    this.text = text;
    this.version++;
    this.changed();
  }

  changed() {
    this.emit("change");
    this.plan();
  }

  /**
   * One undo step: `fn` gets a copy of the value and changes it (or returns the new value); the
   * result is serialised and parsed again, so the model always holds what a save would write.
   * `label` names the step; edits in a row with the same `merge` key share one step (typing,
   * dragging). Returns false (no step) when nothing changed.
   */
  edit(fn, label = "", merge = null) {
    const draft = structuredClone(this.value),
      text = this.codec.serialise(fn(draft) ?? draft);
    if (text === this.text) return false;
    if (!merge || merge !== this.merging) this.pushUndo(this.undoSteps, this.text, label);
    this.merging = merge;
    this.redoSteps.length = 0;
    this.setText(text);
    return true;
  }

  pushUndo(steps, text, label) {
    steps.push({ text, label });
    steps.splice(0, steps.length - UNDO_LIMIT);
  }

  /**
   * A position in the undo history, for `undo(since)` and `forgetSince`: the newest step now and
   * the text now.
   */
  mark() {
    return { top: this.undoSteps.at(-1) ?? null, text: this.text };
  }

  /**
   * Take back the last step; false when there is none. With `since` (a `mark`), only steps taken
   * after that mark can be taken back: the history before it is out of reach.
   */
  undo(since) {
    if (since && (this.undoSteps.at(-1) ?? null) === since.top) return false;
    return this.travel(this.undoSteps, this.redoSteps);
  }

  /**
   * Close the history taken since `since` (a `mark`): its undo steps and every redo step are
   * dropped, the edits stay in the text. The steps from before the mark are snapshots that lack
   * those edits, so each one's text becomes `carry(stepText, textAtMark, textNow)`: undoing it
   * then takes back its own edit and keeps the closed ones. A step that the history limit already
   * dropped counts as older than the mark.
   */
  forgetSince(since, carry) {
    this.undoSteps.length = since.top ? this.undoSteps.indexOf(since.top) + 1 : 0;
    this.redoSteps.length = 0;
    this.merging = null;
    for (const step of this.undoSteps) step.text = carry(step.text, since.text, this.text);
  }

  /** Redo the last undone step; false when there is none. */
  redo() {
    return this.travel(this.redoSteps, this.undoSteps);
  }

  travel(from, to) {
    const step = from.pop();
    if (!step) return false;
    this.pushUndo(to, this.text, step.label);
    this.merging = null;
    this.setText(step.text);
    return true;
  }

  /**
   * Write the model to its file with the hash it was read at. Saves queue: each one starts when
   * the previous has answered, because the hash it needs is in that answer. Resolves when written;
   * rejects with the transport's reason. A file that changed on disk meanwhile is a "conflict"
   * (see `reload` and `overwrite`). `force` writes even when the text did not change: a
   * transport may persist more than the text (a deck's outputs).
   */
  save(force = false) {
    const run = this.queue.then(() => this.put(force));
    this.queue = run.catch(() => {});
    return run;
  }

  async put(force) {
    if (!this.dirty && !force) return;
    const text = this.text;
    try {
      const { hash } = await this.transport.write(this.path, text, this.hash);
      this.hash = hash;
      this.savedText = text; // an edit made while the answer was on its way stays unsaved
      this.failure = "";
      this.setConflict("");
      this.changed();
    } catch (e) {
      if (e.conflict) this.setConflict("Changed on disk");
      throw e;
    }
  }

  /**
   * Take the file's text from disk as one undo step (the step brings the model's text back) and
   * drop this model's unsaved difference. Resolves when taken; a text the codec refuses is a
   * "conflict" with its message.
   */
  async reload() {
    this.take(await this.transport.read(this.path));
  }

  /** Keep this model's text and save it over the file that changed. */
  async overwrite() {
    try {
      const read = await this.transport.read(this.path);
      this.hash = read.hash; // the disk's hash is the new base; the text stays the user's
      this.setConflict("");
      await this.save();
    } catch (e) {
      this.setConflict(e.message);
    }
  }

  take(read) {
    try {
      this.codec.parse(read.text); // a text the codec refuses changes nothing
      if (read.text !== this.text) {
        this.pushUndo(this.undoSteps, this.text, "change on disk");
        this.redoSteps.length = 0;
      }
      this.hash = read.hash;
      this.read = read;
      this.savedText = read.text;
      this.merging = null;
      this.setConflict("");
      this.setText(read.text);
    } catch (e) {
      this.setConflict(e.message);
    }
  }

  setConflict(reason) {
    this.conflict = reason;
    if (reason) this.emit("conflict");
    else this.plan();
  }

  /** Set the idle time in ms after which an edit saves itself (0: autosave off). */
  setAutosave(ms) {
    this.autosave = ms;
    this.plan();
  }

  // (Re)start the autosave timer: it runs while there is something to save and no conflict.
  plan() {
    clearTimeout(this.timer);
    if (this.autosave && this.dirty && !this.conflict && !this.untitled)
      this.timer = setTimeout(() => this.autoRun(), this.autosave);
  }

  autoRun() {
    if (!this.dirty || this.conflict) return;
    if (this.postpone?.()) {
      this.timer = setTimeout(() => this.autoRun(), POSTPONE_MS);
      return;
    }
    this.save().catch((e) => {
      this.failure = e.message;
      this.emit("failure");
    });
  }

  /** Release this use of the document; the last user to close it makes the next `open` read. */
  close() {
    if (--this.users > 0) return;
    clearTimeout(this.timer);
    docs.delete(keyOf(this.root, this.path));
    addresses.delete(keyOf(this.root, this.path));
    watchOpen();
  }
}

// The watch covers the documents being read too: a change between the read and the watch would
// otherwise never be reported. A root left without documents gets an empty set.
function watchOpen() {
  for (const { root } of addresses.values()) watchedRoots.add(root);
  for (const rootName of watchedRoots) {
    const mine = [...addresses.values()].filter((a) => a.root === rootName);
    setWatch(
      "docs",
      rootName,
      mine.map((a) => a.path),
      mine.find((a) => a.target)?.target,
      Object.fromEntries(
        mine.flatMap((a) => {
          const hash = docs.get(keyOf(a.root, a.path))?.hash;
          return typeof hash === "string" ? [[a.path, hash]] : [];
        }),
      ),
    );
  }
}

/**
 * The shared document of the file at `address`, read on first use. `codec` is the file kind's
 * `{parse(text), serialise(value), transport?}`; a file that does not parse rejects with the
 * codec's message. Every open must be closed. `options` apply to the first open of a file:
 * `autosave` (ms of idle after an edit before the document saves itself) and `postpone` (a
 * function that returns true while a save would be unwelcome, e.g. while its owner is being typed
 * into).
 * @param {Address} address
 * @param {{parse(text: string): any, serialise(value: any): string, transport?: Transport}} codec
 * @param {{autosave?: number, postpone?: () => boolean}} [options]
 * @returns {Promise<Doc>}
 */
export function open(address, codec, options = {}) {
  const key = keyOf(address.root, address.path),
    known = docs.get(key);
  if (known) {
    known.users++;
    return Promise.resolve(known);
  }
  // a second open while the first still reads shares its answer: one model per file
  let made = opening.get(key);
  if (!made) {
    made = (codec.transport ?? hostTransport(address)).read(address.path).then(
      (read) => {
        const doc = new Doc(address, codec, read, options);
        docs.set(key, doc);
        for (const take of takers) if (take(doc)) doc.users++;
        opening.delete(key);
        const seen = changedWhileOpening.get(key);
        changedWhileOpening.delete(key);
        // the file moved on meanwhile
        if (seen !== undefined) onChanged({ ...address, hash: seen });
        return doc;
      },
      (e) => {
        opening.delete(key);
        addresses.delete(key);
        changedWhileOpening.delete(key);
        watchOpen();
        throw e;
      },
    );
    opening.set(key, made);
    addresses.set(key, address);
    watchOpen();
  }
  return made.then((doc) => (doc.users++, doc));
}

/**
 * Tell `fn(doc)` of every document the store makes from now on, before its opener gets it. An
 * owner that already shows the file by itself joins the document there: `fn` answers true when it
 * keeps a use of it, which it must close like an `open`'s.
 */
export function onOpened(fn) {
  takers.add(fn);
}

/**
 * The shared document of the file at `address` when the store holds one (open, or being read), as
 * a promise of it, else null: a view that only wants to show the file's text joins the model that
 * is there and never reads a second one. The use it takes must be closed like an `open`'s.
 * @param {Address} address
 * @returns {Promise<Doc> | null}
 */
export function held(address) {
  const key = keyOf(address.root, address.path),
    known = docs.get(key);
  if (known) {
    known.users++;
    return Promise.resolve(known);
  }
  return opening.get(key)?.then((doc) => (doc.users++, doc)) ?? null;
}

/**
 * A document with no file yet, starting from `text`: edits, undo and the unsaved state work as for
 * a file, and it never saves itself. Its owner writes it to a file on its first save and opens
 * that file as a document of its own; this one is then closed. Not shared: each call makes one.
 */
export function untitled(codec, text) {
  const doc = new Doc({ root: "", path: "" }, { ...codec, transport: NO_FILE }, { text }, {});
  doc.users = 1;
  return doc;
}

function onChanged(ev) {
  const key = keyOf(ev.root, ev.path),
    doc = docs.get(key);
  if (!doc && opening.has(key)) changedWhileOpening.set(key, ev.hash);
  if (!doc || ev.hash === doc.hash) return false;
  if (ev.hash === null)
    doc.hash = null; // deleted: a save writes the file again
  else if (doc.dirty) doc.setConflict("Changed on disk");
  else
    doc.transport
      .read(doc.path)
      .then((read) => {
        if (!doc.dirty) doc.take(read); // an edit made meanwhile keeps its text
      })
      .catch(() => {}); // the file is gone again or unreadable: the next change event tries again
  return true;
}

// the key a reply names: a read's tag carries it, the other replies carry root and path
const replyKey = (ev) => ev.tag?.slice("doc:".length) ?? keyOf(ev.root, ev.path);

function answer(waiters, ev, value) {
  const waiter = takeWaiter(waiters, replyKey(ev));
  if (waiter) waiter.resolve(value);
  return Boolean(waiter);
}

function refuse(waiters, ev) {
  const waiter = takeWaiter(waiters, replyKey(ev));
  const conflict = CHANGED_ON_DISK.test(ev.msg);
  if (waiter) waiter.reject(Object.assign(new Error(ev.msg), { conflict }));
  return Boolean(waiter);
}

/** Route a host event; true when it was the store's (a `doc:` read, save, watch or error). */
export function event(ev) {
  if (ev.ev === "file" && ev.tag?.startsWith("doc:"))
    return (answer(reading, { tag: ev.tag }, { text: ev.text, hash: ev.hash }), true);
  if (ev.ev === "file_saved") return answer(writing, ev, { hash: ev.hash });
  if (ev.ev === "file_changed") return onChanged(ev);
  if (ev.ev !== "error") return false;
  if (ev.op === "write_file") return refuse(writing, ev);
  return ev.op === "read_file" && ev.tag?.startsWith("doc:") && refuse(reading, ev);
}
