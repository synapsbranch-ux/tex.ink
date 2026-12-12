//! Compile scheduler: the queue in PostgreSQL, fair sharing between
//! accounts, and the WebSocket that compile workers dial into.
//!
//! Every server running the compile role holds the workers connected to it
//! and starts queued compiles on them. Servers coordinate only through the
//! `compiles` table (row locks and unique indexes) and `LISTEN/NOTIFY`, so
//! any number of them can run side by side.

pub mod fair;
mod job;
mod registry;
mod scheduler;
mod socket;

pub use scheduler::{Scheduler, SchedulerOptions};
pub use socket::router;
pub use texink_contracts::worker::PROTOCOL_VERSION;

/// Path of the worker WebSocket.
pub const WORKER_PATH: &str = "/internal/worker";
