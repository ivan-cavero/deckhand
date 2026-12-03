//! Direct Windows HID backend.
//!
//! Replaces hidapi on Windows. hidapi builds its device list by opening every
//! HID interface on the machine, which measured ~150 ms here; this module asks
//! the Configuration Manager for the interface paths (~0.6 ms), keeps only the
//! ones whose USB ids belong to a supported model, and opens those directly.
//!
//! This is the only module in the workspace that uses `unsafe`. Each block
//! calls a Win32 function with pointers that point into locals or into buffers
//! that outlive the call; the overlapped I/O helpers never return while the
//! kernel can still write into a buffer.
#![allow(unsafe_code)]

use std::ffi::c_void;
use std::io;
use std::mem::{size_of, zeroed};
use std::os::windows::ffi::OsStrExt;
use std::ptr;

use streamdock_core::{DeviceInfo, Error, Model, Result, Transport};
use windows_sys::core::GUID;
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    CM_Get_Device_Interface_ListW, CM_Get_Device_Interface_List_SizeW,
    CM_GET_DEVICE_INTERFACE_LIST_PRESENT, CR_BUFFER_SMALL, CR_SUCCESS,
};
use windows_sys::Win32::Devices::HumanInterfaceDevice::{
    HidD_FreePreparsedData, HidD_GetAttributes, HidD_GetManufacturerString, HidD_GetPreparsedData,
    HidD_GetProductString, HidD_GetSerialNumberString, HidP_GetCaps, HIDD_ATTRIBUTES, HIDP_CAPS,
    HIDP_STATUS_SUCCESS,
};
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_IO_PENDING, ERROR_OPERATION_ABORTED, GENERIC_READ,
    GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, WriteFile, FILE_FLAG_OVERLAPPED, FILE_SHARE_READ, FILE_SHARE_WRITE,
    OPEN_EXISTING,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, ResetEvent, WaitForSingleObject, INFINITE,
};
use windows_sys::Win32::System::IO::{
    CancelIoEx, DeviceIoControl, GetOverlappedResult, OVERLAPPED,
};

/// `GUID_DEVINTERFACE_HID`.
const HID_GUID: GUID = GUID {
    data1: 0x4d1e_55b2,
    data2: 0xf16f,
    data3: 0x11cf,
    data4: [0x88, 0xcb, 0x00, 0x11, 0x11, 0x00, 0x00, 0x30],
};

/// `IOCTL_HID_GET_FEATURE`: `CTL_CODE(FILE_DEVICE_KEYBOARD, 100, METHOD_OUT_DIRECT, FILE_ANY_ACCESS)`.
const IOCTL_HID_GET_FEATURE: u32 = 0x000B_0192;
/// `IOCTL_HID_GET_INPUT_REPORT`: the same macro with function code 104.
const IOCTL_HID_GET_INPUT_REPORT: u32 = 0x000B_01A2;
/// Longest wait for a write or a control request before it is cancelled.
const IO_TIMEOUT_MS: u32 = 5_000;
/// Input report size when the driver does not report one (report id + 512).
const DEFAULT_INPUT_LEN: usize = 513;

#[allow(clippy::unnecessary_wraps)] // same signature as the portable backend
pub(crate) fn warm_up() -> Result<()> {
    Ok(())
}

fn last_error() -> io::Error {
    io::Error::last_os_error()
}

/// A Win32 handle that closes itself.
struct Owned(HANDLE);

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: `self.0` is a handle this struct owns and has not closed.
        unsafe { CloseHandle(self.0) };
    }
}

fn wide(text: &str) -> Vec<u16> {
    std::ffi::OsStr::new(text)
        .encode_wide()
        .chain(Some(0))
        .collect()
}

fn create(path: &str, access: u32, flags: u32) -> io::Result<Owned> {
    let path = wide(path);
    // SAFETY: `path` is a nul-terminated UTF-16 string that lives across the call.
    let handle = unsafe {
        CreateFileW(
            path.as_ptr(),
            access,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            ptr::null(),
            OPEN_EXISTING,
            flags,
            ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        Err(last_error())
    } else {
        Ok(Owned(handle))
    }
}

/// Report sizes and usage of an open interface.
fn caps(handle: HANDLE) -> Option<HIDP_CAPS> {
    let mut preparsed = 0_isize;
    // SAFETY: `preparsed` is a valid out pointer; it is freed below on success.
    if unsafe { HidD_GetPreparsedData(handle, &raw mut preparsed) } == 0 {
        return None;
    }
    // SAFETY: an all-zero `HIDP_CAPS` is a valid value for the out parameter.
    let mut caps: HIDP_CAPS = unsafe { zeroed() };
    // SAFETY: `preparsed` came from `HidD_GetPreparsedData` and is still alive.
    let status = unsafe { HidP_GetCaps(preparsed, &raw mut caps) };
    // SAFETY: frees the data obtained above, exactly once.
    unsafe { HidD_FreePreparsedData(preparsed) };
    (status == HIDP_STATUS_SUCCESS).then_some(caps)
}

fn hid_string(
    handle: HANDLE,
    read: unsafe extern "system" fn(HANDLE, *mut c_void, u32) -> u8,
) -> Option<String> {
    let mut buffer = [0_u16; 256];
    // SAFETY: the buffer is 512 bytes and the length passed is 512.
    let ok = unsafe { read(handle, buffer.as_mut_ptr().cast(), 512) };
    if ok == 0 {
        return None;
    }
    let end = buffer
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(buffer.len());
    let text = String::from_utf16_lossy(&buffer[..end]);
    (!text.is_empty()).then_some(text)
}

/// Value of a `prefix_xxxx` field in a lowercase device path.
fn hex_field(path: &str, prefix: &str, digits: usize) -> Option<u32> {
    let start = path.find(prefix)? + prefix.len();
    u32::from_str_radix(path.get(start..start + digits)?, 16).ok()
}

fn interface_paths() -> io::Result<Vec<String>> {
    loop {
        let mut length = 0_u32;
        // SAFETY: `length` is a valid out pointer; a null device id means "all".
        let status = unsafe {
            CM_Get_Device_Interface_List_SizeW(
                &raw mut length,
                &HID_GUID,
                ptr::null(),
                CM_GET_DEVICE_INTERFACE_LIST_PRESENT,
            )
        };
        if status != CR_SUCCESS {
            return Err(io::Error::other(format!(
                "CM_Get_Device_Interface_List_Size: {status:#x}"
            )));
        }
        let mut buffer = vec![0_u16; length as usize];
        // SAFETY: `buffer` holds `length` UTF-16 units, as the call requires.
        let status = unsafe {
            CM_Get_Device_Interface_ListW(
                &HID_GUID,
                ptr::null(),
                buffer.as_mut_ptr(),
                length,
                CM_GET_DEVICE_INTERFACE_LIST_PRESENT,
            )
        };
        if status == CR_BUFFER_SMALL {
            continue; // an interface arrived between the two calls
        }
        if status != CR_SUCCESS {
            return Err(io::Error::other(format!(
                "CM_Get_Device_Interface_List: {status:#x}"
            )));
        }
        return Ok(buffer
            .split(|&unit| unit == 0)
            .filter(|part| !part.is_empty())
            .map(String::from_utf16_lossy)
            .collect());
    }
}

pub(crate) fn enumerate_all() -> Result<Vec<DeviceInfo>> {
    let mut found = Vec::new();
    for path in interface_paths()? {
        let lower = path.to_ascii_lowercase();
        let (Some(vendor), Some(product)) =
            (hex_field(&lower, "vid_", 4), hex_field(&lower, "pid_", 4))
        else {
            continue;
        };
        let Ok(vendor_id) = u16::try_from(vendor) else {
            continue;
        };
        let Ok(product_id) = u16::try_from(product) else {
            continue;
        };
        let Some(model) = Model::from_ids(vendor_id, product_id) else {
            continue;
        };
        // Access 0: enough to query descriptors without taking the device.
        let Ok(handle) = create(&path, 0, 0) else {
            continue;
        };
        let mut attributes = HIDD_ATTRIBUTES {
            Size: u32::try_from(size_of::<HIDD_ATTRIBUTES>()).unwrap_or(0),
            VendorID: 0,
            ProductID: 0,
            VersionNumber: 0,
        };
        // SAFETY: `attributes.Size` is set and the pointer is to a live local.
        let release_number = if unsafe { HidD_GetAttributes(handle.0, &raw mut attributes) } != 0 {
            attributes.VersionNumber
        } else {
            0
        };
        let (usage_page, usage) =
            caps(handle.0).map_or((0, 0), |caps| (caps.UsagePage, caps.Usage));
        found.push(DeviceInfo {
            serial_number: hid_string(handle.0, HidD_GetSerialNumberString),
            manufacturer: hid_string(handle.0, HidD_GetManufacturerString),
            product: hid_string(handle.0, HidD_GetProductString),
            release_number,
            usage_page,
            usage,
            interface_number: hex_field(&lower, "&mi_", 2)
                .and_then(|value| i32::try_from(value).ok())
                .unwrap_or(-1),
            vendor_id,
            product_id,
            model,
            path,
        });
    }
    Ok(found)
}

pub(crate) fn open(path: &str) -> Result<Box<dyn Transport>> {
    let handle = create(path, GENERIC_READ | GENERIC_WRITE, FILE_FLAG_OVERLAPPED)?;
    let input_len = caps(handle.0)
        .map(|caps| usize::from(caps.InputReportByteLength))
        .filter(|&length| length > 0)
        .unwrap_or(DEFAULT_INPUT_LEN);
    // SAFETY: manual-reset, initially unsignalled, unnamed event.
    let event = unsafe { CreateEventW(ptr::null(), 1, 0, ptr::null()) };
    if event.is_null() {
        return Err(Error::Hid(last_error()));
    }
    Ok(Box::new(Win32Hid {
        handle,
        event: Owned(event),
        input_len,
    }))
}

/// One open HID interface using overlapped I/O, so reads can time out.
///
/// Calls take `&self` but are never concurrent on one handle (the trait is
/// `Send`, not `Sync`), so one event object per handle is enough.
struct Win32Hid {
    handle: Owned,
    event: Owned,
    input_len: usize,
}

impl std::fmt::Debug for Win32Hid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Win32Hid")
            .field("input_len", &self.input_len)
            .finish_non_exhaustive()
    }
}

// SAFETY: a Win32 handle may be used from any thread; the struct owns it.
unsafe impl Send for Win32Hid {}

impl Win32Hid {
    fn overlapped(&self) -> OVERLAPPED {
        // SAFETY: an all-zero OVERLAPPED is its documented initial state.
        let mut overlapped: OVERLAPPED = unsafe { zeroed() };
        overlapped.hEvent = self.event.0;
        // SAFETY: the event is a live handle owned by `self`.
        unsafe { ResetEvent(self.event.0) };
        overlapped
    }

    /// Wait for a started overlapped request. `Ok(None)` means it timed out and
    /// was cancelled; the buffer is safe to drop either way.
    fn finish(
        &self,
        started: i32,
        overlapped: &mut OVERLAPPED,
        timeout_ms: u32,
    ) -> io::Result<Option<usize>> {
        let mut transferred = 0_u32;
        if started == 0 {
            // SAFETY: reads the calling thread's last error.
            let code = unsafe { GetLastError() };
            if code != ERROR_IO_PENDING {
                return Err(io::Error::from_raw_os_error(
                    i32::try_from(code).unwrap_or(-1),
                ));
            }
            // SAFETY: the event is live.
            let waited = unsafe { WaitForSingleObject(self.event.0, timeout_ms) };
            if waited == WAIT_TIMEOUT {
                // SAFETY: cancels our own pending request, then waits for the
                // kernel to finish with the buffer before returning.
                unsafe { CancelIoEx(self.handle.0, overlapped) };
                // SAFETY: `overlapped` is the request just cancelled.
                let done = unsafe {
                    GetOverlappedResult(self.handle.0, overlapped, &raw mut transferred, 1)
                };
                if done != 0 {
                    return Ok(Some(transferred as usize)); // it finished first
                }
                // SAFETY: reads the calling thread's last error.
                return if unsafe { GetLastError() } == ERROR_OPERATION_ABORTED {
                    Ok(None)
                } else {
                    Err(last_error())
                };
            }
            if waited != WAIT_OBJECT_0 {
                return Err(last_error());
            }
        }
        // SAFETY: the request has completed, so this only reads its result.
        let done =
            unsafe { GetOverlappedResult(self.handle.0, overlapped, &raw mut transferred, 0) };
        if done == 0 {
            Err(last_error())
        } else {
            Ok(Some(transferred as usize))
        }
    }

    fn report_ioctl(&self, code: u32, data: &mut [u8]) -> io::Result<usize> {
        // Same call hidapi makes: the buffer is both the request (its first byte
        // is the report id) and the reply.
        let length = u32::try_from(data.len()).unwrap_or(u32::MAX);
        let mut overlapped = self.overlapped();
        let mut returned = 0_u32;
        // SAFETY: `data` is valid for `length` bytes and `finish` does not
        // return while the request is still pending.
        let started = unsafe {
            DeviceIoControl(
                self.handle.0,
                code,
                data.as_ptr().cast(),
                length,
                data.as_mut_ptr().cast(),
                length,
                &raw mut returned,
                &raw mut overlapped,
            )
        };
        let read = self
            .finish(started, &mut overlapped, IO_TIMEOUT_MS)?
            .ok_or_else(|| io::Error::from(io::ErrorKind::TimedOut))?;
        // Unnumbered reports: the count excludes the leading id byte.
        Ok(read + usize::from(data.first() == Some(&0)))
    }
}

impl Transport for Win32Hid {
    fn write(&self, data: &[u8]) -> io::Result<usize> {
        let mut overlapped = self.overlapped();
        let length = u32::try_from(data.len()).unwrap_or(u32::MAX);
        // SAFETY: `data` is valid for `length` bytes and `finish` does not
        // return while the request is still pending.
        let started = unsafe {
            WriteFile(
                self.handle.0,
                data.as_ptr(),
                length,
                ptr::null_mut(),
                &raw mut overlapped,
            )
        };
        self.finish(started, &mut overlapped, IO_TIMEOUT_MS)?
            .ok_or_else(|| io::Error::from(io::ErrorKind::TimedOut))
    }

    fn read_timeout(&self, buffer: &mut [u8], timeout_ms: i32) -> io::Result<usize> {
        let mut report = vec![0_u8; self.input_len];
        let mut overlapped = self.overlapped();
        let length = u32::try_from(report.len()).unwrap_or(u32::MAX);
        // SAFETY: `report` is valid for `length` bytes and `finish` does not
        // return while the request is still pending.
        let started = unsafe {
            ReadFile(
                self.handle.0,
                report.as_mut_ptr(),
                length,
                ptr::null_mut(),
                &raw mut overlapped,
            )
        };
        let wait = u32::try_from(timeout_ms).unwrap_or(INFINITE);
        let Some(read) = self.finish(started, &mut overlapped, wait)? else {
            return Ok(0);
        };
        // With report id 0 the id byte is framing, not data.
        let payload = if report.first() == Some(&0) {
            report.get(1..read)
        } else {
            report.get(..read)
        }
        .unwrap_or(&[]);
        let copied = payload.len().min(buffer.len());
        buffer[..copied].copy_from_slice(&payload[..copied]);
        Ok(copied)
    }

    fn get_feature_report(&self, buffer: &mut [u8]) -> io::Result<usize> {
        self.report_ioctl(IOCTL_HID_GET_FEATURE, buffer)
    }

    fn get_input_report(&self, buffer: &mut [u8]) -> io::Result<usize> {
        self.report_ioctl(IOCTL_HID_GET_INPUT_REPORT, buffer)
    }
}
