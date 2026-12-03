//! Operating-system access to a Stream Dock.
//!
//! `streamdock-core` knows the protocol and nothing about the machine. This
//! crate turns a USB device into a `streamdock_core::Transport`, finds it, and
//! keeps a background session (key events, heartbeat, reconnect) over it.
//!
//! On Windows the backend talks to the HID driver directly: the device is found
//! with a Configuration Manager interface list and opened with `CreateFileW`.
//! There is no enumeration of every HID interface on the machine, which is what
//! made the previous hidapi-based open cost ~150 ms. Other platforms still use
//! hidapi.
//!
//! ```no_run
//! use streamdock_core::image_util;
//!
//! # fn main() -> Result<(), streamdock_core::Error> {
//! let deck = streamdock_hid::open_first()?;
//! deck.begin_session(80)?;
//! let card = image_util::test_card(deck.model(), 0)?;
//! deck.set_key_image(0, &card)?;
//! # Ok(())
//! # }
//! ```

#![deny(unsafe_op_in_unsafe_fn)]
// The Windows backend is the only place in the workspace that needs `unsafe`;
// it is confined to the `win32` module and every block there says why it holds.
#![cfg_attr(not(windows), forbid(unsafe_code))]

pub mod session;

#[cfg(windows)]
mod win32;
#[cfg(windows)]
use win32 as backend;

#[cfg(not(windows))]
mod other;
#[cfg(not(windows))]
use other as backend;

pub use session::{ConnectionState, DeckEvent, DeckSession, HANDSHAKE_BRIGHTNESS};

use streamdock_core::{DeviceInfo, Error, Model, Result, StreamDockDevice};

/// Pay any one-time platform cost now.
///
/// A no-op on Windows. On other platforms it initializes hidapi, which belongs
/// off the UI thread.
///
/// # Errors
///
/// Returns [`Error::Hid`] if the platform HID layer cannot start.
pub fn warm_up() -> Result<()> {
    backend::warm_up()
}

/// Every HID interface exposed by a supported Stream Dock.
///
/// # Errors
///
/// Returns [`Error::Hid`] if the platform cannot list devices.
pub fn enumerate_all() -> Result<Vec<DeviceInfo>> {
    backend::enumerate_all()
}

/// Only the vendor-defined command interfaces.
///
/// # Errors
///
/// Propagates [`enumerate_all`]'s errors.
pub fn enumerate() -> Result<Vec<DeviceInfo>> {
    Ok(enumerate_all()?
        .into_iter()
        .filter(DeviceInfo::is_vendor_interface)
        .collect())
}

/// The first supported vendor interface, or [`Error::NotFound`].
///
/// # Errors
///
/// Returns [`Error::NotFound`] when no device is attached.
pub fn first_vendor_interface() -> Result<DeviceInfo> {
    enumerate()?.into_iter().next().ok_or(Error::NotFound {
        expected_vendor_id: streamdock_core::model::VENDOR_ID,
    })
}

/// Open a handle for the interface in `info`. Does not enumerate.
///
/// # Errors
///
/// Fails if the device cannot be opened (another process holds it exclusively,
/// or it was unplugged).
pub fn open(info: &DeviceInfo) -> Result<StreamDockDevice> {
    Ok(StreamDockDevice::from_transport(
        backend::open(&info.path)?,
        info.clone(),
    ))
}

/// Open straight from a remembered path, skipping discovery.
///
/// This does not check that the device is still the model you expect; pass the
/// full [`DeviceInfo`] to [`open`] when that matters.
///
/// # Errors
///
/// Same as [`open`].
pub fn open_known(path: &str, model: Model) -> Result<StreamDockDevice> {
    open(&DeviceInfo::for_model(path, model))
}

/// Open a second handle to the same interface, for a blocking reader thread.
///
/// # Errors
///
/// Same as [`open`].
pub fn open_reader(info: &DeviceInfo) -> Result<StreamDockDevice> {
    open(info)
}

/// Discover and open the first supported panel.
///
/// # Errors
///
/// Returns [`Error::NotFound`] when no device is attached, or an error from
/// [`open`].
pub fn open_first() -> Result<StreamDockDevice> {
    open(&first_vendor_interface()?)
}
