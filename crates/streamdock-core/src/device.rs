//! Device discovery and the write handle.
//!
//! The 293SV3 exposes two HID interfaces: a vendor-defined control interface
//! (usage page `0xFFA0`) that carries this protocol, and a plain keyboard. Only
//! the former is used.

use std::collections::{HashMap, VecDeque};
use std::ffi::CString;
use std::fmt;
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

/// Upper bound on cached frames.
///
/// A profile rarely uses more than the panel's 18 controls, so this leaves
/// room for a few profiles. Generated frames (a clock, an animation) are
/// never looked up twice, so an unbounded map would grow with content that is
/// new every frame instead of converging on a working set.
const MAX_CACHED_FRAMES: usize = 64;

/// The byte-level HID backend, behind a trait so the driver's own logic can be
/// tested without a physical panel.
///
/// The method names and signatures mirror [`HidDevice`] exactly, so the trait
/// is invisible in every call site inside this module. Only the four
/// operations the driver actually uses are here; nothing is added "for
/// completeness".
trait Transport: fmt::Debug + Send {
    fn write(&self, data: &[u8]) -> std::result::Result<usize, hidapi::HidError>;
    fn read_timeout(
        &self,
        buffer: &mut [u8],
        timeout_ms: i32,
    ) -> std::result::Result<usize, hidapi::HidError>;
    fn get_feature_report(&self, buffer: &mut [u8])
        -> std::result::Result<usize, hidapi::HidError>;
    fn get_input_report(&self, buffer: &mut [u8]) -> std::result::Result<usize, hidapi::HidError>;
}

impl Transport for HidDevice {
    fn write(&self, data: &[u8]) -> std::result::Result<usize, hidapi::HidError> {
        HidDevice::write(self, data)
    }

    fn read_timeout(
        &self,
        buffer: &mut [u8],
        timeout_ms: i32,
    ) -> std::result::Result<usize, hidapi::HidError> {
        HidDevice::read_timeout(self, buffer, timeout_ms)
    }

    fn get_feature_report(
        &self,
        buffer: &mut [u8],
    ) -> std::result::Result<usize, hidapi::HidError> {
        HidDevice::get_feature_report(self, buffer)
    }

    fn get_input_report(&self, buffer: &mut [u8]) -> std::result::Result<usize, hidapi::HidError> {
        HidDevice::get_input_report(self, buffer)
    }
}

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
    with_hid_context_mut(|api| action(api))
}

/// Run `action` with the context mutably, for the one operation that needs it:
/// refreshing the device list in place instead of building a second context.
fn with_hid_context_mut<T>(action: impl FnOnce(&mut HidApi) -> Result<T>) -> Result<T> {
    let mut guard = HID_CONTEXT.lock().map_err(|_| Error::HidContextPoisoned)?;
    if guard.is_none() {
        *guard = Some(HidApi::new()?);
    }
    let api = guard.as_mut().ok_or(Error::HidContextPoisoned)?;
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
    /// Platform device path, as hidapi reports it.
    pub path: String,
    /// USB vendor id.
    pub vendor_id: u16,
    /// USB product id.
    pub product_id: u16,
    /// Device serial number, when the descriptor exposes one.
    pub serial_number: Option<String>,
    /// Manufacturer string from the descriptor.
    pub manufacturer: Option<String>,
    /// Product string from the descriptor.
    pub product: Option<String>,
    /// USB `bcdDevice`. This is not the firmware string.
    pub release_number: u16,
    /// HID usage page of this interface.
    pub usage_page: u16,
    /// HID usage id of this interface.
    pub usage: u16,
    /// USB interface number this HID interface belongs to.
    pub interface_number: i32,
    /// Model matched from the vendor and product ids.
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
    /// The id the panel reports, not the logical index.
    pub key_id: u8,
    /// Logical control this id maps to, when the model knows it.
    pub logical: Option<usize>,
    /// Place on the on-screen mirror, resolved from the model.
    pub position: Option<Position>,
    /// `true` for a press, `false` for a release.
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
/// Reuses the process-wide context and refreshes its device list, instead of
/// building a second context: a cold start that calls [`warm_up`] and then
/// enumerates would otherwise pay the platform initialization twice.
///
/// # Errors
///
/// Returns [`Error::Hid`] if the platform HID API cannot be initialized or
/// the device list cannot be refreshed.
pub fn enumerate_all() -> Result<Vec<DeviceInfo>> {
    with_hid_context_mut(|api| {
        api.refresh_devices()?;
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
    device: Box<dyn Transport>,
    info: DeviceInfo,
    /// Encoded frames already produced for this panel, keyed by the hash of
    /// the source bytes and the target size.
    ///
    /// A profile switch re-encodes the same images every time; this turns
    /// that into a lookup. It is bounded because generated frames (a clock,
    /// an animation) are new every repaint and would otherwise grow without
    /// limit; see [`MAX_CACHED_FRAMES`].
    cache: Mutex<FrameCache>,
    /// Which keys are down, so a release can report how long it was held.
    keys: Mutex<KeyTracker>,
}

/// Identity of one encoded frame: the source pixels plus the panel size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct FrameKey {
    digest: u64,
    size: crate::PanelSize,
}

/// A bounded map of encoded frames.
///
/// Insertion order is tracked alongside the map so the oldest frame is the
/// one evicted when the cache is full. That keeps memory flat for content that
/// is never reused (a clock or an animation), where a plain `HashMap` would
/// grow without bound.
#[derive(Debug, Default)]
struct FrameCache {
    frames: HashMap<FrameKey, Arc<Vec<u8>>>,
    order: VecDeque<FrameKey>,
}

impl FrameCache {
    fn get(&self, key: &FrameKey) -> Option<Arc<Vec<u8>>> {
        self.frames.get(key).cloned()
    }

    /// Store `frame`, evicting the oldest entry when the cache is full.
    ///
    /// A key that is already cached keeps its place in the eviction order: it
    /// is still the same bytes, so its age does not change.
    fn insert(&mut self, key: FrameKey, frame: Arc<Vec<u8>>) {
        if let std::collections::hash_map::Entry::Occupied(mut entry) = self.frames.entry(key) {
            entry.insert(frame);
            return;
        }
        while self.order.len() >= MAX_CACHED_FRAMES {
            if let Some(oldest) = self.order.pop_front() {
                self.frames.remove(&oldest);
            }
        }
        self.order.push_back(key);
        self.frames.insert(key, frame);
    }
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

/// USB metadata for a device whose interface was never enumerated.
///
/// Only the path and the model are known, so the identity fields are derived
/// from the model rather than hardcoded: a second model would otherwise inherit
/// this panel's ids.
fn info_for_path(path: &str, model: Model) -> DeviceInfo {
    DeviceInfo {
        path: path.to_owned(),
        vendor_id: model.vendor_id(),
        product_id: model.product_id(),
        serial_number: None,
        manufacturer: None,
        product: None,
        release_number: 0,
        usage_page: model.usage_page(),
        usage: model.usage_id(),
        interface_number: 0,
        model,
    }
}

impl StreamDockDevice {
    /// Build a handle over a synthetic transport. Test-only: the real handle
    /// always comes from [`StreamDockDevice::open`].
    #[cfg(test)]
    fn with_transport(transport: Box<dyn Transport>, model: Model) -> Self {
        Self {
            device: transport,
            info: info_for_path("mock", model),
            cache: Mutex::new(FrameCache::default()),
            keys: Mutex::new(KeyTracker::new(model)),
        }
    }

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
                device: Box::new(device),
                info: info.clone(),
                cache: Mutex::new(FrameCache::default()),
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
        Self::open(&info_for_path(path, model))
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

    /// The device this handle was opened from.
    #[must_use]
    pub fn info(&self) -> &DeviceInfo {
        &self.info
    }

    /// Model of this panel, as matched at discovery.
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
        self.upload_jpeg(cell, jpeg)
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
        self.upload_jpeg(cell, &jpeg)
    }

    /// Upload one encoded JPEG for an already resolved cell and commit it.
    ///
    /// The single place that turns a JPEG into wire traffic, so the header,
    /// the chunks and the commit cannot drift apart between the per-key entry
    /// points.
    fn upload_jpeg(&self, cell: Cell, jpeg: &[u8]) -> Result<()> {
        self.write_report(&protocol::image_header(jpeg.len(), cell.output_id)?)?;
        for chunk in protocol::image_chunks(jpeg) {
            self.write_report(&chunk)?;
        }
        self.refresh()
    }

    /// Paint a whole panel in one commit.
    ///
    /// `frames` is indexed by logical control. `None` means **this cell is not
    /// touched**: it keeps whatever it is already showing, so a profile with
    /// unassigned keys avoids wasting bandwidth and USB time on it. To blank a
    /// cell, call [`StreamDockDevice::clear_key`].
    ///
    /// Images are encoded **in parallel** and only one `STP` is sent at the
    /// end, instead of one per key.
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

        // Resolve every frame against the cache under one lock, then release
        // it before encoding: encoding is milliseconds of CPU that no other
        // thread should wait on.
        let keys: Vec<FrameKey> = sources
            .iter()
            .map(|(_, image, size)| FrameKey {
                digest: frame_digest(image),
                size: *size,
            })
            .collect();
        let hits: Vec<Option<Arc<Vec<u8>>>> = {
            let cache = self.cache.lock().map_err(|_| Error::LockPoisoned)?;
            keys.iter().map(|key| cache.get(key)).collect()
        };

        // Encode only the misses; a profile switch usually hits every key.
        let needed: Vec<(&image::DynamicImage, crate::PanelSize)> = sources
            .iter()
            .zip(&hits)
            .filter_map(|((_, image, size), hit)| hit.is_none().then_some((*image, *size)))
            .collect();
        let fresh = crate::image_util::encode_many(&needed)?;

        let mut fresh = fresh.into_iter();
        let mut encoded: Vec<Arc<Vec<u8>>> = Vec::with_capacity(sources.len());
        let mut store: Vec<(FrameKey, Arc<Vec<u8>>)> = Vec::new();
        for (key, hit) in keys.into_iter().zip(hits) {
            if let Some(jpeg) = hit {
                encoded.push(jpeg);
            } else {
                let jpeg = Arc::new(fresh.next().ok_or(Error::Internal {
                    message: "encode_many returned fewer frames than misses",
                })?);
                store.push((key, Arc::clone(&jpeg)));
                encoded.push(jpeg);
            }
        }
        // Best effort: a poisoned cache is not a reason to skip the upload, and
        // the read above already reported a poisoned lock.
        if let Ok(mut cache) = self.cache.lock() {
            for (key, jpeg) in store {
                cache.insert(key, jpeg);
            }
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
    use std::collections::VecDeque;
    use std::sync::Mutex;

    use image::{DynamicImage, Rgb, RgbImage};

    use super::{
        frame_digest, info_for_path, FrameCache, FrameKey, KeyTracker, StreamDockDevice, Transport,
        MAX_CACHED_FRAMES,
    };
    use crate::protocol::{self, Report};
    use crate::MODEL_293SV3;

    /// A transport that records writes and replays canned input reports, so
    /// the driver's write paths can be asserted byte for byte without a panel.
    ///
    /// Cloning it shares the same recorded state, so a test keeps a handle
    /// after the device has taken ownership of another clone.
    #[derive(Debug, Default, Clone)]
    struct MockTransport {
        state: std::sync::Arc<Mutex<MockState>>,
    }

    #[derive(Debug, Default)]
    struct MockState {
        writes: Vec<Report>,
        reads: VecDeque<Vec<u8>>,
        short_write: Option<usize>,
    }

    impl MockTransport {
        fn new() -> Self {
            Self::default()
        }

        fn with_reads(reports: impl IntoIterator<Item = Vec<u8>>) -> Self {
            let transport = Self::default();
            transport.state.lock().expect("test lock").reads = reports.into_iter().collect();
            transport
        }

        fn writes(&self) -> Vec<Report> {
            self.state.lock().expect("test lock").writes.clone()
        }

        /// The command word (`DIS`, `LIG`, `BAT`, ...) of every full command
        /// report written, in order. Image chunks are not commands and are
        /// skipped: they have no `CRT` header.
        fn commands(&self) -> Vec<Vec<u8>> {
            self.writes()
                .iter()
                .filter(|report| &report[1..4] == b"CRT")
                .map(|report| report[6..16].to_vec())
                .collect()
        }

        /// Number of image data reports written (those without a `CRT`
        /// header), i.e. the JPEG chunks.
        fn chunks(&self) -> usize {
            self.writes()
                .iter()
                .filter(|report| &report[1..4] != b"CRT")
                .count()
        }
    }

    impl Transport for MockTransport {
        fn write(&self, data: &[u8]) -> Result<usize, hidapi::HidError> {
            let mut report = [0_u8; protocol::REPORT_SIZE];
            report.copy_from_slice(data);
            let mut state = self.state.lock().expect("test lock");
            state.writes.push(report);
            Ok(state.short_write.unwrap_or(data.len()))
        }

        fn read_timeout(
            &self,
            buffer: &mut [u8],
            _timeout_ms: i32,
        ) -> Result<usize, hidapi::HidError> {
            let Some(report) = self.state.lock().expect("test lock").reads.pop_front() else {
                return Ok(0);
            };
            let length = report.len().min(buffer.len());
            buffer[..length].copy_from_slice(&report[..length]);
            Ok(length)
        }

        fn get_feature_report(&self, _buffer: &mut [u8]) -> Result<usize, hidapi::HidError> {
            Err(hidapi::HidError::HidApiError {
                message: "no feature reports on this model".into(),
            })
        }

        fn get_input_report(&self, _buffer: &mut [u8]) -> Result<usize, hidapi::HidError> {
            Err(hidapi::HidError::HidApiError {
                message: "no input report".into(),
            })
        }
    }

    /// A device over [`MockTransport`], so every write path is reachable in a
    /// test. Returns the device and a handle on the recorded traffic.
    fn mock_device(transport: MockTransport) -> (StreamDockDevice, MockTransport) {
        let device = StreamDockDevice::with_transport(Box::new(transport.clone()), MODEL_293SV3);
        (device, transport)
    }

    /// An ACK input report for one key edge, in the shape Windows delivers:
    /// a leading zero report id and `ACK` at bytes 1..4.
    fn ack(key_id: u8, pressed: bool) -> Vec<u8> {
        let mut report = vec![0_u8; 512];
        report[1..4].copy_from_slice(b"ACK");
        report[6..8].copy_from_slice(b"OK");
        report[10] = key_id;
        report[11] = u8::from(pressed);
        report
    }

    #[test]
    fn a_release_reports_how_long_the_key_was_held() {
        // Hardware: a 2.70 s hold produced exactly one press and one release,
        // so the duration has to be measured here. The assertion is real: the
        // gap below is what the tracker has to observe.
        let mut tracker = KeyTracker::new(MODEL_293SV3);
        let press = tracker.apply(13, true);
        assert!(press.pressed);
        assert_eq!(press.held, None, "a press has no duration yet");
        assert_eq!(press.logical, Some(0), "id 13 is the top-left key");

        std::thread::sleep(std::time::Duration::from_millis(10));
        let release = tracker.apply(13, false);
        assert!(!release.pressed);
        let held = release.held.expect("the press was seen");
        assert!(
            held >= std::time::Duration::from_millis(10),
            "a 10 ms hold must be measured, got {held:?}"
        );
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

    // ---- Write paths, exercised through the mock transport -----------------
    //
    // These are the paths the hardware tests could never reach: every write
    // entry point used to require a physical panel.

    #[test]
    fn set_key_jpeg_writes_a_bat_header_chunks_and_one_commit() {
        let (deck, log) = mock_device(MockTransport::new());
        let jpeg = vec![0xAB_u8; 2500];
        deck.set_key_jpeg(0, &jpeg).expect("upload");

        let commands = log.commands();
        assert_eq!(commands.len(), 2, "one BAT header plus one STP");
        assert_eq!(&commands[0][..3], b"BAT");
        // Logical 0 is display id 13: the header must carry the output id, not
        // the logical index. `BAT\0\0<hi><lo><id>` puts the id at command
        // byte 7.
        assert_eq!(commands[0][7], 13);
        assert_eq!(&commands[1][..3], b"STP");
        // 2500 bytes need three 1024-byte data reports.
        assert_eq!(log.chunks(), 3);
    }

    #[test]
    fn set_key_image_encodes_and_uploads_the_same_way() {
        let (deck, log) = mock_device(MockTransport::new());
        let card = crate::image_util::test_card(MODEL_293SV3, 0).expect("control exists");
        deck.set_key_image(0, &card).expect("upload");

        let commands = log.commands();
        assert_eq!(commands.len(), 2);
        assert_eq!(&commands[0][..3], b"BAT");
        assert_eq!(commands[0][7], 13);
        assert_eq!(&commands[1][..3], b"STP");
    }

    #[test]
    fn paint_panel_skips_unassigned_cells_and_commits_once() {
        let (deck, log) = mock_device(MockTransport::new());
        let a = crate::image_util::test_card(MODEL_293SV3, 0).expect("card 0");
        let b = crate::image_util::test_card(MODEL_293SV3, 5).expect("card 5");
        // Only two of the panel's 18 controls carry content.
        deck.paint_panel(&[Some(&a), None, None, None, None, Some(&b)])
            .expect("paint");

        let commands = log.commands();
        let bat: Vec<&Vec<u8>> = commands
            .iter()
            .filter(|command| &command[..3] == b"BAT")
            .collect();
        assert_eq!(bat.len(), 2, "only the assigned cells are uploaded");
        // Logical 0 -> id 13, logical 5 -> id 14 (see `OUTPUT_MAP`).
        let mut ids = vec![bat[0][7], bat[1][7]];
        ids.sort_unstable();
        assert_eq!(ids, vec![13, 14]);
        // A whole-panel paint commits exactly once, not once per key.
        assert_eq!(commands.iter().filter(|c| &c[..3] == b"STP").count(), 1);
    }

    #[test]
    fn paint_panel_rejects_more_cells_than_the_panel_has() {
        let (deck, log) = mock_device(MockTransport::new());
        let card = crate::image_util::test_card(MODEL_293SV3, 0).expect("card 0");
        let frames: Vec<Option<&DynamicImage>> = std::iter::repeat_n(Some(&card), 19).collect();
        let error = deck.paint_panel(&frames).expect_err("19 cells");
        assert!(matches!(
            error,
            crate::Error::UnknownControl { logical: 19, .. }
        ));
        assert!(log.writes().is_empty(), "nothing may reach the wire");
    }

    #[test]
    fn begin_session_writes_the_captured_order() {
        let (deck, log) = mock_device(MockTransport::new());
        deck.begin_session(70).expect("session");

        let commands = log.commands();
        let words: Vec<&[u8]> = commands.iter().map(|c| &c[..3]).collect();
        assert_eq!(words, vec![b"DIS", b"LIG", b"QUC", b"CLE", b"STP"]);
        // The captured brightness byte is 0x46 (70).
        assert_eq!(commands[1][5], 0x46);
    }

    #[test]
    fn clearing_a_key_targets_its_display_id() {
        let (deck, log) = mock_device(MockTransport::new());
        deck.clear_key(0).expect("clear");
        let commands = log.commands();
        assert_eq!(&commands[0][..3], b"CLE");
        assert_eq!(commands[0][6], 13, "logical 0 is display id 13");
        assert_eq!(&commands[1][..3], b"STP");
    }

    #[test]
    fn shutdown_restores_the_logo_then_sleeps() {
        let (deck, log) = mock_device(MockTransport::new());
        deck.shutdown().expect("shutdown");
        let commands = log.commands();
        assert_eq!(commands.len(), 2);
        // `CLE 00 00 44 43` is the restore-logo form, not a key clear.
        assert_eq!(&commands[0][..3], b"CLE");
        assert_eq!(&commands[0][3..7], &[0, 0, 0x44, 0x43]);
        assert_eq!(&commands[1][..3], b"HAN");
    }

    #[test]
    fn a_short_write_is_reported_rather_than_ignored() {
        let (deck, log) = mock_device(MockTransport::new());
        log.state.lock().expect("test lock").short_write = Some(7);
        let error = deck.wake().expect_err("the backend accepted 7 of 1025");
        assert!(matches!(
            error,
            crate::Error::ShortWrite {
                written: 7,
                expected: protocol::REPORT_SIZE
            }
        ));
    }

    #[test]
    fn read_event_reports_both_edges_with_the_hold_and_the_position() {
        let (deck, log) = mock_device(MockTransport::with_reads([
            ack(13, true),
            ack(13, false),
            ack(18, true),
        ]));

        let press = deck
            .read_event(std::time::Duration::from_millis(10))
            .expect("read")
            .expect("a press");
        assert!(press.pressed);
        assert_eq!(press.logical, Some(0), "id 13 is the top-left key");
        assert_eq!(press.position, MODEL_293SV3.position(0));
        assert_eq!(press.held, None, "a press has no duration yet");

        let release = deck
            .read_event(std::time::Duration::from_millis(10))
            .expect("read")
            .expect("a release");
        assert!(!release.pressed);
        assert_eq!(release.logical, Some(0));
        assert!(release.held.is_some(), "the release must carry a hold");

        // The status strip reports ids 16..18; id 18 is the bottom cell.
        let side = deck
            .read_event(std::time::Duration::from_millis(10))
            .expect("read")
            .expect("a side press");
        assert_eq!(side.logical, Some(17));

        // Nothing left in the queue: a read times out.
        assert!(deck
            .read_event(std::time::Duration::from_millis(10))
            .expect("read")
            .is_none());
        assert_eq!(log.chunks(), 0, "reading must not write anything");
    }

    #[test]
    fn read_event_drops_reports_it_does_not_model() {
        let noise = vec![0xFF_u8; 32];
        let (deck, _log) = mock_device(MockTransport::with_reads([noise, ack(10, true)]));

        let ignored = deck
            .read_event(std::time::Duration::from_millis(10))
            .expect("read");
        assert!(ignored.is_none(), "a non-ACK report is not a key event");
        let press = deck
            .read_event(std::time::Duration::from_millis(10))
            .expect("read")
            .expect("a press");
        assert_eq!(press.key_id, 10);
        assert_eq!(press.logical, Some(1), "id 10 is the top-right key");
    }

    #[test]
    fn reset_key_state_forgets_a_hold_that_spans_a_reconnect() {
        let (deck, log) = mock_device(MockTransport::with_reads([
            ack(13, true),
            ack(18, true),
            ack(13, false),
        ]));

        deck.read_event(std::time::Duration::from_millis(10))
            .expect("read")
            .expect("press");
        assert_eq!(log.chunks(), 0);
        deck.reset_key_state().expect("reset");
        // The panel reports id 18 next, but the earlier press for 13 must be
        // forgotten, so this release carries no hold.
        let press = deck
            .read_event(std::time::Duration::from_millis(10))
            .expect("read")
            .expect("a press");
        assert_eq!(press.key_id, 18);
        let release = deck
            .read_event(std::time::Duration::from_millis(10))
            .expect("read")
            .expect("a release");
        assert_eq!(release.key_id, 13);
        assert_eq!(release.held, None, "a reset must break the hold");
    }

    // ---- The frame cache ---------------------------------------------------

    fn frame(value: u8) -> DynamicImage {
        DynamicImage::ImageRgb8(RgbImage::from_pixel(95, 95, Rgb([value, value, value])))
    }

    fn key(value: u8) -> FrameKey {
        FrameKey {
            digest: frame_digest(&frame(value)),
            size: MODEL_293SV3.image_size(0).expect("main key"),
        }
    }

    #[test]
    fn the_frame_cache_never_exceeds_its_cap() {
        // Generated content (a clock, an animation) is new every frame. The
        // cache must stay bounded instead of growing forever.
        let mut cache = FrameCache::default();
        let last = u8::try_from(MAX_CACHED_FRAMES).expect("fits");
        for value in 0..=last {
            cache.insert(key(value), std::sync::Arc::new(vec![value]));
        }
        assert_eq!(
            cache.frames.len(),
            MAX_CACHED_FRAMES,
            "the cache must hold exactly its cap"
        );
        assert_eq!(cache.order.len(), MAX_CACHED_FRAMES);
        // The oldest frame was evicted, the newest is still there.
        assert!(cache.get(&key(0)).is_none(), "the oldest entry is evicted");
        assert!(cache.get(&key(last)).is_some());
    }

    #[test]
    fn reinserting_a_cached_frame_keeps_its_place_in_the_eviction_order() {
        let mut cache = FrameCache::default();
        let first = key(1);
        cache.insert(first, std::sync::Arc::new(vec![1]));
        cache.insert(key(2), std::sync::Arc::new(vec![2]));
        cache.insert(first, std::sync::Arc::new(vec![9]));

        assert_eq!(
            cache.order.len(),
            2,
            "a reinsert must not duplicate the key"
        );
        assert_eq!(
            cache.get(&first).map(|frame| frame[0]),
            Some(9),
            "the newer bytes replace the old ones"
        );
    }

    #[test]
    fn a_paint_reuses_bytes_from_the_cache_on_the_second_call() {
        let (deck, log) = mock_device(MockTransport::new());
        let card = crate::image_util::test_card(MODEL_293SV3, 0).expect("card");
        deck.paint_panel(&[Some(&card)]).expect("first paint");
        let first = log.writes();
        deck.paint_panel(&[Some(&card)]).expect("second paint");
        let second = log.writes();

        // The cache only skips encoding, never the upload, so the wire traffic
        // must be identical both times; the second half is the second paint.
        assert_eq!(second.len(), first.len() * 2);
        assert_eq!(second[first.len()..], first[..]);
    }

    #[test]
    fn info_for_path_derives_the_usb_ids_from_the_model() {
        let info = info_for_path("/dev/hidraw0", MODEL_293SV3);
        assert_eq!(info.vendor_id, MODEL_293SV3.vendor_id());
        assert_eq!(info.product_id, MODEL_293SV3.product_id());
        assert_eq!(info.usage_page, MODEL_293SV3.usage_page());
        assert_eq!(info.usage, MODEL_293SV3.usage_id());
        // A device built from a bare path must still look like the vendor
        // interface, or `enumerate`/`open_known` would disagree about it.
        assert!(info.is_vendor_interface());
    }
}
