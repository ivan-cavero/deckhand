//! Low-level, dependency-light driver for Mirabox / HotSpot "Stream Dock"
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

pub mod device;
pub mod image_util;
pub mod model;
pub mod protocol;

pub use device::{DeviceInfo, InputEvent, StreamDockDevice};
pub use model::{Model, Position, MODEL_293SV3};
pub use protocol::{PACKET_SIZE, REPORT_ID, printable_text};

/// Errors returned by the driver.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("HID error: {0}")]
    Hid(#[from] hidapi::HidError),

    #[error("no supported Stream Dock device found")]
    NotFound,

    #[error("device does not expose a writable vendor HID interface")]
    MissingVendorInterface,

    #[error("image error: {0}")]
    Image(#[from] image::ImageError),

    #[error("JPEG is {0} bytes, which exceeds the 10240-byte device limit")]
    ImageTooLarge(usize),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("HID path contains a NUL byte: {0}")]
    InvalidPath(#[from] std::ffi::NulError),
}

pub type Result<T> = std::result::Result<T, Error>;
