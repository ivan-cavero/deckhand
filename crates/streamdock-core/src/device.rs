//! Device discovery and the write handle.
//!
//! The 293SV3 exposes two HID interfaces: a vendor-defined control interface
//! (usage page `0xFFA0`) that carries this protocol, and a plain keyboard. Only
//! the former is used.

use std::collections::HashMap;
use std::ffi::CString;
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use hidapi::{HidApi, HidDevice};
#[cfg(feature = "serde")]
use serde::Serialize;

use crate::model::{Cell, Model, Position, USAGE_ID, USAGE_PAGE, VENDOR_ID};
use crate::protocol::{self, Report};
use crate::{Error, Result};

/// One hidapi context for the whole process.
///
/// `HidApi::new()` enumerates every HID interface on the machine, which costs
/// ~180 ms on Windows and is wasted once a device path is known. The context
/// is only needed to turn a path into a handle, so it is built once and shared.
static HID_CONTEXT: Mutex<Option<HidApi>> = Mutex::new(None);

/// Pay the one-time hidapi initialization cost now.
///
/// In a GUI this belongs off the main thread: it is ~170 ms of work that
/// happens exactly once per process, and doing it on the startup path makes
/// the window wait for no reason. A later [`StreamDockDevice::open`] then
/// finds the context ready.
///
/// # Errors
///
/// Returns [`Error::Hid`] if hidapi cannot initialize.
pub fn warm_up() -> Result<()> {
    with_hid_context(|_| Ok(()))
}

/// Run `action` with the process-wide hidapi context, creating it on first use.
fn with_hid_context<T>(action: impl FnOnce(&HidApi) -> Result<T>) -> Result<T> {
    let mut guard = HID_CONTEXT.lock().map_err(|_| Error::HidContextPoisoned)?;
    if guard.is_none() {
        *guard = Some(HidApi::new()?);
    }
    let api = guard.as_ref().ok_or(Error::HidContextPoisoned)?;
    action(api)
}

/// Maximum input report the vendor app reads (`IOCTL_HID_GET_INPUT_REPORT`).
const INPUT_REPORT_SIZE: usize = 513;
/// Longest single blocking read issued by [`StreamDockDevice::query_firmware`].
const MAX_SLICE: Duration = Duration::from_millis(250);
/// Firmware replies arrive within a few reports; more than this is noise.
const MAX_FIRMWARE_REPORTS: usize = 8;

/// One HID interface exposed by a supported device.
#[derive(Debug, Clone)]
#[cfg_attr(feature = "serde", derive(Serialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "camelCase"))]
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
///
/// The panel reports only the two edges; it does not repeat while a key is
/// held (verified: a 7.34 s hold produced one press and one release). How
/// long the key was down is therefore measured here, between the press and
/// the release, and reported on the release.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(Serialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "camelCase"))]
pub struct InputEvent {
    pub key_id: u8,
    pub logical: Option<usize>,
    pub position: Option<Position>,
    pub pressed: bool,
    /// How long the key had been down, set on a release when the matching
    /// press was seen. `None` on a press, on the first event for a key, and
    /// after a state reset (reconnect or watchdog).
    pub held: Option<Duration>,
}

impl InputEvent {
    fn resolve_held(key_id: u8, pressed: bool, held: Option<Duration>, model: Model) -> Self {
        let logical = model.logical_from_input(key_id);
        Self {
            key_id,
            logical,
            position: logical.and_then(|index| model.position(index)),
            pressed,
            held,
        }
    }
}

/// Remembers which keys are down, so a release can report a hold duration.
///
/// Over 220 measured edges press and release alternated, and Windows
/// duplicates every report to each open handle, so a dropped release is not
/// an expected firmware behaviour. This still never assumes strict
/// alternation: one orphaned press was seen once, unexplained. Each press
/// starts a fresh hold, so a repeated press on a key the tracker still
/// believes is down is a new hold rather than an error.
#[derive(Debug)]
pub struct KeyTracker {
    model: Model,
    down_since: HashMap<u8, Instant>,
}

impl KeyTracker {
    /// Track edges for `model`, so every event resolves to its logical cell.
    #[must_use]
    pub fn new(model: Model) -> Self {
        Self {
            model,
            down_since: HashMap::new(),
        }
    }

    /// Record one edge and return it with its hold duration filled in.
    ///
    /// A press records the current time. A release removes it and reports how
    /// long it was down, or `None` when no press was seen for that key.
    pub fn apply(&mut self, key_id: u8, pressed: bool) -> InputEvent {
        let held = if pressed {
            self.down_since.insert(key_id, Instant::now());
            None
        } else {
            self.down_since.remove(&key_id).map(|since| since.elapsed())
        };
        InputEvent::resolve_held(key_id, pressed, held, self.model)
    }

    /// Forget every held key. Call after a reconnect: a key that was down when
    /// the panel vanished cannot be trusted to release, and its hold must not
    /// stretch across the gap.
    pub fn reset(&mut self) {
        self.down_since.clear();
    }

    /// Which keys the tracker currently believes are down.
    #[must_use]
    pub fn held(&self) -> Vec<u8> {
        self.down_since.keys().copied().collect()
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
/// This enumerates once. [`StreamDockDevice::open`] does not enumerate, so
/// this is the cheapest way to go from "no handle" to "handle".
///
/// Enumeration itself costs ~170 ms on Windows because the platform backend
/// opens every HID interface on the machine before applying the VID filter.
/// A caller that already knows the path should use
/// [`StreamDockDevice::open_known`] instead.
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
    /// Encoded frames already produced for this panel, keyed by the hash of
    /// the source bytes and the target size.
    ///
    /// A profile switch re-encodes the same images every time; this turns
    /// that into a lookup. The cache converges naturally because the key
    /// space is the set of images actually used.
    cache: Mutex<HashMap<FrameKey, Arc<Vec<u8>>>>,
    /// Which keys are down, so a release can report how long it was held.
    keys: Mutex<KeyTracker>,
}

/// Identity of one encoded frame: the source pixels plus the panel size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct FrameKey {
    digest: u64,
    size: crate::PanelSize,
}

/// Content hash of an image's pixels.
///
/// Hashing 95x95 RGB is ~27 000 bytes of memory reads, microseconds against
/// the ~300 µs encode it replaces. Reusing the same `DynamicImage` value
/// between a cache hit and its later re-use yields the same digest, which is
/// the contract the cache relies on.
fn frame_digest(image: &image::DynamicImage) -> u64 {
    // `DefaultHasher` is deterministic, unlike `RandomState`, which reseeds on
    // every construction. A per-call random seed would give the same image a
    // different digest each time and the cache would never hit.
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    image.as_bytes().hash(&mut hasher);
    hasher.finish()
}

impl StreamDockDevice {
    /// Open a handle for writing.
    ///
    /// Does not enumerate. The path is already known, and a full HID
    /// enumeration costs ~180 ms on Windows because it opens every HID
    /// interface on the machine. The first call in a process must still
    /// initialize the hidapi context; every later call skips enumeration.
    ///
    /// # Errors
    ///
    /// Fails if the path is not a valid C string, the device cannot be opened
    /// (another process holds it, or it was unplugged), or blocking mode
    /// cannot be enabled.
    pub fn open(info: &DeviceInfo) -> Result<Self> {
        with_hid_context(|api| {
            let path = CString::new(info.path.as_bytes())?;
            let device = api.open_path(&path)?;
            device.set_blocking_mode(true)?;
            Ok(Self {
                device,
                info: info.clone(),
                cache: Mutex::new(HashMap::new()),
                keys: Mutex::new(KeyTracker::new(info.model)),
            })
        })
    }

    /// Open a handle straight from a known device path, skipping enumeration.
    ///
    /// This is the fast recovery path: a reconnect can open in ~1 ms using the
    /// path from the previous [`DeviceInfo`] instead of paying the ~170 ms
    /// enumeration. The trade-off is that it does not verify the device is
    /// still the same model; pass the `info` you already hold to
    /// [`StreamDockDevice::open`] when that check matters.
    ///
    /// # Errors
    ///
    /// Fails if the path is not a valid C string or the device cannot be
    /// opened.
    pub fn open_known(path: &str, model: Model) -> Result<Self> {
        let info = DeviceInfo {
            path: path.to_owned(),
            vendor_id: VENDOR_ID,
            product_id: crate::model::PRODUCT_ID_293SV3,
            serial_number: None,
            manufacturer: None,
            product: None,
            release_number: 0,
            usage_page: USAGE_PAGE,
            usage: USAGE_ID,
            interface_number: 0,
            model,
        };
        Self::open(&info)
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
    /// This is [`StreamDockDevice::begin_session_preserving`] plus the clear.
    ///
    /// # Errors
    ///
    /// Propagates write failures from any step.
    pub fn begin_session(&self, brightness: u8) -> Result<()> {
        self.begin_session_preserving(brightness)?;
        self.clear_all()
    }

    /// Session open **without** clearing the panel.
    ///
    /// The 293SV3 keeps its framebuffer across a process exit and across
    /// sleep/wake: a key press wakes the panel and the last painted keys are
    /// still there (verified on hardware). So a restart that knows the
    /// on-screen content has not changed can skip the repaint entirely.
    ///
    /// Only skip the clear when the caller really is restoring the same
    /// content. A clear is cheap (~0.2 ms); a wrong screen is not.
    ///
    /// # Errors
    ///
    /// Propagates write failures from any step.
    pub fn begin_session_preserving(&self, brightness: u8) -> Result<()> {
        self.wake()?;
        self.set_brightness(brightness)?;
        self.write_report(&protocol::session_hello())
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
    /// Returns [`Error::UnknownControl`] for an out-of-range index, and
    /// propagates write failures. The `10 KiB` limit is enforced in
    /// [`protocol::image_header`], the one place that builds the wire header.
    pub fn set_key_jpeg(&self, logical: usize, jpeg: &[u8]) -> Result<()> {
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
        self.set_key_jpeg(cell.logical, &jpeg)
    }

    /// Paint a whole panel in one commit.
    ///
    /// `frames` is indexed by logical control. `None` means "no content for
    /// this cell", which is how a profile with unassigned keys avoids wasting
    /// bandwidth and USB time on it. Images are encoded **in parallel** and
    /// only one `STP` is sent at the end, instead of one per key.
    ///
    /// This is the startup and profile-switch path: it replaces 18
    /// encode+upload+commit cycles with 18 uploads and a single commit.
    ///
    /// # Errors
    ///
    /// Returns [`Error::UnknownControl`] when `frames` is longer than the
    /// panel's control count, and propagates encoding and write failures.
    pub fn paint_panel(&self, frames: &[Option<&image::DynamicImage>]) -> Result<()> {
        let model = self.model();
        if frames.len() > model.key_count() {
            return Err(Error::UnknownControl {
                logical: frames.len(),
                model,
            });
        }

        // Pair every assigned cell with its source so encode order is fixed.
        let sources: Vec<(usize, &image::DynamicImage, crate::PanelSize)> = frames
            .iter()
            .enumerate()
            .filter_map(|(logical, frame)| {
                let cell = model.cell(logical)?;
                frame.map(|image| (logical, image, cell.size))
            })
            .collect();

        // Split cached frames from ones that still need encoding, then encode
        // only the misses. A profile switch usually hits every single key.
        let mut needed = Vec::new();
        let mut keys = Vec::with_capacity(sources.len());
        let mut cached: Vec<Option<Arc<Vec<u8>>>> = Vec::with_capacity(sources.len());
        for (_, image, size) in &sources {
            let key = FrameKey {
                digest: frame_digest(image),
                size: *size,
            };
            let hit = self
                .cache
                .lock()
                .map_err(|_| Error::HidContextPoisoned)?
                .get(&key)
                .cloned();
            if hit.is_none() {
                needed.push((*image, *size));
            }
            keys.push(key);
            cached.push(hit);
        }
        let fresh = crate::image_util::encode_many(&needed)?;

        let mut fresh = fresh.into_iter();
        let mut encoded: Vec<Arc<Vec<u8>>> = Vec::with_capacity(sources.len());
        let mut store: Vec<(FrameKey, Arc<Vec<u8>>)> = Vec::new();
        for (key, hit) in keys.into_iter().zip(cached) {
            if let Some(jpeg) = hit {
                encoded.push(jpeg);
            } else {
                let jpeg = Arc::new(fresh.next().ok_or(Error::EncodePanicked)?);
                store.push((key, Arc::clone(&jpeg)));
                encoded.push(jpeg);
            }
        }
        if let Ok(mut cache) = self.cache.lock() {
            cache.extend(store);
        }

        for ((logical, _, _), jpeg) in sources.iter().zip(encoded) {
            let cell = model.cell(*logical).ok_or(Error::UnknownControl {
                logical: *logical,
                model,
            })?;
            self.write_report(&protocol::image_header(jpeg.len(), cell.output_id)?)?;
            for chunk in protocol::image_chunks(&jpeg) {
                self.write_report(&chunk)?;
            }
        }

        // One commit for the whole panel.
        self.refresh()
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
            .and_then(protocol::firmware_string)
        {
            return Some(text);
        }
        self.feature_report(0x01, 32)
            .ok()
            .as_deref()
            .and_then(protocol::firmware_string)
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
        let mut tracker = self.keys.lock().map_err(|_| Error::LockPoisoned)?;
        Ok(Some(tracker.apply(key.key_id, key.pressed)))
    }

    /// Forget which keys are held.
    ///
    /// Call after a reconnect, or when input has been silent long enough that
    /// a release may have been dropped. Without this, the next release for
    /// that key would report the whole gap as a hold.
    ///
    /// # Errors
    ///
    /// Returns [`Error::LockPoisoned`] if the key tracker was poisoned.
    pub fn reset_key_state(&self) -> Result<()> {
        self.keys.lock().map_err(|_| Error::LockPoisoned)?.reset();
        Ok(())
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

#[cfg(test)]
mod tests {
    use image::{DynamicImage, Rgb, RgbImage};

    use super::frame_digest;
    use super::KeyTracker;
    use crate::MODEL_293SV3;

    #[test]
    fn a_release_reports_how_long_the_key_was_held() {
        // Hardware: a 2.70 s hold produced exactly one press and one release,
        // so the duration has to be measured here.
        let mut tracker = KeyTracker::new(MODEL_293SV3);
        let press = tracker.apply(13, true);
        assert!(press.pressed);
        assert_eq!(press.held, None, "a press has no duration yet");
        assert_eq!(press.logical, Some(0), "id 13 is the top-left key");

        let release = tracker.apply(13, false);
        assert!(!release.pressed);
        let held = release.held.expect("the press was seen");
        assert!(held >= std::time::Duration::ZERO);
    }

    #[test]
    fn a_release_without_a_press_has_no_duration() {
        // Press and release normally alternate, but the tracker is the only
        // thing that could notice a gap, so a lone release must not invent a
        // hold out of nowhere.
        let mut tracker = KeyTracker::new(MODEL_293SV3);
        let release = tracker.apply(11, false);
        assert_eq!(release.held, None);
        assert!(tracker.held().is_empty());
    }

    #[test]
    fn a_repeated_press_starts_a_new_hold() {
        // Seen once in 220 edges: a second press with no release between. The
        // second press must restart the clock rather than report the gap.
        let mut tracker = KeyTracker::new(MODEL_293SV3);
        tracker.apply(10, true);
        let second = tracker.apply(10, true);
        assert_eq!(second.held, None);
        assert_eq!(tracker.held(), vec![10]);
    }

    #[test]
    fn reset_forgets_every_held_key() {
        let mut tracker = KeyTracker::new(MODEL_293SV3);
        tracker.apply(13, true);
        tracker.apply(10, true);
        tracker.reset();
        assert!(tracker.held().is_empty());
        assert_eq!(tracker.apply(13, false).held, None);
    }

    #[test]
    fn the_same_pixels_hash_the_same_every_time() {
        // The cache keys on this digest. `DefaultHasher` is deterministic, so
        // two calls must agree; a random-seeded hasher would break the cache
        // while still compiling.
        let image = DynamicImage::ImageRgb8(RgbImage::from_pixel(95, 95, Rgb([3, 5, 7])));
        assert_eq!(frame_digest(&image), frame_digest(&image.clone()));
    }

    #[test]
    fn different_pixels_hash_differently() {
        let a = DynamicImage::ImageRgb8(RgbImage::from_pixel(95, 95, Rgb([0, 0, 0])));
        let mut b = RgbImage::from_pixel(95, 95, Rgb([0, 0, 0]));
        b.put_pixel(0, 0, Rgb([1, 0, 0]));
        assert_ne!(frame_digest(&a), frame_digest(&DynamicImage::ImageRgb8(b)));
    }
}
