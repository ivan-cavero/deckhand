//! hidapi backend for platforms without a native one yet.

use std::ffi::CString;
use std::io;
use std::sync::Mutex;

use hidapi::{HidApi, HidDevice};
use streamdock_core::model::Model;
use streamdock_core::{DeviceInfo, Error, Result, Transport};

/// One hidapi context for the whole process: building it enumerates the bus.
static CONTEXT: Mutex<Option<HidApi>> = Mutex::new(None);

fn hid_error(error: hidapi::HidError) -> Error {
    Error::Hid(io::Error::other(error.to_string()))
}

fn with_context<T>(action: impl FnOnce(&mut HidApi) -> Result<T>) -> Result<T> {
    let mut guard = CONTEXT.lock().map_err(|_| Error::LockPoisoned)?;
    if guard.is_none() {
        *guard = Some(HidApi::new().map_err(hid_error)?);
    }
    let api = guard.as_mut().ok_or(Error::LockPoisoned)?;
    action(api)
}

pub(crate) fn warm_up() -> Result<()> {
    with_context(|_| Ok(()))
}

pub(crate) fn enumerate_all() -> Result<Vec<DeviceInfo>> {
    with_context(|api| {
        api.refresh_devices().map_err(hid_error)?;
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
    })
}

pub(crate) fn open(path: &str) -> Result<Box<dyn Transport>> {
    with_context(|api| {
        let path = CString::new(path).map_err(|error| Error::Hid(io::Error::other(error)))?;
        let device = api.open_path(&path).map_err(hid_error)?;
        device.set_blocking_mode(true).map_err(hid_error)?;
        Ok(Box::new(Hidapi(device)) as Box<dyn Transport>)
    })
}

#[derive(Debug)]
struct Hidapi(HidDevice);

fn io_error(error: hidapi::HidError) -> io::Error {
    io::Error::other(error.to_string())
}

impl Transport for Hidapi {
    fn write(&self, data: &[u8]) -> io::Result<usize> {
        self.0.write(data).map_err(io_error)
    }

    fn read_timeout(&self, buffer: &mut [u8], timeout_ms: i32) -> io::Result<usize> {
        self.0.read_timeout(buffer, timeout_ms).map_err(io_error)
    }

    fn get_feature_report(&self, buffer: &mut [u8]) -> io::Result<usize> {
        self.0.get_feature_report(buffer).map_err(io_error)
    }

    fn get_input_report(&self, buffer: &mut [u8]) -> io::Result<usize> {
        self.0.get_input_report(buffer).map_err(io_error)
    }
}
