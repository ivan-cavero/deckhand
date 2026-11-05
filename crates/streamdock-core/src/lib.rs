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

pub use device::{DeviceInfo, InputEvent, StreamDockDevice};
pub use model::{Cell, Model, PanelSize, Position, MODEL_293SV3};
pub use protocol::{
    KeyInput, LogoKind, Report, HEARTBEAT_INTERVAL, MAX_JPEG_BYTES, PACKET_SIZE, REPORT_ID,
    REPORT_SIZE,
};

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
    NotFound { expected_vendor_id: u16 },

    /// The caller asked for a control this model does not have.
    #[error(
        "logical control {logical} does not exist on {model}; valid range is 0..={last}",
        last = model.key_count().saturating_sub(1)
    )]
    UnknownControl { logical: usize, model: Model },

    /// A JPEG exceeded what the firmware accepts.
    #[error("jpeg is {len} bytes, which exceeds the {limit}-byte device limit")]
    ImageTooLarge { len: usize, limit: usize },

    /// The image could not be decoded or encoded.
    #[error("image error: {0}")]
    Image(#[from] image::ImageError),

    /// Reading or writing to the device failed at the OS level.
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),

    /// A HID write accepted fewer bytes than were offered.
    #[error("short hid write: wrote {written} of {expected} bytes")]
    ShortWrite { written: usize, expected: usize },

    /// A device path could not be turned into a C string.
    #[error("hid path contains a nul byte: {0}")]
    InvalidPath(#[from] std::ffi::NulError),
}

/// Convenience alias for results from this crate.
pub type Result<T> = std::result::Result<T, Error>;
