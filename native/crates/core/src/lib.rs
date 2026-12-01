//! The core of the `SkyDE` host.
//!
//! It owns what every part shares: the wire contract of docs/PROTOCOL.md (`protocol`), the
//! server with its token, Host and Origin rules (`server`), the connected pages and their event
//! queues (`pages`), the op router that runs each page request as its own task (`router`), the
//! session state snapshot (`state`), shell quoting (`shell`), the interface every connection implements (`transport`)
//! and the facts more than one part reads (`shared`).
//! The parts (ssh, kernel, files, platform, app) register their ops, routes and services on a
//! [`Registry`] before the server starts; nothing here names a part or a plugin.

pub mod error;
pub mod host;
pub mod legacy;
pub mod pages;
pub mod protocol;
pub mod router;
pub mod server;
pub mod shared;
pub mod shell;
pub mod state;
pub mod transport;

pub use error::Error;
pub use host::{Config, Host};
pub use router::{OpCall, Registry};
