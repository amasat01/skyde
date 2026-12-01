// The page's end of the bus (docs/PLUGINS.md): the ops that declare, publish and follow topics,
// the decoding of the binary frame that carries an array value, and the delivery of messages to
// their callbacks once per animation frame. Pure apart from the `send` and `frame` hooks it is
// given, so it runs under node. Used through plugins.js (`host.bus`) and net.js (`decodeFrame`).

const ARRAYS = {
  f32: Float32Array,
  f64: Float64Array,
  i32: Int32Array,
  i64: BigInt64Array,
  u8: Uint8Array,
};

/**
 * Decode a binary bus frame (u32 LE header length, JSON header, raw little-endian bytes) into the
 * `bus` event it stands for: the header fields plus `value`, a typed array of `shape`.
 */
export function decodeFrame(buffer) {
  const head = new DataView(buffer).getUint32(0, true),
    header = JSON.parse(new TextDecoder().decode(new Uint8Array(buffer, 4, head))),
    type = ARRAYS[header.dtype];
  if (!type) throw new Error(`bus frame of ${header.topic}: unknown dtype ${header.dtype}`);
  const { dtype, shape, ...rest } = header;
  // slice: a typed array needs its bytes aligned, and the payload starts after the header
  return { ...rest, value: Object.assign(new type(buffer.slice(4 + head)), { dtype, shape }) };
}

/**
 * The bus client. `send(op)` writes to the socket; `frame(fn)` runs `fn` before the next paint.
 * `subscribe` hands a callback the newest message of a `latest` topic, or the list of messages
 * since the last frame of a `since_last_render` topic.
 */
export function createBus(send, frame) {
  const topics = new Map(); // topic -> {mode, fns: Set, queue: [], scheduled}

  function deliver(entry) {
    entry.scheduled = false;
    const queue = entry.queue.splice(0),
      out = entry.mode === "latest" ? queue.at(-1) : queue;
    for (const fn of [...entry.fns]) fn(out);
  }

  return {
    declare: (plugin, topic, type) => send({ op: "bus_declare", plugin, topic, type }),
    publish: (plugin, topic, value) => send({ op: "bus_publish", plugin, topic, value }),

    /** Follow `topic` in `mode`; returns the function that stops. One mode per topic per page. */
    subscribe(topic, mode, fn) {
      let entry = topics.get(topic);
      if (entry && entry.mode !== mode)
        throw new Error(`bus topic ${topic} is already followed in mode ${entry.mode}`);
      if (!entry) {
        entry = { mode, fns: new Set(), queue: [], scheduled: false };
        topics.set(topic, entry);
        send({ op: "bus_subscribe", topic, mode });
      }
      entry.fns.add(fn);
      return () => {
        entry.fns.delete(fn);
        if (entry.fns.size) return;
        topics.delete(topic);
        send({ op: "bus_unsubscribe", topic });
      };
    },

    /** A new socket: tell the host every followed topic again (it forgot the old socket's). */
    hello() {
      for (const [topic, { mode }] of topics) send({ op: "bus_subscribe", topic, mode });
    },

    /** Take a `bus` event from the socket; it is delivered at the next frame. */
    event(ev) {
      const entry = topics.get(ev.topic);
      if (!entry) return;
      if (entry.mode === "latest") entry.queue.length = 0;
      entry.queue.push(ev);
      if (!entry.scheduled) {
        entry.scheduled = true;
        frame(() => deliver(entry));
      }
    },
  };
}
