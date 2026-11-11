#![forbid(unsafe_code)]
#![warn(missing_docs)]

//! Low-level, dependency-light driver for Mirabox / HotSpot Stream Dock
//! devices, with first-class support for the 293SV3 (USB `6603:1014`).
//!
//! The protocol is a HID report protocol:
//!
//! ```text
//! report byte 0      : report id (always 0)
//! report bytes 1..3  : "CRT"
//! report bytes 4..5  : zero padding
//! report bytes 6..   : command word + payload, zero padded to 1024 bytes
//! ```
//!
//! Key images are JPEG-compressed, uploaded with a `BAT` header followed by
//! 1024-byte chunks and committed with `STP`.
//!
//! # Example
//!
//! ```no_run
//! use streamdock_core::{device, image_util};
//!
//! # fn main() -> Result<(), streamdock_core::Error> {
//! let deck = device::open_first()?;
//! deck.begin_session(80)?;              // wake, brightness, hello, clear
//!
//! let card = image_util::test_card(deck.model(), 0)?;
//! deck.set_key_image(0, &card)?;         // encodes and uploads one key
//! # Ok(())
//! # }
//! ```
//!
//! Every step returns [`Error`]; a missing or unplugged panel is
//! [`Error::NotFound`], and an index outside the panel is
//! [`Error::UnknownControl`]. No step panics.

pub mod device;
pub mod image_util;
pub mod model;
pub mod protocol;
pub mod session;

pub use device::{DeviceInfo, InputEvent, KeyTracker, StreamDockDevice};
pub use model::{Cell, Model, PanelSize, Position, MODEL_293SV3};
pub use protocol::{
    KeyInput, LogoKind, Report, HEARTBEAT_INTERVAL, MAX_JPEG_BYTES, PACKET_SIZE, REPORT_ID,
    REPORT_SIZE,
};
pub use session::{ConnectionState, DeckEvent, DeckSession};

/// Errors returned by the driver.
///
/// Every variant carries the value that made it fail, so the caller can show a
/// precise message and act on it.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The HID backend failed. The device handle is no longer trustworthy.
    #[error("hid error: {0}")]
    Hid(#[from] hidapi::HidError),

    /// No supported Stream Dock is attached.
    #[error("no supported Stream Dock device found (vid {expected_vendor_id:04x})")]
    NotFound {
        /// USB vendor id that was searched for.
        expected_vendor_id: u16,
    },

    /// The caller asked for a control this model does not have.
    #[error(
        "logical control {logical} does not exist on {model}; valid range is 0..={last}",
        last = model.key_count().saturating_sub(1)
    )]
    UnknownControl {
        /// Index the caller asked for, outside `0..key_count()`.
        logical: usize,
        /// Model the index was checked against.
        model: Model,
    },

    /// A JPEG exceeded what the firmware accepts.
    #[error("jpeg is {len} bytes, which exceeds the {limit}-byte device limit")]
    ImageTooLarge {
        /// Size of the frame that was rejected.
        len: usize,
        /// Largest frame the firmware accepts.
        limit: usize,
    },

    /// The image could not be decoded or encoded.
    #[error("image error: {0}")]
    Image(#[from] image::ImageError),

    /// A HID write accepted fewer bytes than were offered.
    #[error("short hid write: wrote {written} of {expected} bytes")]
    ShortWrite {
        /// Bytes the backend reported as written.
        written: usize,
        /// Bytes the report consists of.
        expected: usize,
    },

    /// A device path could not be turned into a C string.
    #[error("hid path contains a nul byte: {0}")]
    InvalidPath(#[from] std::ffi::NulError),

    /// The process-wide hidapi context mutex was poisoned by a panic.
    #[error("the shared hidapi context is poisoned; restart the process")]
    HidContextPoisoned,

    /// A parallel encoder thread panicked, so the batch cannot be completed.
    #[error("an encoder thread panicked while encoding a batch")]
    EncodePanicked,

    /// An invariant inside the driver was violated. This is a bug in the
    /// driver, not a device condition, and it carries no caller-visible cause.
    #[error("internal driver invariant violated: {message}")]
    Internal {
        /// Which invariant was violated.
        message: &'static str,
    },

    /// A session was asked to write while the panel is unreachable.
    #[error("the panel is disconnected; the session is trying to reopen it")]
    Disconnected,

    /// A mutex was poisoned by a panic in another thread.
    #[error("a session lock was poisoned; restart the process")]
    LockPoisoned,

    /// The session worker panicked; its thread is gone.
    #[error("the session worker panicked")]
    WorkerPanicked,

    /// The operating system refused to start the session worker thread.
    #[error("could not start the session worker: {message}")]
    WorkerSpawn {
        /// The operating system error, as text.
        message: String,
    },
}

/// Convenience alias for results from this crate.
pub type Result<T> = std::result::Result<T, Error>;

#[cfg(test)]
mod tests {
    use super::*;

    /// The `Display` strings reach the caller (and a future IPC boundary), so
    /// the value that failed must actually appear in them.
    #[test]
    fn every_error_names_what_failed() {
        let cases = [
            (
                Error::UnknownControl {
                    logical: 19,
                    model: MODEL_293SV3,
                },
                "19",
            ),
            (
                Error::ImageTooLarge {
                    len: 12_000,
                    limit: MAX_JPEG_BYTES,
                },
                "12000",
            ),
            (
                Error::ShortWrite {
                    written: 3,
                    expected: 4,
                },
                "3",
            ),
            (
                Error::NotFound {
                    expected_vendor_id: 0x6603,
                },
                "6603",
            ),
            (
                Error::Internal {
                    message: "a broken invariant",
                },
                "a broken invariant",
            ),
        ];
        for (error, expected) in cases {
            let text = error.to_string();
            assert!(
                text.contains(expected),
                "{text:?} must name {expected:?} so the caller can act on it"
            );
        }
        // The valid range is derived from the model, not a hardcoded 17.
        assert!(Error::UnknownControl {
            logical: 19,
            model: MODEL_293SV3
        }
        .to_string()
        .contains("0..=17"));
    }
}
