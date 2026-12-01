//! The wire contract of docs/PROTOCOL.md as Rust types.
//!
//! `ops` holds one type per op a page sends over the WebSocket, `events` one per event the host
//! sends. Field names are the protocol's, exactly; a field the protocol leaves open (a plugin's
//! payload, a Jupyter message content) is a `serde_json::Value`. The shared shapes used by both
//! sides live here.

/// Gives an op type its wire name: `op_name!(Connect, "connect")`.
macro_rules! op_name {
    ($type:ty, $name:literal) => {
        impl $crate::protocol::Op for $type {
            const NAME: &'static str = $name;
        }
    };
}

/// Gives an event type its wire name: `event_name!(State, "state")`.
macro_rules! event_name {
    ($type:ty, $name:literal) => {
        impl $crate::protocol::Event for $type {
            const NAME: &'static str = $name;
        }
    };
}

pub mod events;
pub mod ops;

use serde::{Deserialize, Serialize};

/// An op type: the name it carries in the message's `op` field.
pub trait Op: serde::de::DeserializeOwned {
    /// The value of `op` for this message.
    const NAME: &'static str;
}

/// An event type: the name it carries in the message's `ev` field. Its fields serialize next
/// to `ev` (see [`crate::Host::send`]).
pub trait Event: Serialize {
    /// The value of `ev` for this event.
    const NAME: &'static str;
}

/// Where the kernel and the target folder live: this Mac or an SSH host (the `target` of
/// `connect`, `list_dir`, `read_file` and the other target ops).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Target {
    /// `local` or `ssh`.
    pub kind: TargetKind,
    /// The SSH alias (absent or empty for `local`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    /// The host's Python with ipykernel (default `python3`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub python: Option<String>,
    /// The session name, 1-32 of `A-Za-z0-9_-` (default `default`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// The working folder on the host (`~` allowed).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    /// A dotenv file, relative to the deck, whose variables the kernel gets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env_file: Option<String>,
    /// The outputs folder on the host (default `~/.skyde/<session>/outputs/`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outputs: Option<String>,
}

/// The two kinds of target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum TargetKind {
    /// This Mac.
    #[default]
    Local,
    /// A host reached over SSH.
    Ssh,
}

/// Which file tree a file op addresses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Root {
    /// The target folder on the host (the default).
    #[default]
    Target,
    /// The open workspace on this Mac.
    Workspace,
}

impl<'de> Deserialize<'de> for Root {
    /// `target` or `workspace`; any other name is refused by name, with the two it may be.
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let name = String::deserialize(deserializer)?;
        match name.as_str() {
            "target" => Ok(Self::Target),
            "workspace" => Ok(Self::Workspace),
            _ => Err(serde::de::Error::custom(format!(
                "unknown root '{name}': expected target or workspace"
            ))),
        }
    }
}

/// How a bus topic's values are shaped: the `type` of `bus_declare` and of a topic's overview row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BusType {
    /// One number, boolean or string per value.
    Scalar,
    /// A JSON object of named columns per value.
    Table,
    /// A numeric array, sent to pages as a binary frame.
    Array,
}
