//! Connections: this Mac and SSH hosts (ssh config, logins, terminals, host commands).
//!
//! The part answers `auth_reply`, `list_pythons`, `term_open`, `term_input` and `term_resize`
//! and `GET /api/hosts`; it opens the transports of the session's targets and ends the terminal
//! when the connection ends.

pub mod auth;
mod channel;
pub mod connector;
mod lines;
pub mod local;
pub mod prompts;
pub mod pty;
pub mod pythons;
pub mod ssh;
pub mod sshconfig;
pub mod terminal;

use std::path::PathBuf;
use std::sync::Arc;

use skyde_core::protocol::ops::{AuthReply, ListPythons, TermInput, TermOpen, TermResize};
use skyde_core::{Config, Registry};

use crate::auth::Asker;
use crate::connector::Machines;
use crate::prompts::Prompts;
use crate::terminal::Terminals;

/// Add this part's ops, routes and hooks to `registry`; `config` is the host's start-up
/// configuration.
pub fn register(registry: &mut Registry, config: &Config) {
    let _ = config;
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default();
    let prompts = Arc::new(Prompts::default());
    let asking = Arc::clone(&prompts);
    registry.on_start(Arc::new(move |host| {
        let asker = Asker::new(Arc::clone(&asking), host);
        let _ = host
            .connector
            .set(Arc::new(Machines::new(home.clone(), asker)));
    }));
    registry.op(move |reply: AuthReply, _call| {
        let prompts = Arc::clone(&prompts);
        async move {
            prompts.reply(reply.id, reply.answers);
            Ok(())
        }
    });
    registry
        .op(|list: ListPythons, call| async move { pythons::list(&call.host, &list.target).await });
    registry.routes(sshconfig::routes());

    let terminals = Arc::new(Terminals::default());
    // open, keystrokes and resizes reach the terminal in the order the page sent them
    let open = Arc::clone(&terminals);
    registry.ordered_op(move |op: TermOpen, call| {
        let terminals = Arc::clone(&open);
        async move { terminals.open(&call.host, op.cols, op.rows).await }
    });
    let typing = Arc::clone(&terminals);
    registry.ordered_op(move |op: TermInput, _call| {
        let terminals = Arc::clone(&typing);
        async move {
            terminals.input(&op.data);
            Ok(())
        }
    });
    let resizing = Arc::clone(&terminals);
    registry.ordered_op(move |op: TermResize, _call| {
        let terminals = Arc::clone(&resizing);
        async move {
            terminals.resize(op.cols, op.rows);
            Ok(())
        }
    });

    registry.on_disconnect(Arc::new(move |host, _connection| {
        let terminals = Arc::clone(&terminals);
        Box::pin(async move { terminals.close(&host).await })
    }));
}
