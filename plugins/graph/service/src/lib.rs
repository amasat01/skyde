//! The graph plugin's service half: evaluates open graphs at 30 Hz and publishes their scopes.
//!
//! Page views lease a graph with `graph/run` and give it back with `graph/stop`; while at least
//! one view of a document holds a lease the document is evaluated, and each `scope` node
//! publishes the last second of its input as an f32 [256] array on the topic
//! `graph/<doc>/<node id>`.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine;
use futures::future::BoxFuture;
use serde_json::{Map, Value, json};
use skyde_service::{CONTRACT, Error, Handler, HostLink};

/// Evaluations per second.
const RATE: u32 = 30;
/// Samples published per scope.
pub const WINDOW: usize = 256;
/// Seconds of signal one published window covers.
const SPAN: f64 = 1.0;

/// The leases of one document, oldest first; the newest is the graph evaluated.
type Leases = Vec<(String, Value)>;

/// The graph half's state: the leased graphs and the topics already declared.
#[derive(Default)]
pub struct Graph {
    graphs: Arc<Mutex<HashMap<String, Leases>>>,
    /// Set when the first `initialize` started the ticker.
    ticker: OnceLock<()>,
}

/// The start of the half linked into the app.
pub fn linked(stream: tokio::io::DuplexStream) -> BoxFuture<'static, ()> {
    skyde_service::serve_linked(stream, Arc::new(Graph::default()))
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The bus topic of scope `node` of document `doc`; a character a topic refuses becomes `_`.
#[must_use]
pub fn topic_of(doc: &str, node: &str) -> String {
    let clean = |part: &str| -> String {
        part.chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || "_.-".contains(c) {
                    c
                } else {
                    '_'
                }
            })
            .collect()
    };
    format!("graph/{}/{}", clean(doc), clean(node))
}

/// The id of the node an edge end (`<node>.<port>`) names.
fn node_of(end: &Value) -> &str {
    let end = end.as_str().unwrap_or_default();
    end.split('.').next().unwrap_or(end)
}

/// The value of node `node_id` of `graph` at `t` seconds; a cycle contributes 0 where it closes,
/// and so does a node the graph does not hold.
#[must_use]
pub fn signal(graph: &Value, node_id: &str, t: f64, seen: &[&str]) -> f64 {
    if seen.contains(&node_id) {
        return 0.0;
    }
    let nodes = graph["nodes"].as_array().map_or(&[][..], Vec::as_slice);
    let Some(node) = nodes.iter().find(|n| n["id"] == node_id) else {
        return 0.0;
    };
    let params = &node["params"];
    let number = |key: &str| params[key].as_f64().unwrap_or(1.0);
    if node["kind"] == "sine" {
        return (2.0 * std::f64::consts::PI * number("freq") * t).sin();
    }
    let mut path = seen.to_vec();
    path.push(node_id);
    let edges = graph["edges"].as_array().map_or(&[][..], Vec::as_slice);
    let inputs: f64 = edges
        .iter()
        .filter(|edge| node_of(&edge["to"]) == node_id)
        .map(|edge| signal(graph, node_of(&edge["from"]), t, &path))
        .sum();
    if node["kind"] == "gain" {
        inputs * number("factor")
    } else {
        inputs
    }
}

/// The `WINDOW` samples of the last `SPAN` seconds before `now` that reach node `node_id`.
#[must_use]
pub fn window(graph: &Value, node_id: &str, now: f64) -> Vec<f64> {
    #[allow(
        clippy::cast_precision_loss,
        reason = "WINDOW and its indices are small"
    )]
    (0..WINDOW)
        .map(|i| {
            signal(
                graph,
                node_id,
                now - SPAN + SPAN * (i + 1) as f64 / WINDOW as f64,
                &[],
            )
        })
        .collect()
}

/// Publish one window per scope node of `graph`, declaring its topic on first use.
fn publish(link: &HostLink, declared: &mut HashSet<String>, doc: &str, graph: &Value, now: f64) {
    for node in graph["nodes"].as_array().into_iter().flatten() {
        if node["kind"] != "scope" {
            continue;
        }
        let id = node["id"].as_str().unwrap_or_default();
        let topic = topic_of(doc, id);
        if declared.insert(topic.clone()) {
            link.notify("bus/declare", &json!({"topic": topic, "type": "array"}));
        }
        #[allow(
            clippy::cast_possible_truncation,
            reason = "the bus carries f32 samples"
        )]
        let bytes: Vec<u8> = window(graph, id, now)
            .iter()
            .flat_map(|s| (*s as f32).to_le_bytes())
            .collect();
        let data = base64::engine::general_purpose::STANDARD.encode(bytes);
        let value = json!({"dtype": "f32", "shape": [WINDOW], "data": data});
        link.notify("bus/publish", &json!({"topic": topic, "value": value}));
    }
}

/// Evaluate every leased document `RATE` times a second until the half ends.
async fn tick(graphs: Arc<Mutex<HashMap<String, Leases>>>, link: HostLink) {
    let mut every = tokio::time::interval(Duration::from_secs(1) / RATE);
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut declared = HashSet::new();
    loop {
        tokio::select! {
            _ = every.tick() => {}
            () = link.ended() => return,
        }
        let current: Vec<(String, Value)> = lock(&graphs)
            .iter()
            .filter_map(|(doc, leases)| leases.last().map(|(_, g)| (doc.clone(), g.clone())))
            .collect();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs_f64();
        for (doc, graph) in &current {
            publish(&link, &mut declared, doc, graph, now);
        }
    }
}

/// The string member `key` of `params`, or a refusal that names it.
fn text<'a>(params: &'a Value, key: &str) -> Result<&'a str, Error> {
    params[key]
        .as_str()
        .ok_or_else(|| Error::refused(format!("{key} is missing"), 400))
}

impl Graph {
    /// `graph/run {doc, view, graph}`: lease the graph for the view; the topics of its scopes.
    fn run(&self, params: &Value) -> Result<Value, Error> {
        let (doc, view, graph) = (
            text(params, "doc")?,
            text(params, "view")?,
            &params["graph"],
        );
        let mut graphs = lock(&self.graphs);
        let leases = graphs.entry(doc.to_owned()).or_default();
        // a view that leases again keeps its place among the leases
        match leases.iter_mut().find(|(held, _)| held == view) {
            Some(lease) => lease.1 = graph.clone(),
            None => leases.push((view.to_owned(), graph.clone())),
        }
        let topics: Map<String, Value> = graph["nodes"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|n| n["kind"] == "scope")
            .map(|n| {
                let id = n["id"].as_str().unwrap_or_default();
                (id.to_owned(), Value::from(topic_of(doc, id)))
            })
            .collect();
        Ok(json!({"topics": topics}))
    }

    /// `graph/stop {doc, view}`: give the view's lease back.
    fn stop(&self, params: &Value) -> Result<Value, Error> {
        let (doc, view) = (text(params, "doc")?, text(params, "view")?);
        if let Some(leases) = lock(&self.graphs).get_mut(doc) {
            leases.retain(|(held, _)| held != view);
        }
        Ok(json!({}))
    }
}

impl Handler for Graph {
    fn call(
        &self,
        method: String,
        params: Value,
        link: HostLink,
    ) -> BoxFuture<'static, Result<Value, Error>> {
        let answer = match method.as_str() {
            "initialize" => {
                self.ticker.get_or_init(|| {
                    tokio::spawn(tick(Arc::clone(&self.graphs), link));
                });
                Ok(json!({"contract": CONTRACT, "capabilities": ["tools", "bus"]}))
            }
            "graph/run" => self.run(&params),
            "graph/stop" => self.stop(&params),
            _ => Err(Error::NotFound(format!("unknown method {method}"))),
        };
        Box::pin(async move { answer })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chain() -> Value {
        json!({
            "nodes": [
                {"id": "n1", "kind": "sine", "params": {"freq": 2}},
                {"id": "n2", "kind": "gain", "params": {"factor": 0.5}},
                {"id": "n3", "kind": "scope", "params": {}},
            ],
            "edges": [{"from": "n1.out", "to": "n2.in"}, {"from": "n2.out", "to": "n3.in"}],
        })
    }

    #[test]
    fn a_scope_shows_the_last_second_of_what_reaches_it() {
        let now = 1000.25;
        let samples = window(&chain(), "n3", now);
        assert_eq!(samples.len(), WINDOW);
        // oracle: the closed form 0.5 sin(2 pi 2 t) at the window's sample times
        for (i, sample) in samples.iter().enumerate() {
            #[allow(clippy::cast_precision_loss, reason = "small indices")]
            let t = now - 1.0 + (i + 1) as f64 / 256.0;
            assert!((sample - 0.5 * (4.0 * std::f64::consts::PI * t).sin()).abs() < 1e-12);
        }
    }

    #[test]
    fn add_sums_its_inputs_and_a_cycle_contributes_nothing() {
        let graph = json!({
            "nodes": [
                {"id": "a", "kind": "sine", "params": {"freq": 1}},
                {"id": "b", "kind": "sine", "params": {"freq": 3}},
                {"id": "s", "kind": "add", "params": {}},
                {"id": "g", "kind": "gain", "params": {"factor": 2}},
            ],
            "edges": [
                {"from": "a.out", "to": "s.in"}, {"from": "b.out", "to": "s.in"},
                {"from": "g.out", "to": "g.in"},
            ],
        });
        let t = 0.1;
        let expected =
            (2.0 * std::f64::consts::PI * t).sin() + (6.0 * std::f64::consts::PI * t).sin();
        assert!((signal(&graph, "s", t, &[]) - expected).abs() < 1e-12);
        assert!(signal(&graph, "g", t, &[]).abs() < f64::EPSILON);
    }

    #[test]
    fn topics_name_the_document_and_the_node_in_characters_a_topic_allows() {
        assert_eq!(topic_of("a.graph.json", "n3"), "graph/a.graph.json/n3");
        assert_eq!(
            topic_of("talks/a b.graph.json", "n 3"),
            "graph/talks_a_b.graph.json/n_3"
        );
    }
}
