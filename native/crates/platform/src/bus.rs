//! The bus: typed topics that plugins, kernels and agents write and pages, services and agents
//! read.
//!
//! A topic has one writer (the first segment of its name), one type fixed by its declare, and a
//! host-stamped `{seq, t}` on every message. The newest message is kept, so a reader that
//! arrives later starts from it. Each reader picks a mode per topic: `latest` (one slot,
//! overwritten until it is taken) or `since_last_render` (a bounded queue that counts what it
//! dropped).

use std::collections::{BTreeMap, VecDeque};
use std::fmt::Write;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine;
use serde_json::{Value, json};
use skyde_core::error::{Error, Result};
use skyde_core::protocol::{BusType, events};
use tokio::sync::Notify;

use crate::pyrepr::{json_string, repr, repr_str};

/// Messages a `since_last_render` queue holds per topic and reader.
const MAX_MESSAGES: usize = 256;
/// Bytes it holds per topic and reader.
const MAX_BYTES: usize = 8 * 1024 * 1024;
/// Characters of a value's preview in the overview.
const PREVIEW_CHARS: usize = 80;
/// The array element types and their sizes in bytes (little-endian, C order).
const ITEM_SIZE: [(&str, usize); 5] = [("f32", 4), ("f64", 8), ("i32", 4), ("i64", 8), ("u8", 1)];
const TYPES: [&str; 3] = ["scalar", "table", "array"];

/// How a reader takes a topic's values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    /// One slot, overwritten until it is taken.
    Latest,
    /// A bounded queue of what arrived since the last take.
    SinceLastRender,
}

impl Mode {
    /// The mode named `name`.
    ///
    /// # Errors
    /// `name` is neither mode.
    pub(crate) fn parse(name: &str) -> Result<Self> {
        match name {
            "latest" => Ok(Self::Latest),
            "since_last_render" => Ok(Self::SinceLastRender),
            _ => Err(Error::refused(format!(
                "mode {} is none of latest, since_last_render",
                repr_str(name)
            ))),
        }
    }
}

/// An array value: its element type, shape and little-endian C-order bytes.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Array {
    dtype: String,
    shape: Vec<u64>,
    data: Vec<u8>,
}

impl Array {
    /// The array of `{dtype, shape, data: base64}`.
    fn from_json(value: &Value) -> Result<Self> {
        let members = value.as_object().filter(|members| {
            members.len() == 3
                && ["dtype", "shape", "data"]
                    .iter()
                    .all(|k| members.contains_key(*k))
        });
        let Some(members) = members else {
            return Err(Error::refused(
                "an array value is {dtype, shape, data: base64}",
            ));
        };
        let data = members["data"]
            .as_str()
            .and_then(|text| base64::engine::general_purpose::STANDARD.decode(text).ok())
            .ok_or_else(|| Error::refused("array data is not base64"))?;
        let shape: Option<Vec<u64>> = members["shape"]
            .as_array()
            .and_then(|items| items.iter().map(Value::as_u64).collect());
        let shape = shape
            .ok_or_else(|| Error::refused("array shape is a list of non-negative integers"))?;
        let dtype = members["dtype"].as_str().unwrap_or_default().to_owned();
        let Some((_, size)) = ITEM_SIZE.iter().find(|(name, _)| *name == dtype) else {
            let names: Vec<&str> = ITEM_SIZE.iter().map(|(name, _)| *name).collect();
            return Err(Error::refused(format!(
                "array dtype {} is none of {}",
                repr(&members["dtype"]),
                names.join(", ")
            )));
        };
        let expected = shape.iter().product::<u64>() * *size as u64;
        if data.len() as u64 != expected {
            return Err(Error::refused(format!(
                "array of {dtype} {shape:?} is {} bytes, expected {expected}",
                data.len()
            )));
        }
        Ok(Self { dtype, shape, data })
    }

    /// The `{dtype, shape, data: base64}` form used on JSON channels.
    fn to_json(&self) -> Value {
        json!({
            "dtype": self.dtype,
            "shape": self.shape,
            "data": base64::engine::general_purpose::STANDARD.encode(&self.data),
        })
    }
}

/// A published value.
#[derive(Debug, Clone)]
pub(crate) enum Content {
    /// A scalar or a table: plain JSON.
    Json(Value),
    /// An array, sent to pages as a binary frame.
    Array(Arc<Array>),
}

/// One published value; `dropped` is how many a queue discarded before this delivery.
#[derive(Debug, Clone)]
pub(crate) struct Message {
    pub(crate) topic: String,
    pub(crate) seq: u64,
    pub(crate) t: u64,
    pub(crate) value: Content,
    size: usize,
    pub(crate) dropped: u64,
}

impl Message {
    /// `{topic, seq, t, value}` with an array value in its base64 form (services, agents).
    pub(crate) fn to_json(&self) -> Value {
        let value = match &self.value {
            Content::Json(value) => value.clone(),
            Content::Array(array) => array.to_json(),
        };
        json!({"topic": self.topic, "seq": self.seq, "t": self.t, "value": value})
    }

    /// The JSON `bus` event of a scalar or table message.
    pub(crate) fn page_event(&self) -> Value {
        let mut event = self.to_json();
        event["ev"] = "bus".into();
        if self.dropped > 0 {
            event["dropped"] = self.dropped.into();
        }
        event
    }

    /// The binary page frame of an array message: a little-endian u32 header length, the compact
    /// JSON header `{ev, topic, seq, t, dtype, shape, dropped?}`, then the raw array bytes.
    pub(crate) fn frame(&self) -> Option<Vec<u8>> {
        let Content::Array(array) = &self.value else {
            return None;
        };
        let shape: Vec<String> = array.shape.iter().map(u64::to_string).collect();
        let mut header = format!(
            r#"{{"ev":"bus","topic":{},"seq":{},"t":{},"dtype":{},"shape":[{}]"#,
            json_string(&self.topic),
            self.seq,
            self.t,
            json_string(&array.dtype),
            shape.join(",")
        );
        if self.dropped > 0 {
            // writing to a String cannot fail
            let _ = write!(header, r#","dropped":{}"#, self.dropped);
        }
        header.push('}');
        let length = u32::try_from(header.len()).ok()?;
        let mut frame = length.to_le_bytes().to_vec();
        frame.extend_from_slice(header.as_bytes());
        frame.extend_from_slice(&array.data);
        Some(frame)
    }
}

/// A short text for a value: a scalar as written, a table or an array by its shape.
fn preview(value: &Content) -> String {
    let text = match value {
        Content::Array(array) => format!("{} {:?}", array.dtype, array.shape),
        Content::Json(Value::Object(table)) => {
            let rows = table["rows"].as_array().map_or(0, Vec::len);
            let names: Vec<&str> = table["columns"]
                .as_array()
                .map_or(&[][..], Vec::as_slice)
                .iter()
                .filter_map(Value::as_str)
                .collect();
            format!("{rows} rows: {}", names.join(", "))
        }
        Content::Json(Value::Bool(flag)) => if *flag { "True" } else { "False" }.to_owned(),
        Content::Json(Value::String(text)) => text.clone(),
        Content::Json(other) => other.to_string(),
    };
    text.chars().take(PREVIEW_CHARS).collect()
}

/// The value normalised for topic type `kind` (an array for `array`).
fn check_value(kind: &str, value: &Value) -> Result<Content> {
    match kind {
        "array" => Array::from_json(value).map(|array| Content::Array(Arc::new(array))),
        "scalar" if matches!(value, Value::Number(_) | Value::String(_) | Value::Bool(_)) => {
            Ok(Content::Json(value.clone()))
        }
        "scalar" => Err(Error::refused(
            "a scalar is a number, a string or a boolean",
        )),
        _ if is_table(value) => Ok(Content::Json(value.clone())),
        _ => Err(Error::refused(
            "a table is {columns: [str], rows: [[...]]} with one cell per column",
        )),
    }
}

fn is_table(value: &Value) -> bool {
    let Some(members) = value.as_object().filter(|members| members.len() == 2) else {
        return false;
    };
    let (Some(columns), Some(rows)) = (
        members.get("columns").and_then(Value::as_array),
        members.get("rows").and_then(Value::as_array),
    ) else {
        return false;
    };
    columns.iter().all(Value::is_string)
        && rows.iter().all(|row| {
            row.as_array()
                .is_some_and(|cells| cells.len() == columns.len())
        })
}

/// True for `<writer>/<name>[/<name>...]`: a lower-case writer, then names of `A-Za-z0-9_.-`.
fn is_topic(name: &str) -> bool {
    let mut parts = name.split('/');
    let writer = parts.next().unwrap_or_default();
    let mut letters = writer.chars();
    let names: Vec<&str> = parts.collect();
    letters.next().is_some_and(|c| c.is_ascii_lowercase())
        && letters.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && !names.is_empty()
        && names.iter().all(|part| {
            !part.is_empty()
                && part
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
        })
}

fn bad_name(topic: &str) -> Error {
    Error::refused(format!(
        "topic {}: names are <writer>/<name>, e.g. sample/level",
        repr_str(topic)
    ))
}

/// What the bus knows of a topic: its type, its last sequence number and its newest message.
struct Topic {
    kind: String,
    seq: u64,
    latest: Option<Message>,
}

/// The topics of one host and their readers.
pub(crate) struct BusHub {
    topics: Mutex<BTreeMap<String, Topic>>,
    readers: Mutex<Vec<Arc<Reader>>>,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // a poisoned lock only means another thread panicked mid-update: the data is still valid
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The host's clock in milliseconds.
pub(crate) fn now_ms() -> u64 {
    let since = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
}

impl BusHub {
    /// An empty bus.
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            topics: Mutex::default(),
            readers: Mutex::default(),
        })
    }

    fn check_writable(writer: &str, topic: &str) -> Result<()> {
        if !is_topic(topic) {
            return Err(bad_name(topic));
        }
        if topic.split('/').next() != Some(writer) {
            return Err(Error::refused(format!(
                "writer {} may not write {}: its topics start {writer}/",
                repr_str(writer),
                repr_str(topic)
            )));
        }
        Ok(())
    }

    /// Fix `topic`'s type; declaring it again with the same type changes nothing.
    ///
    /// # Errors
    /// The topic is not in `writer`'s namespace, the type is unknown or differs from the first.
    pub(crate) fn declare(&self, writer: &str, topic: &str, kind: &str) -> Result<()> {
        Self::check_writable(writer, topic)?;
        if !TYPES.contains(&kind) {
            return Err(Error::refused(format!(
                "topic {topic}: type {} is none of {}",
                repr_str(kind),
                TYPES.join(", ")
            )));
        }
        let new = {
            let mut topics = locked(&self.topics);
            let new = !topics.contains_key(topic);
            let known = topics.entry(topic.to_owned()).or_insert_with(|| Topic {
                kind: kind.to_owned(),
                seq: 0,
                latest: None,
            });
            if known.kind != kind {
                return Err(Error::refused(format!(
                    "topic {topic} is declared {}, not {kind}",
                    known.kind
                )));
            }
            new
        };
        if new {
            self.announce(topic);
        }
        Ok(())
    }

    /// Stamp and deliver `value` on a declared topic.
    ///
    /// # Errors
    /// The topic is not in `writer`'s namespace, not declared, or the value does not fit its type.
    pub(crate) fn publish(&self, writer: &str, topic: &str, value: &Value) -> Result<Message> {
        Self::check_writable(writer, topic)?;
        let message = {
            let mut topics = locked(&self.topics);
            let known = topics.get_mut(topic).ok_or_else(|| {
                Error::refused(format!(
                    "topic {topic} is not declared: declare its type first"
                ))
            })?;
            let content = check_value(&known.kind, value)?;
            let size = match &content {
                Content::Array(array) => array.data.len(),
                Content::Json(json) => json.to_string().len(),
            };
            known.seq += 1;
            let message = Message {
                topic: topic.to_owned(),
                seq: known.seq,
                t: now_ms(),
                value: content,
                size,
                dropped: 0,
            };
            known.latest = Some(message.clone());
            message
        };
        let readers: Vec<Arc<Reader>> = locked(&self.readers).clone();
        for reader in readers {
            reader.offer(&message);
        }
        self.announce(topic);
        Ok(message)
    }

    /// The newest message of `topic`.
    pub(crate) fn latest(&self, topic: &str) -> Option<Message> {
        locked(&self.topics).get(topic)?.latest.clone()
    }

    /// The topics as `{topic, type, seq}`, sorted by name.
    pub(crate) fn listing(&self) -> Value {
        let topics = locked(&self.topics);
        Value::Array(
            topics
                .iter()
                .map(|(name, known)| json!({"topic": name, "type": known.kind, "seq": known.seq}))
                .collect(),
        )
    }

    fn entry_of(name: &str, known: &Topic) -> events::BusTopic {
        let kind = match known.kind.as_str() {
            "table" => BusType::Table,
            "array" => BusType::Array,
            _ => BusType::Scalar,
        };
        events::BusTopic {
            topic: name.to_owned(),
            writer: name.split('/').next().unwrap_or_default().to_owned(),
            kind,
            seq: known.seq,
            t: known.latest.as_ref().map(|message| message.t),
            preview: known.latest.as_ref().map(|message| preview(&message.value)),
        }
    }

    /// The topics for a page: the host's clock and an entry per topic, by name.
    pub(crate) fn overview(&self) -> events::BusOverview {
        let topics = locked(&self.topics);
        events::BusOverview {
            now: now_ms(),
            topics: topics
                .iter()
                .map(|(name, known)| Self::entry_of(name, known))
                .collect(),
        }
    }

    /// Tell the readers that follow the overview that `name` appeared or got a value.
    fn announce(&self, name: &str) {
        let entry = locked(&self.topics)
            .get(name)
            .map(|known| Self::entry_of(name, known));
        let Some(entry) = entry else { return };
        let readers: Vec<Arc<Reader>> = locked(&self.readers).clone();
        for reader in readers {
            reader.note(&entry);
        }
    }

    /// A new reader, which the bus offers every message from now on.
    pub(crate) fn reader(self: &Arc<Self>) -> Arc<Reader> {
        let reader = Arc::new(Reader {
            bus: Arc::clone(self),
            state: Mutex::default(),
            wake: Notify::new(),
        });
        locked(&self.readers).push(Arc::clone(&reader));
        reader
    }
}

/// A reader's mode on one topic and what waits for it.
struct Subscription {
    topic: String,
    mode: Mode,
    queue: VecDeque<Message>,
    size: usize,
    dropped: u64,
}

#[derive(Default)]
struct ReaderState {
    subs: Vec<Subscription>,
    /// The page shows the topic overview: it is told of each topic that appears or gets a value.
    follow: bool,
    /// The newest overview entry per topic, in the order the topics first changed.
    notes: Vec<events::BusTopic>,
}

/// One consumer of the bus: a page socket, a service or an agent call.
pub(crate) struct Reader {
    bus: Arc<BusHub>,
    state: Mutex<ReaderState>,
    wake: Notify,
}

impl Reader {
    /// Wait until there is something to take.
    pub(crate) async fn woken(&self) {
        self.wake.notified().await;
    }

    /// Follow `topic` in `mode`; the newest message, if any, is delivered at once.
    ///
    /// # Errors
    /// The topic name is malformed.
    pub(crate) fn subscribe(&self, topic: &str, mode: Mode) -> Result<()> {
        if !is_topic(topic) {
            return Err(bad_name(topic));
        }
        let fresh = Subscription {
            topic: topic.to_owned(),
            mode,
            queue: VecDeque::new(),
            size: 0,
            dropped: 0,
        };
        {
            let mut state = locked(&self.state);
            match state.subs.iter_mut().find(|sub| sub.topic == topic) {
                Some(known) => *known = fresh,
                None => state.subs.push(fresh),
            }
        }
        if let Some(newest) = self.bus.latest(topic) {
            self.offer(&newest);
        }
        Ok(())
    }

    /// Stop following `topic` and discard what waited.
    pub(crate) fn unsubscribe(&self, topic: &str) {
        locked(&self.state).subs.retain(|sub| sub.topic != topic);
    }

    /// Leave the bus.
    pub(crate) fn close(self: &Arc<Self>) {
        locked(&self.state).subs.clear();
        locked(&self.bus.readers).retain(|reader| !Arc::ptr_eq(reader, self));
    }

    /// Queue `message` if this reader follows its topic: overwrite or append, bounded.
    fn offer(&self, message: &Message) {
        {
            let mut state = locked(&self.state);
            let Some(sub) = state.subs.iter_mut().find(|sub| sub.topic == message.topic) else {
                return;
            };
            if sub.mode == Mode::Latest {
                sub.queue.clear();
                sub.size = 0;
            }
            sub.queue.push_back(message.clone());
            sub.size += message.size;
            while sub.queue.len() > 1 && (sub.queue.len() > MAX_MESSAGES || sub.size > MAX_BYTES) {
                if let Some(old) = sub.queue.pop_front() {
                    sub.size -= old.size;
                }
                sub.dropped += 1;
            }
        }
        self.wake.notify_one();
    }

    fn note(&self, entry: &events::BusTopic) {
        {
            let mut state = locked(&self.state);
            if !state.follow {
                return;
            }
            match state
                .notes
                .iter_mut()
                .find(|note| note.topic == entry.topic)
            {
                Some(known) => *known = entry.clone(),
                None => state.notes.push(entry.clone()),
            }
        }
        self.wake.notify_one();
    }

    /// Follow (or stop following) the overview; what was noted before is forgotten.
    pub(crate) fn set_follow(&self, follow: bool) {
        let mut state = locked(&self.state);
        state.follow = follow;
        state.notes.clear();
    }

    /// The overview entries that changed since the last call.
    pub(crate) fn take_notes(&self) -> Vec<events::BusTopic> {
        std::mem::take(&mut locked(&self.state).notes)
    }

    /// Everything waiting, per topic in order; the first of a queue carries its `dropped`.
    pub(crate) fn take(&self) -> Vec<Message> {
        let mut out = Vec::new();
        for sub in &mut locked(&self.state).subs {
            let Some(first) = sub.queue.front_mut() else {
                continue;
            };
            first.dropped = sub.dropped;
            out.extend(sub.queue.drain(..));
            sub.size = 0;
            sub.dropped = 0;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a failed unwrap is the test's failure")]

    use super::*;

    fn f32s(numbers: &[f32]) -> Value {
        let raw: Vec<u8> = numbers.iter().flat_map(|n| n.to_le_bytes()).collect();
        json!({"dtype": "f32", "shape": [numbers.len()],
               "data": base64::engine::general_purpose::STANDARD.encode(raw)})
    }

    #[test]
    fn only_the_writer_named_by_the_first_segment_may_write() {
        let bus = BusHub::new();
        let error = bus
            .declare("sample", "other/a", "scalar")
            .unwrap_err()
            .to_string();
        assert_eq!(
            error,
            "writer 'sample' may not write 'other/a': its topics start sample/"
        );
        for bad in ["sample", "Echo/a", "sample//a", "sample/a b", ""] {
            assert!(bus.declare("sample", bad, "scalar").is_err(), "{bad}");
        }
        bus.declare("sample", "sample/a.b-c/d", "scalar").unwrap();
    }

    #[test]
    fn a_topic_type_is_fixed_and_values_must_fit_it() {
        let bus = BusHub::new();
        bus.declare("sample", "sample/a", "scalar").unwrap();
        assert_eq!(
            bus.declare("sample", "sample/a", "table")
                .unwrap_err()
                .to_string(),
            "topic sample/a is declared scalar, not table"
        );
        assert!(bus.publish("sample", "sample/a", &json!([1])).is_err());
        assert!(bus.publish("sample", "sample/none", &json!(1)).is_err());
        bus.declare("sample", "sample/t", "table").unwrap();
        assert!(
            bus.publish(
                "sample",
                "sample/t",
                &json!({"columns": ["a"], "rows": [[1, 2]]})
            )
            .is_err()
        );
        bus.publish(
            "sample",
            "sample/t",
            &json!({"columns": ["a"], "rows": [[1]]}),
        )
        .unwrap();
        bus.declare("sample", "sample/w", "array").unwrap();
        let short = json!({"dtype": "f32", "shape": [2], "data": "AAAA"});
        let error = bus
            .publish("sample", "sample/w", &short)
            .unwrap_err()
            .to_string();
        assert_eq!(error, "array of f32 [2] is 3 bytes, expected 8");
    }

    #[test]
    fn a_since_last_render_queue_is_bounded_and_reports_its_drops() {
        let bus = BusHub::new();
        bus.declare("sample", "sample/a", "scalar").unwrap();
        let reader = bus.reader();
        reader.subscribe("sample/a", Mode::SinceLastRender).unwrap();
        for n in 0..300 {
            bus.publish("sample", "sample/a", &json!(n)).unwrap();
        }
        let taken = reader.take();
        assert_eq!(
            (taken.len(), taken[0].seq, taken[0].dropped),
            (MAX_MESSAGES, 45, 44)
        );
        assert!(reader.take().is_empty());
    }

    #[test]
    fn a_since_last_render_queue_is_also_bounded_by_bytes_and_reports_its_drops() {
        let bus = BusHub::new();
        bus.declare("sample", "sample/big", "array").unwrap();
        let reader = bus.reader();
        reader
            .subscribe("sample/big", Mode::SinceLastRender)
            .unwrap();
        // Ten one-megabyte arrays are far under the message bound: only the byte bound can cut.
        let megabyte = 1024 * 1024;
        let array = json!({"dtype": "u8", "shape": [megabyte],
            "data": base64::engine::general_purpose::STANDARD.encode(vec![0_u8; megabyte])});
        for _ in 0..10 {
            bus.publish("sample", "sample/big", &array).unwrap();
        }
        let taken = reader.take();
        assert_eq!((taken.len(), taken[0].seq, taken[0].dropped), (8, 3, 2));
    }

    #[test]
    fn latest_keeps_only_the_newest_and_a_new_reader_starts_from_it() {
        let bus = BusHub::new();
        bus.declare("sample", "sample/a", "scalar").unwrap();
        let reader = bus.reader();
        reader.subscribe("sample/a", Mode::Latest).unwrap();
        for n in 0..5 {
            bus.publish("sample", "sample/a", &json!(n)).unwrap();
        }
        let late = bus.reader();
        late.subscribe("sample/a", Mode::Latest).unwrap();
        for taker in [&reader, &late] {
            let taken = taker.take();
            assert_eq!((taken.len(), taken[0].seq, taken[0].dropped), (1, 5, 0));
        }
    }

    #[test]
    fn the_binary_frame_is_laid_out_byte_for_byte() {
        let bus = BusHub::new();
        bus.declare("sample", "sample/wave", "array").unwrap();
        let message = bus
            .publish("sample", "sample/wave", &f32s(&[0.0, 1.0]))
            .unwrap();
        let frame = message.frame().unwrap();
        let length = u32::from_le_bytes(frame[..4].try_into().unwrap()) as usize;
        let header = std::str::from_utf8(&frame[4..4 + length]).unwrap();
        let expected = format!(
            r#"{{"ev":"bus","topic":"sample/wave","seq":1,"t":{},"dtype":"f32","shape":[2]}}"#,
            message.t
        );
        assert_eq!(header, expected);
        assert_eq!(
            &frame[4 + length..],
            [0.0f32, 1.0]
                .iter()
                .flat_map(|n| n.to_le_bytes())
                .collect::<Vec<u8>>()
        );
    }

    #[test]
    fn the_overview_previews_a_value_in_at_most_eighty_characters() {
        let bus = BusHub::new();
        bus.declare("sample", "sample/s", "scalar").unwrap();
        bus.publish("sample", "sample/s", &json!("x".repeat(200)))
            .unwrap();
        bus.declare("sample", "sample/f", "scalar").unwrap();
        bus.publish("sample", "sample/f", &json!(true)).unwrap();
        let topics = bus.overview().topics;
        assert_eq!(topics[0].preview.as_deref(), Some("True"));
        assert_eq!(
            topics[1].preview.as_ref().map(String::len),
            Some(PREVIEW_CHARS)
        );
    }

    #[test]
    fn a_reader_that_follows_the_overview_is_told_once_per_topic() {
        let bus = BusHub::new();
        let reader = bus.reader();
        bus.declare("sample", "sample/a", "scalar").unwrap();
        assert!(reader.take_notes().is_empty(), "not following yet");
        reader.set_follow(true);
        bus.publish("sample", "sample/a", &json!(1)).unwrap();
        bus.publish("sample", "sample/a", &json!(2)).unwrap();
        let notes = reader.take_notes();
        assert_eq!((notes.len(), notes[0].seq), (1, 2));
    }
}
