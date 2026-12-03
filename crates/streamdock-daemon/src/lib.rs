//! The resident process behind Stream Dock Studio.
//!
//! The deck belongs to this process, not to a window: it paints profiles, runs
//! key actions and reconnects after a replug whether or not a UI is open. The UI
//! is one of several clients of the socket in `streamdock-ipc`.

use std::sync::OnceLock;
use std::time::Instant;

pub mod engine;
pub mod server;
pub mod supervisor;

/// When the process started, so the first paint can report how long it took.
pub static STARTED: OnceLock<Instant> = OnceLock::new();
