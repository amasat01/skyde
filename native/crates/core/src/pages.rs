//! The connected pages and their event queues.
//!
//! Every page (an editor tab or a presenter window) has a bounded queue that the server's
//! sender task drains into its WebSocket. A page that falls too far behind is dropped; it
//! reconnects and gets a fresh `hello`. Metrics events are the only ones that may be lost on
//! the way: when a queue is full, its oldest metrics event makes room. Frames another part keeps
//! in bounded slots of its own (the bus reader) are not queued: the sender pulls them from the
//! page's source when it builds a batch, so a slow page holds back only that part's slots.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use futures::future::BoxFuture;
use serde_json::Value;
use tokio::sync::{Notify, mpsc};

/// Events buffered per page before it is dropped.
pub const MAX_QUEUE: usize = 1000;

/// One frame for a page's WebSocket.
#[derive(Debug, Clone, PartialEq)]
pub enum Frame {
    /// A JSON event (a text frame).
    Event(Value),
    /// A binary frame (a bus array).
    Binary(Vec<u8>),
}

#[derive(Debug, Default)]
struct Queue {
    frames: VecDeque<Frame>,
    /// The page must be dropped: it fell too far behind, or the host is closing it.
    dropped: bool,
}

/// Frames a part holds for a page until the page's sender is ready; taken at each batch.
pub type Source = Box<dyn Fn() -> Vec<Frame> + Send + Sync>;

/// One connected page.
pub struct Page {
    /// Connection order: a lower id connected earlier.
    pub id: u64,
    /// False for a presenter window, which only follows.
    pub editor: bool,
    queue: Mutex<Queue>,
    ready: Notify,
    /// The queue of this page's ordered ops, run one at a time by one task (made at the first).
    pub(crate) ordered: Mutex<Option<mpsc::UnboundedSender<BoxFuture<'static, ()>>>>,
    source: Mutex<Option<Source>>,
}

impl std::fmt::Debug for Page {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // the queue and the source are the page's traffic, not its identity
        f.debug_struct("Page")
            .field("id", &self.id)
            .field("editor", &self.editor)
            .finish_non_exhaustive()
    }
}

impl Page {
    /// Queue `frame` for this page. On overflow the oldest metrics event is dropped to make
    /// room; without one the page is marked dropped and its sender closes the socket.
    pub fn put(&self, frame: Frame) {
        let mut queue = self.lock();
        if queue.frames.len() >= MAX_QUEUE {
            match queue.frames.iter().position(is_metrics) {
                Some(stale) => {
                    queue.frames.remove(stale);
                }
                None => queue.dropped = true,
            }
        }
        if !queue.dropped {
            queue.frames.push_back(frame);
        }
        drop(queue);
        self.ready.notify_one();
    }

    /// Close this page's socket (the host is stopping).
    pub fn close(&self) {
        self.lock().dropped = true;
        self.ready.notify_one();
    }

    /// Wake this page's sender without queueing anything (its source has frames).
    pub fn wake(&self) {
        self.ready.notify_one();
    }

    /// Pull the frames `source` holds at every batch, after the queued ones; call
    /// [`wake`](Self::wake) when it has some.
    pub fn pull_from(&self, source: Source) {
        *self.source.lock().unwrap_or_else(PoisonError::into_inner) = Some(source);
    }

    /// Wait until there is something to send; then every queued frame, or `None` when the page
    /// fell too far behind and must be dropped.
    pub async fn next_batch(&self) -> Option<Vec<Frame>> {
        self.ready.notified().await;
        let mut frames: Vec<Frame> = {
            let mut queue = self.lock();
            if queue.dropped {
                return None;
            }
            queue.frames.drain(..).collect()
        };
        // the queue's lock is released first: the source takes its own part's lock
        let source = self.source.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(source) = source.as_ref() {
            frames.extend(source());
        }
        Some(frames)
    }

    fn lock(&self) -> MutexGuard<'_, Queue> {
        // a poisoned lock only means a panic elsewhere mid-push: the queue is still valid
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn is_metrics(frame: &Frame) -> bool {
    matches!(frame, Frame::Event(event) if event["ev"] == "metrics")
}

/// Every connected page.
#[derive(Debug, Default)]
pub struct Pages {
    open: Mutex<Vec<Arc<Page>>>,
    opened: AtomicU64,
}

impl Pages {
    /// Register a new page (an editor unless `editor` is false); it receives broadcasts from now.
    pub fn open(&self, editor: bool) -> Arc<Page> {
        let page = Arc::new(Page {
            id: self.opened.fetch_add(1, Ordering::Relaxed),
            editor,
            queue: Mutex::default(),
            ready: Notify::new(),
            ordered: Mutex::default(),
            source: Mutex::default(),
        });
        self.lock().push(Arc::clone(&page));
        page
    }

    /// The page left: it receives nothing more.
    pub fn close(&self, page: &Page) {
        self.lock().retain(|open| open.id != page.id);
    }

    /// Send `event` to every page.
    pub fn emit(&self, event: &Value) {
        for page in self.all() {
            page.put(Frame::Event(event.clone()));
        }
    }

    /// The open pages, in connection order.
    pub fn all(&self) -> Vec<Arc<Page>> {
        self.lock().clone()
    }

    fn lock(&self) -> MutexGuard<'_, Vec<Arc<Page>>> {
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[tokio::test]
    async fn a_full_queue_drops_its_oldest_metrics_event_first() {
        let pages = Pages::default();
        let page = pages.open(true);
        page.put(Frame::Event(json!({"ev": "metrics", "t": 0})));
        for n in 1..MAX_QUEUE {
            page.put(Frame::Event(json!({"ev": "output", "n": n})));
        }
        page.put(Frame::Event(json!({"ev": "done"})));
        let batch = page.next_batch().await.expect("not full");
        assert_eq!(batch.len(), MAX_QUEUE);
        assert!(!batch.iter().any(is_metrics));
        assert_eq!(batch.last(), Some(&Frame::Event(json!({"ev": "done"}))));
    }

    #[tokio::test]
    async fn a_batch_takes_the_sources_frames_after_the_queued_ones_and_only_when_built() {
        let page = Pages::default().open(true);
        let held = Arc::new(Mutex::new(vec![Frame::Binary(vec![1])]));
        let slot = Arc::clone(&held);
        page.pull_from(Box::new(move || std::mem::take(&mut *slot.lock().unwrap())));
        page.put(Frame::Event(json!({"ev": "state"})));
        let batch = page.next_batch().await.expect("open");
        assert_eq!(
            batch,
            [Frame::Event(json!({"ev": "state"})), Frame::Binary(vec![1])]
        );
        held.lock().unwrap().push(Frame::Binary(vec![2]));
        page.wake();
        assert_eq!(page.next_batch().await, Some(vec![Frame::Binary(vec![2])]));
    }

    #[tokio::test]
    async fn a_full_queue_without_metrics_drops_the_page() {
        let page = Pages::default().open(true);
        for n in 0..=MAX_QUEUE {
            page.put(Frame::Event(json!({"ev": "output", "n": n})));
        }
        assert_eq!(page.next_batch().await, None);
    }

    #[test]
    fn a_closed_page_gets_no_broadcast() {
        let pages = Pages::default();
        let (first, second) = (pages.open(true), pages.open(false));
        pages.close(&first);
        pages.emit(&json!({"ev": "state"}));
        assert_eq!(pages.all().len(), 1);
        assert_eq!(second.lock().frames.len(), 1);
        assert!(first.lock().frames.is_empty());
    }
}
