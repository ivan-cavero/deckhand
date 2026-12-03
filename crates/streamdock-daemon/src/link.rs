//! The daemon's view of the panel: something it can run a closure against.
//!
//! `DeckSession` is the real thing. Tests (and nothing else) use a device over a
//! recording transport, so every paint, every animation frame and the boot-logo
//! write path can be asserted byte for byte without hardware.

use std::sync::Arc;

use streamdock_core::{Error, Result, StreamDockDevice};
use streamdock_hid::{ConnectionState, DeckSession};

/// A panel the daemon can write to.
pub trait DeckLink: Send + Sync {
    /// Run `job` with the write handle, exclusively.
    ///
    /// # Errors
    ///
    /// The driver error, or `Disconnected` while the panel is lost.
    fn run(&self, job: &mut dyn FnMut(&StreamDockDevice) -> Result<()>) -> Result<()>;

    /// Whether the panel is open and answering.
    fn is_connected(&self) -> bool;

    /// The firmware string, when the panel answers.
    fn firmware(&self) -> Option<String>;
}

impl dyn DeckLink {
    /// Run `job` and return what it produced.
    ///
    /// # Errors
    ///
    /// Whatever [`DeckLink::run`] or the job returns.
    pub fn with<T>(&self, job: impl FnOnce(&StreamDockDevice) -> Result<T>) -> Result<T> {
        let mut job = Some(job);
        let mut out = None;
        self.run(&mut |device| {
            let job = job.take().ok_or(Error::Internal {
                message: "a deck job ran twice",
            })?;
            out = Some(job(device)?);
            Ok(())
        })?;
        out.ok_or(Error::Internal {
            message: "a deck job produced nothing",
        })
    }
}

impl DeckLink for DeckSession {
    fn run(&self, job: &mut dyn FnMut(&StreamDockDevice) -> Result<()>) -> Result<()> {
        self.with_device(|device| job(device))
    }

    fn is_connected(&self) -> bool {
        self.state()
            .is_ok_and(|state| state == ConnectionState::Connected)
    }

    fn firmware(&self) -> Option<String> {
        self.with_device(|device| Ok(device.firmware_version()))
            .ok()
            .flatten()
    }
}

/// Shorthand for the shared handle the engine and the scheduler both hold.
pub type Deck = Arc<dyn DeckLink>;
