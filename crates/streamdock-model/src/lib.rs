//! What Stream Dock Studio remembers, with no I/O beyond one JSON file.
//!
//! Nothing here talks to a device, a window or a socket. The daemon, the UI and
//! the probe all depend on this crate, so the shape of a profile is defined once.

pub mod config;
pub mod paths;
pub mod settings;

pub use config::{AltFace, Config, Face, Fit, IconStyle, KeySlot, Policy, Profile, WidgetKind};
pub use streamdock_actions::{Action, MediaKey, Modifier};
