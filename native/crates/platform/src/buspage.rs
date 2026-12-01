//! The bus as pages use it: each page's reader, its `bus_*` ops and the frames the reader
//! turns into the page's events (JSON for scalars and tables, one binary frame per array).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use serde_json::Value;
use skyde_core::error::{Error, Result};
use skyde_core::pages::{Frame, Page};
use skyde_core::protocol::BusType;
use skyde_core::protocol::ops::{
    BusDeclare, BusMode, BusOverview, BusPublish, BusSubscribe, BusUnsubscribe,
};
use skyde_core::shared::Bus;
use skyde_core::{Host, OpCall, Registry, host::event_value};
use tokio::task::JoinHandle;

use crate::Platform;
use crate::bus::{BusHub, Mode, Reader};
use crate::pyrepr::repr_str;

/// The bus's writing side, for the parts that publish (a kernel's `skyde_publish`).
impl Bus for BusHub {
    fn declare(&self, writer: &str, topic: &str, kind: &str) -> Result<()> {
        BusHub::declare(self, writer, topic, kind)
    }

    fn publish(&self, writer: &str, topic: &str, value: Value) -> Result<()> {
        BusHub::publish(self, writer, topic, &value).map(drop)
    }
}

/// A page's reader and the task that feeds the page from it.
type Following = (Arc<Reader>, JoinHandle<()>);

/// Every open page's reader, with the task that turns what it takes into the page's frames.
#[derive(Default)]
pub(crate) struct PageReaders {
    readers: Mutex<HashMap<u64, Following>>,
}

impl PageReaders {
    /// Start following the bus for `page`: its sender takes from the reader when it builds a
    /// batch, so a slow page keeps only the reader's bounded slots, never a growing queue.
    pub(crate) fn open(&self, platform: &Arc<Platform>, page: &Arc<Page>) {
        let reader = platform.bus.reader();
        let source = Arc::clone(&reader);
        page.pull_from(Box::new(move || frames(&source)));
        let pump = tokio::spawn(wake_on(Arc::clone(&reader), Arc::clone(page)));
        self.readers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(page.id, (reader, pump));
    }

    /// The page left: stop following the bus.
    pub(crate) fn close(&self, page: &Page) {
        let gone = self
            .readers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&page.id);
        if let Some((reader, pump)) = gone {
            reader.close();
            pump.abort();
        }
    }

    fn of(&self, page: &Page) -> Result<Arc<Reader>> {
        let readers = self.readers.lock().unwrap_or_else(PoisonError::into_inner);
        readers
            .get(&page.id)
            .map(|(reader, _)| Arc::clone(reader))
            .ok_or_else(|| Error::refused("this page has left"))
    }
}

/// Wake the page's sender whenever its reader has something to take.
async fn wake_on(reader: Arc<Reader>, page: Arc<Page>) {
    loop {
        reader.woken().await;
        page.wake();
    }
}

/// What the page's reader holds, as the page's frames: messages first (an array as one binary
/// frame), then the overview entries that changed.
fn frames(reader: &Reader) -> Vec<Frame> {
    let messages = reader
        .take()
        .into_iter()
        .map(|message| match message.frame() {
            Some(frame) => Frame::Binary(frame),
            None => Frame::Event(message.page_event()),
        });
    let notes = reader
        .take_notes()
        .into_iter()
        .map(|entry| Frame::Event(event_value(&entry)));
    messages.chain(notes).collect()
}

/// The id of the plugin a page's bus op names; the registry must know it.
fn plugin_of(platform: &Platform, id: &str) -> Result<String> {
    match platform.plugins.get(id) {
        Some(plugin) => Ok(plugin.id.clone()),
        None => Err(Error::refused(format!("unknown plugin {}", repr_str(id)))),
    }
}

fn type_name(kind: BusType) -> &'static str {
    match kind {
        BusType::Scalar => "scalar",
        BusType::Table => "table",
        BusType::Array => "array",
    }
}

/// Register the bus ops. They run in the order a page sent them: a publish never overtakes the
/// subscribe before it.
pub(crate) fn register_ops(registry: &mut Registry, platform: &Arc<Platform>) {
    let shared = Arc::clone(platform);
    registry.ordered_op(move |op: BusDeclare, _: OpCall| {
        let platform = Arc::clone(&shared);
        async move {
            let writer = plugin_of(&platform, &op.plugin)?;
            platform.bus.declare(&writer, &op.topic, type_name(op.kind))
        }
    });
    let shared = Arc::clone(platform);
    registry.ordered_op(move |op: BusPublish, _: OpCall| {
        let platform = Arc::clone(&shared);
        async move {
            let writer = plugin_of(&platform, &op.plugin)?;
            platform
                .bus
                .publish(&writer, &op.topic, &op.value)
                .map(drop)
        }
    });
    let shared = Arc::clone(platform);
    registry.ordered_op(move |op: BusSubscribe, call: OpCall| {
        let platform = Arc::clone(&shared);
        async move {
            let mode = match op.mode {
                BusMode::Latest => Mode::Latest,
                BusMode::SinceLastRender => Mode::SinceLastRender,
            };
            platform.readers.of(&call.page)?.subscribe(&op.topic, mode)
        }
    });
    let shared = Arc::clone(platform);
    registry.ordered_op(move |op: BusUnsubscribe, call: OpCall| {
        let platform = Arc::clone(&shared);
        async move {
            platform.readers.of(&call.page)?.unsubscribe(&op.topic);
            Ok(())
        }
    });
    let shared = Arc::clone(platform);
    registry.ordered_op(move |op: BusOverview, call: OpCall| {
        let platform = Arc::clone(&shared);
        async move {
            let reader = platform.readers.of(&call.page)?;
            reader.set_follow(op.follow.unwrap_or(false));
            call.page
                .put(Frame::Event(event_value(&platform.bus.overview())));
            Ok(())
        }
    });
}

/// The page hooks: a reader per page.
pub(crate) fn register_hooks(registry: &mut Registry, platform: &Arc<Platform>) {
    let shared = Arc::clone(platform);
    registry.on_page_open(Arc::new(move |_: &Arc<Host>, page: &Arc<Page>| {
        shared.readers.open(&shared, page);
    }));
    let shared = Arc::clone(platform);
    registry.on_page_close(Arc::new(move |_: &Arc<Host>, page: &Arc<Page>| {
        shared.readers.close(page);
    }));
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a failed unwrap is the test's failure")]

    use serde_json::json;
    use skyde_core::pages::Pages;

    use super::*;
    use crate::bus::BusHub;

    #[tokio::test]
    async fn a_page_that_reads_late_keeps_its_socket_and_gets_the_newest_value_only() {
        let bus = BusHub::new();
        bus.declare("sample", "sample/x", "scalar").unwrap();
        let page = Pages::default().open(true);
        let reader = bus.reader();
        reader.subscribe("sample/x", Mode::Latest).unwrap();
        let source = Arc::clone(&reader);
        page.pull_from(Box::new(move || frames(&source)));
        let pump = tokio::spawn(wake_on(Arc::clone(&reader), Arc::clone(&page)));
        // far more values than a page's queue holds, published before the page reads any
        for n in 0..5 * skyde_core::pages::MAX_QUEUE {
            bus.publish("sample", "sample/x", &json!(n)).unwrap();
            tokio::task::yield_now().await; // the wake task runs between two values
        }
        let batch = page.next_batch().await.expect("the page is kept");
        pump.abort();
        let Some(Frame::Event(last)) = batch
            .iter()
            .rev()
            .find(|f| matches!(f, Frame::Event(e) if e["ev"] == "bus"))
        else {
            panic!("no bus event in {batch:?}");
        };
        assert_eq!(last["value"], json!(5 * skyde_core::pages::MAX_QUEUE - 1));
        let bus_events = batch
            .iter()
            .filter(|f| matches!(f, Frame::Event(e) if e["ev"] == "bus"))
            .count();
        assert_eq!(bus_events, 1);
    }
}
