//! The graph service half run alone, on stdin and stdout (its tests drive it this way).

use std::sync::Arc;

#[tokio::main]
async fn main() {
    skyde_service::serve_stdio(Arc::new(skyde_graph_service::Graph::default())).await;
}
