use std::ffi::CString;

use hidapi::{HidApi, HidDevice};
use serde::Serialize;

use crate::model::{Model, Position, USAGE_ID, USAGE_PAGE};
use crate::protocol;
use crate::{Error, Result};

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
    /// command protocol (the second interface is a normal keyboard).
    pub fn is_vendor_interface(&self) -> bool {
        self.usage_page == USAGE_PAGE && self.usage == USAGE_ID
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InputEvent {
    pub key_id: u8,
    pub logical: Option<usize>,
    pub position: Option<Position>,
    pub pressed: bool,
}

/// Enumerate every HID interface exposed by a supported Stream Dock.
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
pub fn enumerate() -> Result<Vec<DeviceInfo>> {
    Ok(enumerate_all()?
        .into_iter()
        .filter(DeviceInfo::is_vendor_interface)
        .collect())
}

/// Open the first supported device's vendor interface.
pub fn open_first() -> Result<StreamDockDevice> {
    let devices = enumerate()?;
    let info = devices.first().ok_or(Error::NotFound)?;
    StreamDockDevice::open(info)
}

/// A writable handle to a Stream Dock.
///
/// HID reads block, so open a second handle with [`StreamDockDevice::open_reader`]
/// when you need a dedicated input thread.
pub struct StreamDockDevice {
    device: HidDevice,
    info: DeviceInfo,
}

impl StreamDockDevice {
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
    pub fn open_reader(info: &DeviceInfo) -> Result<Self> {
        Self::open(info)
    }

    pub fn info(&self) -> &DeviceInfo {
        &self.info
    }

    pub fn model(&self) -> Model {
        self.info.model
    }

    pub fn write_report(&self, report: &[u8]) -> Result<()> {
        let written = self.device.write(report)?;
        if written != report.len() {
            return Err(Error::Io(std::io::Error::new(
                std::io::ErrorKind::WriteZero,
                format!(
                    "short HID write: wrote {written} of {} bytes",
                    report.len()
                ),
            )));
        }
        Ok(())
    }

    pub fn wake(&self) -> Result<()> {
        self.write_report(&protocol::wake())
    }

    /// `HAN`. The panel sleeps as soon as this report is written.
    pub fn sleep(&self) -> Result<()> {
        self.write_report(&protocol::sleep())
    }

    /// What the official app sends before painting keys: wake, brightness,
    /// the captured connect packet, then a full clear.
    pub fn begin_session(&self, brightness: u8) -> Result<()> {
        self.wake()?;
        self.set_brightness(brightness)?;
        self.write_report(&protocol::session_hello())?;
        self.clear_all()
    }

    pub fn refresh(&self) -> Result<()> {
        self.write_report(&protocol::refresh())
    }

    pub fn heartbeat(&self) -> Result<()> {
        self.write_report(&protocol::heartbeat())
    }

    pub fn set_brightness(&self, percent: u8) -> Result<()> {
        self.write_report(&protocol::set_brightness(percent))
    }

    pub fn clear_all(&self) -> Result<()> {
        self.write_report(&protocol::clear_all())?;
        self.refresh()
    }

    pub fn clear_key(&self, logical: usize) -> Result<()> {
        let output_id = self
            .model()
            .output_id(logical)
            .ok_or(Error::MissingVendorInterface)?;
        self.write_report(&protocol::clear_key(output_id))?;
        self.refresh()
    }

    /// Upload one already-encoded JPEG to a logical key and commit it.
    pub fn set_key_jpeg(&self, logical: usize, jpeg: &[u8]) -> Result<()> {
        if jpeg.len() > 10_240 {
            return Err(Error::ImageTooLarge(jpeg.len()));
        }

        let output_id = self
            .model()
            .output_id(logical)
            .ok_or(Error::MissingVendorInterface)?;

        self.write_report(&protocol::image_header(jpeg.len(), output_id))?;
        for chunk in protocol::image_chunks(jpeg) {
            self.write_report(&chunk)?;
        }
        self.refresh()
    }

    /// Encode and upload an image to a logical key.
    pub fn set_key_image(&self, logical: usize, image: &image::DynamicImage) -> Result<()> {
        let size = self.model().image_size(logical);
        let jpeg = crate::image_util::encode_for_device(image, size)?;
        self.set_key_jpeg(logical, &jpeg)
    }

    /// Read feature report `id`. This panel's descriptor has no feature
    /// reports; Windows returns "Incorrect function".
    pub fn feature_report(&self, id: u8, length: usize) -> Result<Vec<u8>> {
        let mut buffer = vec![0u8; length.max(1)];
        buffer[0] = id;
        let read = self.device.get_feature_report(&mut buffer)?;
        buffer.truncate(read);
        Ok(buffer)
    }

    /// Read an input report by id. The official app reads the firmware string
    /// this way (`IOCTL_HID_GET_INPUT_REPORT`, 513 bytes, report id 0).
    pub fn input_report(&self, id: u8, length: usize) -> Result<Vec<u8>> {
        let mut buffer = vec![0u8; length.max(1)];
        buffer[0] = id;
        let read = self.device.get_input_report(&mut buffer)?;
        buffer.truncate(read);
        Ok(buffer)
    }

    /// Firmware string, e.g. `V3.HSV293S.02.009`.
    ///
    /// The official app reads it with an input report before starting its
    /// read thread. Feature report 1 is the fallback used by other models.
    pub fn firmware_version(&self) -> Option<String> {
        if let Some(text) = self
            .input_report(0x00, 513)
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

    /// Send `CRT VER` and collect input reports for `window`. This does not
    /// wake, clear, or change brightness.
    pub fn query_firmware(&self, window: std::time::Duration) -> Result<Vec<Vec<u8>>> {
        self.write_report(&protocol::firmware_query())?;
        let deadline = std::time::Instant::now() + window;
        let mut reports = Vec::new();
        while std::time::Instant::now() < deadline && reports.len() < 8 {
            let remaining = deadline
                .saturating_duration_since(std::time::Instant::now())
                .as_millis()
                .min(250) as i32;
            if let Some(report) = self.read_raw(remaining.max(1))? {
                reports.push(report);
            }
        }
        Ok(reports)
    }

    /// One blocking input read. `None` means the timeout elapsed.
    pub fn read_raw(&self, timeout_ms: i32) -> Result<Option<Vec<u8>>> {
        let mut buffer = [0u8; protocol::REPORT_SIZE];
        let length = self.device.read_timeout(&mut buffer, timeout_ms)?;
        if length == 0 {
            return Ok(None);
        }
        Ok(Some(buffer[..length].to_vec()))
    }

    /// Blocking read with timeout. Returns `None` on timeout.
    pub fn read_event(&self, timeout_ms: i32) -> Result<Option<InputEvent>> {
        let mut buffer = [0u8; protocol::REPORT_SIZE];
        let length = self.device.read_timeout(&mut buffer, timeout_ms)?;
        if length == 0 {
            return Ok(None);
        }
        let Some((key_id, pressed)) = protocol::parse_input(&buffer[..length]) else {
            return Ok(None);
        };
        let logical = self.model().logical_from_input(key_id);
        Ok(Some(InputEvent {
            key_id,
            logical,
            position: logical.and_then(|index| self.model().position(index)),
            pressed,
        }))
    }

    /// Restore the vendor logo and sleep the panel. Call this on clean exit.
    pub fn shutdown(&self) -> Result<()> {
        for report in protocol::shutdown() {
            self.write_report(&report)?;
        }
        Ok(())
    }
}
