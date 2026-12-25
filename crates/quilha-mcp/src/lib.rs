//! Scenes as tools for an AI, over the Model Context Protocol.
//!
//! [`Desk`] has what each tool does, without any protocol. [`Server`] puts it in
//! a thread of its own, which runs one tool at a time, and speaks the protocol.

// The protocol owns stdout: anything else there breaks the client.
#![deny(clippy::print_stdout)]

mod desk;
mod guide;
mod server;

pub use desk::{Desk, PlayOptions, Reply, View};
pub use server::{ServeError, Server, serve};
