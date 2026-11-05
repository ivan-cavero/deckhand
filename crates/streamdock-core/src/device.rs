//! Device discovery and the write handle.
//!
//! The 293SV3 exposes two HID interfaces: a vendor-defined control interface
//! (usage page `0xFFA0`) that carries this protocol, and a plain keyboard. Only
//! the former is used.

use std::ffi::CString;
use std::time::{Duration, Instant};

use hidapi::{HidApi, HidDevice};
use serde::Serialize;

use crate::model::{Cell, Model, Position, USAGE_ID, USAGE_PAGE, VENDOR_ID};
use crate::protocol::{self, Report};
use crate::{Error, Result};

/// Maximum input report the vendor app reads (`IOCTL_HID_GET_INPUT_REPORT`).
const INPUT_REPORT_SIZE: usize = 513;
/// Longest single blocking read issued by [`StreamDockDevice::query_firmware`].
const MAX_SLICE: Duration = Duration::from_millis(250);
/// Firmware replies arrive within a few reports; more than this is noise.
const MAX_FIRMWARE_REPORTS: usize = 8;

/// One HID interface exposed by a supported device.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceInfo {
    pub path: String,
    pub vendor_id: u16,
    pub product_id: u16,
    pub serial_number: Option<String>,
    pub manufacturer: Option<String>,
    pub product: Option<String>,
    /// USB `bcdDevice`. This is not the firmware string.
    pub release_number: u16,
    pub usage_page: u16,
    pub usage: u16,
    pub interface_number: i32,
    pub model: Model,
}

impl DeviceInfo {
    /// True for the vendor-defined HID interface that carries the Stream Dock
    /// command protocol.
    #[must_use]
    pub fn is_vendor_interface(&self) -> bool {
        self.usage_page == USAGE_PAGE && self.usage == USAGE_ID
    }
}

/// A decoded key edge, with its place on the panel resolved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InputEvent {
    pub key_id: u8,
    pub logical: Option<usize>,
    pub position: Option<Position>,
    pub pressed: bool,
}

impl InputEvent {
    fn resolve(key_id: u8, pressed: bool, model: Model) -> Self {
        let logical = model.logical_from_input(key_id);
        Self {
            key_id,
            logical,
            position: logical.and_then(|index| model.position(index)),
            pressed,
        }
    }
}

/// Enumerate every HID interface exposed by a supported Stream Dock.
///
/// # Errors
///
/// Returns [`Error::Hid`] if the platform HID API cannot be initialized.
pub fn enumerate_all() -> Result<Vec<DeviceInfo>> {
    let api = HidApi::new()?;
    Ok(api
        .device_list()
        .filter_map(|device| {
            let model = Model::from_ids(device.vendor_id(), device.product_id())?;
            Some(DeviceInfo {
                path: device.path().to_string_lossy().into_owned(),
                vendor_id: device.vendor_id(),
                product_id: device.product_id(),
                serial_number: device.serial_number().map(str::to_owned),
                manufacturer: device.manufacturer_string().map(str::to_owned),
                product: device.product_string().map(str::to_owned),
                release_number: device.release_number(),
                usage_page: device.usage_page(),
                usage: device.usage(),
                interface_number: device.interface_number(),
                model,
            })
        })
        .collect())
}

/// Enumerate only the vendor-defined command interfaces.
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
/// Returns [`Error::NotFound`] when no device is attached, and
/// [`enumerate`]'s errors otherwise.
pub fn first_vendor_interface() -> Result<DeviceInfo> {
    enumerate()?.into_iter().next().ok_or(Error::NotFound {
        expected_vendor_id: VENDOR_ID,
    })
}

/// Open the first supported device's vendor interface.
///
/// # Errors
///
/// Returns [`Error::NotFound`] when no device is attached, or an error from
/// [`StreamDockDevice::open`].
pub fn open_first() -> Result<StreamDockDevice> {
    StreamDockDevice::open(&first_vendor_interface()?)
}

/// A handle to a Stream Dock.
///
/// HID reads block, so open a second handle with
/// [`StreamDockDevice::open_reader`] when you need a dedicated input thread.
#[derive(Debug)]
pub struct StreamDockDevice {
    device: HidDevice,
    info: DeviceInfo,
}

impl StreamDockDevice {
    /// Open a handle for writing.
    ///
    /// # Errors
    ///
    /// Fails if the path is not a valid C string, the device cannot be opened
    /// (another process holds it, or it was unplugged), or blocking mode
    /// cannot be enabled.
    pub fn open(info: &DeviceInfo) -> Result<Self> {
        let api = HidApi::new()?;
        let path = CString::new(info.path.as_bytes())?;
        let device = api.open_path(&path)?;
        device.set_blocking_mode(true)?;
        Ok(Self {
            device,
            info: info.clone(),
        })
    }

    /// Open a second handle to the same interface, suitable for a blocking
    /// input reader thread.
    ///
    /// # Errors
    ///
    /// Same as [`StreamDockDevice::open`].
    pub fn open_reader(info: &DeviceInfo) -> Result<Self> {
        Self::open(info)
    }

    #[must_use]
    pub fn info(&self) -> &DeviceInfo {
        &self.info
    }

    #[must_use]
    pub fn model(&self) -> Model {
        self.info.model
    }

    /// Write one full output report.
    ///
    /// # Errors
    ///
    /// Returns [`Error::ShortWrite`] if the backend accepted fewer bytes than
    /// were offered, and [`Error::Hid`] if the write failed.
    pub fn write_report(&self, report: &Report) -> Result<()> {
        let written = self.device.write(report)?;
        if written != report.len() {
            return Err(Error::ShortWrite {
                written,
                expected: report.len(),
            });
        }
        Ok(())
    }

    /// `DIS`: wake the panel.
    ///
    /// # Errors
    ///
    /// Propagates write failures.
    pub fn wake(&self) -> Result<()> {
        self.write_report(&protocol::wake())
    }

    /// `HAN`: put the panel to sleep.
    ///
    /// # Errors
    ///
    /// Propagates write failures.
    pub fn sleep(&self) -> Result<()> {
        self.write_report(&protocol::sleep())
    }

    /// What the official app sends before painting keys: wake, brightness,
    /// the captured connect packet, then a full clear.
    ///
    /// # Errors
    ///
    /// Propagates write failures from any step.
    pub fn begin_session(&self, brightness: u8) -> Result<()> {
        self.wake()?;
        self.set_brightness(brightness)?;
        self.write_report(&protocol::session_hello())?;
        self.clear_all()
    }

    /// `STP`: commit the current frame.
    ///
    /// # Errors
    ///
    /// Propagates write failures.
    pub fn refresh(&self) -> Result<()> {
        self.write_report(&protocol::refresh())
    }

    /// `CONNECT`: keep the panel from sleeping.
    ///
    /// # Errors
    ///
    /// Propagates write failures.
    pub fn heartbeat(&self) -> Result<()> {
        self.write_report(&protocol::heartbeat())
    }

    /// `LIG`: set backlight brightness, clamped to 0..=100.
    ///
    /// # Errors
    ///
    /// Propagates write failures.
    pub fn set_brightness(&self, percent: u8) -> Result<()> {
        self.write_report(&protocol::set_brightness(percent))
    }

    /// Clear every key and commit.
    ///
    /// # Errors
    ///
    /// Propagates write failures.
    pub fn clear_all(&self) -> Result<()> {
        self.write_report(&protocol::clear_all())?;
        self.refresh()
    }

    /// Clear one key and commit.
    ///
    /// # Errors
    ///
    /// Returns [`Error::UnknownControl`] for an out-of-range index, and
    /// propagates write failures.
    pub fn clear_key(&self, logical: usize) -> Result<()> {
        let cell = self.cell(logical)?;
        self.write_report(&protocol::clear_key(cell.output_id))?;
        self.refresh()
    }

    /// Upload one already-encoded JPEG to a logical key and commit it.
    ///
    /// # Errors
    ///
    /// Returns [`Error::ImageTooLarge`] when the frame exceeds
    /// [`protocol::MAX_JPEG_BYTES`], [`Error::UnknownControl`] for an
    /// out-of-range index, and propagates write failures.
    pub fn set_key_jpeg(&self, logical: usize, jpeg: &[u8]) -> Result<()> {
        if jpeg.len() > protocol::MAX_JPEG_BYTES {
            return Err(Error::ImageTooLarge {
                len: jpeg.len(),
                limit: protocol::MAX_JPEG_BYTES,
            });
        }
        let cell = self.cell(logical)?;

        self.write_report(&protocol::image_header(jpeg.len(), cell.output_id)?)?;
        for chunk in protocol::image_chunks(jpeg) {
            self.write_report(&chunk)?;
        }
        self.refresh()
    }

    /// Encode and upload an image to a logical key.
    ///
    /// # Errors
    ///
    /// Returns [`Error::UnknownControl`] for an out-of-range index, and
    /// propagates encoding and write failures.
    pub fn set_key_image(&self, logical: usize, image: &image::DynamicImage) -> Result<()> {
        let cell = self.cell(logical)?;
        let jpeg = crate::image_util::encode_for_device(image, cell.size)?;
        self.set_key_jpeg(logical, &jpeg)
    }

    /// Every control this panel exposes.
    pub fn cells(&self) -> impl Iterator<Item = Cell> + use<> {
        self.model().cells()
    }

    fn cell(&self, logical: usize) -> Result<Cell> {
        self.model().cell(logical).ok_or(Error::UnknownControl {
            logical,
            model: self.model(),
        })
    }

    /// Read feature report `id`.
    ///
    /// This panel's descriptor has no feature reports; Windows answers
    /// "Incorrect function", so treat a failure here as expected.
    ///
    /// # Errors
    ///
    /// Propagates the HID failure.
    pub fn feature_report(&self, id: u8, length: usize) -> Result<Vec<u8>> {
        let mut buffer = vec![0u8; length.max(1)];
        buffer[0] = id;
        let read = self.device.get_feature_report(&mut buffer)?;
        buffer.truncate(read);
        Ok(buffer)
    }

    /// Read an input report by id.
    ///
    /// The vendor app reads the firmware string this way
    /// (`IOCTL_HID_GET_INPUT_REPORT`, 513 bytes, report id 0).
    ///
    /// # Errors
    ///
    /// Propagates the HID failure.
    pub fn input_report(&self, id: u8, length: usize) -> Result<Vec<u8>> {
        let mut buffer = vec![0u8; length.max(1)];
        buffer[0] = id;
        let read = self.device.get_input_report(&mut buffer)?;
        buffer.truncate(read);
        Ok(buffer)
    }

    /// Firmware string, e.g. `V3.HSV293S.02.009`.
    ///
    /// Reads it with an input report before any read thread starts, falling
    /// back to feature report 1 as sibling models do. `None` means the device
    /// answered neither way.
    #[must_use]
    pub fn firmware_version(&self) -> Option<String> {
        if let Some(text) = self
            .input_report(0x00, INPUT_REPORT_SIZE)
            .ok()
            .as_deref()
            .and_then(protocol::printable_text)
        {
            return Some(text);
        }
        self.feature_report(0x01, 32)
            .ok()
            .as_deref()
            .and_then(protocol::printable_text)
    }

    /// Send `VER` and collect input reports for `window`.
    ///
    /// Does not wake, clear, or change brightness.
    ///
    /// # Errors
    ///
    /// Propagates write and read failures.
    pub fn query_firmware(&self, window: Duration) -> Result<Vec<Vec<u8>>> {
        self.write_report(&protocol::firmware_query())?;
        let deadline = Instant::now() + window;
        let mut reports = Vec::new();
        while reports.len() < MAX_FIRMWARE_REPORTS {
            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                break;
            };
            let slice = remaining.min(MAX_SLICE);
            if let Some(report) = self.read_raw(slice)? {
                reports.push(report);
            }
        }
        Ok(reports)
    }

    /// One blocking input read. `None` means the timeout elapsed.
    ///
    /// # Errors
    ///
    /// Propagates HID failures.
    pub fn read_raw(&self, timeout: Duration) -> Result<Option<Vec<u8>>> {
        let timeout_ms = i32::try_from(timeout.as_millis()).unwrap_or(i32::MAX);
        let mut buffer = [0u8; protocol::REPORT_SIZE];
        let length = self.device.read_timeout(&mut buffer, timeout_ms)?;
        Ok((length > 0).then(|| buffer[..length].to_vec()))
    }

    /// Blocking read with timeout. `None` on timeout or a non-key report.
    ///
    /// # Errors
    ///
    /// Propagates HID failures.
    pub fn read_event(&self, timeout: Duration) -> Result<Option<InputEvent>> {
        let timeout_ms = i32::try_from(timeout.as_millis()).unwrap_or(i32::MAX);
        let mut buffer = [0u8; protocol::REPORT_SIZE];
        let length = self.device.read_timeout(&mut buffer, timeout_ms)?;
        if length == 0 {
            return Ok(None);
        }
        let Some(key) = protocol::parse_input(&buffer[..length]) else {
            return Ok(None);
        };
        Ok(Some(InputEvent::resolve(
            key.key_id,
            key.pressed,
            self.model(),
        )))
    }

    /// Restore the vendor logo and sleep the panel. Call this on clean exit.
    ///
    /// # Errors
    ///
    /// Propagates write failures.
    pub fn shutdown(&self) -> Result<()> {
        for report in protocol::shutdown() {
            self.write_report(&report)?;
        }
        Ok(())
    }
}
