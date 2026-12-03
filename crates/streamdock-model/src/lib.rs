//! What Stream Dock Studio remembers, with no I/O beyond one JSON file.
//!
//! Nothing here talks to a device, a window or a socket. The daemon, the UI and
//! the probe all depend on this crate, so the shape of a profile is defined once.

pub mod config;
pub mod paths;

pub use config::{Config, KeySlot, Profile};
pub use streamdock_actions::{Action, MediaKey, Modifier};
