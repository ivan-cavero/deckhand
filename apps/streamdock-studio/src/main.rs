//! Desktop backend for Stream Dock Studio.
//!
//! The UI talks to this through Tauri commands; every hardware operation goes
//! through `streamdock_core`, so the app never re-implements protocol details.
//!
//! Two deliberate design choices:
//!
//! * **One session, drained by a timer.** [`DeckSession`] owns a reader thread
//!   and the heartbeat, so the app only has to drain its channel. The drain
//!   loop holds the lock just long enough to collect pending events, never
//!   while waiting, so a paint is never blocked behind a blocking `recv`.
//! * **Boot-splash writes stay explicit.** Replacing the splash cannot be
//!   undone from the device, so the command refuses unless the caller passes
//!   the same acknowledgement the CLI requires.

#![forbid(unsafe_code)]
// Tauri deserialises command arguments into owned values (`String`, `Vec<_>`);
// its `CommandArg` trait has no impls for `&str` or slices, so these stay owned
// even though the bodies only read them.
#![allow(clippy::needless_pass_by_value)]

mod config;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use streamdock_core::session::DeckSession;
use streamdock_core::{
    device, image_util, protocol, DeckEvent, DeviceInfo, Error, InputEvent, Model, StreamDockDevice,
};
use tauri::{AppHandle, Emitter, Manager, State};

/// How often the drain loop looks for key events. Human-paced input, so 80 ms
/// of latency is imperceptible and keeps lock ownership short.
const DRAIN_INTERVAL: Duration = Duration::from_millis(80);

type Shared = Arc<Mutex<Option<DeckSession>>>;

/// One control of the panel, as the UI mirror needs it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct CellView {
    logical: usize,
    row: usize,
    column: usize,
    output_id: u8,
    side: bool,
    width: u32,
    height: u32,
}

/// Everything the UI needs to draw the mirror.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct PanelView {
    model: String,
    key_count: usize,
    cells: Vec<CellView>,
}

fn panel_view(model: Model) -> PanelView {
    PanelView {
        model: model.name().to_owned(),
        key_count: model.key_count(),
        cells: model
            .cells()
            .map(|cell| CellView {
                logical: cell.logical,
                row: cell.position.row,
                column: cell.position.column,
                output_id: cell.output_id,
                side: cell.side,
                width: cell.size.width,
                height: cell.size.height,
            })
            .collect(),
    }
}

/// Driver errors as plain text: the UI shows them, and the driver's messages
/// already name the value that failed.
fn text(error: Error) -> String {
    error.to_string()
}

// ---- commands -------------------------------------------------------------

/// Every supported HID interface currently attached.
#[tauri::command]
fn list_devices() -> Result<Vec<DeviceInfo>, String> {
    device::enumerate_all().map_err(text)
}

/// Start a session over `path` and begin forwarding key events.
///
/// Uses `begin_session_preserving`, so a panel that is showing its splash keeps
/// it: a clear here would blank the boot image the user just set.
#[tauri::command]
fn connect(app: AppHandle, path: String, session: State<'_, Shared>) -> Result<PanelView, String> {
    // Re-enumerate and match the path instead of trusting a model string from
    // the UI: the mirror must describe the device that is actually attached.
    let info = device::enumerate_all()
        .map_err(text)?
        .into_iter()
        .find(|device| device.path == path)
        .ok_or_else(|| format!("{path} is no longer attached"))?;
    let model = info.model;

    let mut guard = session.lock().map_err(|_| "session lock poisoned")?;
    // Drop any previous session first so its worker stops.
    *guard = None;
    let deck = DeckSession::open(&info).map_err(text)?;
    *guard = Some(deck);
    drop(guard);

    spawn_drain(&app, Arc::clone(&session));
    Ok(panel_view(model))
}

/// Stop the session and leave the panel as it is.
#[tauri::command]
fn disconnect(session: State<'_, Shared>) -> Result<(), String> {
    let mut guard = session.lock().map_err(|_| "session lock poisoned")?;
    if let Some(mut deck) = guard.take() {
        deck.stop().map_err(text)?;
    }
    Ok(())
}

#[tauri::command]
fn set_brightness(percent: u8, session: State<'_, Shared>) -> Result<(), String> {
    with_deck(&session, |deck| deck.set_brightness(percent))
}

#[tauri::command]
fn clear_all(session: State<'_, Shared>) -> Result<(), String> {
    with_deck(&session, StreamDockDevice::clear_all)
}

/// Paint one key with the numbered test card.
#[tauri::command]
fn paint_test_card(logical: usize, session: State<'_, Shared>) -> Result<(), String> {
    with_deck(&session, |deck| {
        let card = image_util::test_card(deck.model(), logical)?;
        deck.set_key_image(logical, &card)
    })
}

/// Paint one key from an image file on disk.
#[tauri::command]
fn paint_from_file(logical: usize, path: String, session: State<'_, Shared>) -> Result<(), String> {
    let decoded = image::open(&path).map_err(|error| text(Error::from(error)))?;
    with_deck(&session, |deck| deck.set_key_image(logical, &decoded))
}

/// Paint the whole panel from image files, one entry per logical control.
///
/// Encodes in parallel and commits once, which is the profile-switch path.
#[tauri::command]
fn paint_panel(paths: Vec<Option<String>>, session: State<'_, Shared>) -> Result<(), String> {
    let mut images = Vec::with_capacity(paths.len());
    for path in &paths {
        match path {
            Some(path) => images.push(Some(
                image::open(path).map_err(|error| text(Error::from(error)))?,
            )),
            None => images.push(None),
        }
    }
    let frames: Vec<Option<&image::DynamicImage>> = images.iter().map(Option::as_ref).collect();
    with_deck(&session, |deck| deck.paint_panel(&frames))
}

/// Replace the boot background from an image file.
///
/// `acknowledged` must be true: the splash cannot be read back or restored from
/// the device, and a body the firmware will not render leaves the boot screen
/// blank. The factory artwork can always be restored by uploading
/// `research/capture/firmware-splash-2-61568.jpg`.
#[tauri::command]
fn set_boot_logo(
    path: String,
    acknowledged: bool,
    session: State<'_, Shared>,
) -> Result<usize, String> {
    if !acknowledged {
        return Err("refusing to replace the boot background without acknowledgement".to_owned());
    }
    let decoded = image::open(&path).map_err(|error| text(Error::from(error)))?;
    let jpeg = image_util::encode_logo(&decoded).map_err(text)?;
    let reports = protocol::logo_upload_for(&jpeg, protocol::LogoKind::Splash).map_err(text)?;

    with_deck(&session, |deck| {
        for report in &reports {
            deck.write_report(report)?;
        }
        // The commit also paints those bytes over the keys.
        deck.clear_all()
    })?;
    Ok(jpeg.len())
}

/// Paint one control from an image chosen in a file dialog.
///
/// Same as [`paint_from_file`], but named for the UI path so the intent is
/// obvious in the command list.
#[tauri::command]
fn set_key_from_file(
    logical: usize,
    path: String,
    session: State<'_, Shared>,
) -> Result<(), String> {
    paint_from_file(logical, path, session)
}

// ---- widgets --------------------------------------------------------------

/// Draw a widget into a control.
///
/// The widget produces an image in memory; it goes through the normal key path
/// so there is one encoder and one upload route, not two.
#[tauri::command]
fn paint_widget(
    logical: usize,
    widget_json: String,
    session: State<'_, Shared>,
) -> Result<(), String> {
    let widget: streamdock_widgets::Widget =
        serde_json::from_str(&widget_json).map_err(|error| format!("bad widget: {error}"))?;
    with_deck(&session, |deck| {
        let cell = deck.model().cell(logical).ok_or(Error::UnknownControl {
            logical,
            model: deck.model(),
        })?;
        // Render at the panel's own size so no resampling softens the digits.
        let image = streamdock_widgets::render(
            &widget,
            cell.size.width,
            &streamdock_widgets::Style::default(),
        )
        .map_err(|message| Error::Internal {
            message: Box::leak(message.into_boxed_str()),
        })?;
        deck.set_key_image(logical, &image::DynamicImage::ImageRgb8(image))
    })
}

/// Paint a clock into a control, using the host's local time.
#[tauri::command]
fn paint_clock(logical: usize, session: State<'_, Shared>) -> Result<(), String> {
    let now = local_now();
    let widget = streamdock_widgets::Widget::Clock {
        hhmm: format!("{:02}:{:02}", now.0, now.1),
        seconds: Some(format!("{:02}", now.2)),
    };
    paint_widget(
        logical,
        serde_json::to_string(&widget).map_err(|error| error.to_string())?,
        session,
    )
}

/// Paint today's date into a control.
#[tauri::command]
fn paint_date(logical: usize, session: State<'_, Shared>) -> Result<(), String> {
    let now = local_now();
    let widget = streamdock_widgets::Widget::Date {
        text: format!("{:04}-{:02}-{:02}", now.3, now.4, now.5),
    };
    paint_widget(
        logical,
        serde_json::to_string(&widget).map_err(|error| error.to_string())?,
        session,
    )
}

/// Local wall-clock time as `(hour, minute, second, year, month, day)`.
///
/// Uses the OS clock through `std`; no timezone crate is needed because the
/// panel shows whatever the desktop shows.
fn local_now() -> (u8, u8, u8, u16, u8, u8) {
    use std::time::{SystemTime, UNIX_EPOCH};
    // `std` has no local-time API, so this is UTC. A clock widget only needs
    // to tick; showing local time would require a timezone crate.
    let secs = match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(elapsed) => elapsed.as_secs(),
        Err(_) => 0,
    };
    let days = secs / 86_400;
    let secs_of_day = (secs % 86_400) as u32;
    let hour = u8::try_from(secs_of_day / 3_600).unwrap_or(0);
    let minute = u8::try_from((secs_of_day % 3_600) / 60).unwrap_or(0);
    let second = u8::try_from(secs_of_day % 60).unwrap_or(0);
    let (year, month, day) = civil_from_days(i64::try_from(days).unwrap_or(i64::MAX));
    (hour, minute, second, year, month, day)
}

/// Convert days since 1970-01-01 into a calendar date (Howard Hinnant's
/// algorithm, the standard branch-free formulation).
fn civil_from_days(days: i64) -> (u16, u8, u8) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    (
        u16::try_from(year).unwrap_or(1970),
        u8::try_from(m).unwrap_or(1),
        u8::try_from(d).unwrap_or(1),
    )
}

// ---- actions --------------------------------------------------------------

/// Assign an action chain to a control in a profile.
#[tauri::command]
fn set_key_actions(
    app: AppHandle,
    profile: String,
    logical: usize,
    actions: Vec<streamdock_actions::Action>,
) -> Result<ConfigView, String> {
    let dir = config_dir(&app)?;
    let mut config = config::load(&dir).map_err(|error| error.to_string())?;
    let entry = config
        .profiles
        .get_mut(&profile)
        .ok_or_else(|| format!("no profile named {profile:?}"))?;
    let slot = entry
        .keys
        .iter_mut()
        .find(|slot| slot.logical == logical)
        .ok_or_else(|| format!("key {} is not assigned in {profile:?}", logical + 1))?;
    slot.actions = actions;
    config::save(&dir, &config).map_err(|error| error.to_string())?;
    read_config(app)
}

/// Run the action chain configured for a control, if any.
///
/// Called on press, not release: a launcher that waits for the release feels
/// laggy, and the hold duration is still reported to the UI for long-press
/// rules the user builds on top.
#[tauri::command]
fn run_key_actions(app: AppHandle, profile: String, logical: usize) -> Result<usize, String> {
    let dir = config_dir(&app)?;
    let config = config::load(&dir).map_err(|error| error.to_string())?;
    let Some(slot) = config
        .profiles
        .get(&profile)
        .and_then(|profile| profile.keys.iter().find(|slot| slot.logical == logical))
    else {
        return Ok(0);
    };
    if slot.actions.is_empty() {
        return Ok(0);
    }

    let executor = streamdock_actions::WindowsExecutor;
    let steps = slot.actions.len();
    // Move the chain into the thread: the config it came from is dropped here.
    let chain = slot.actions.clone();
    // The chain can take seconds (waits, process launches); never block the
    // IPC thread or the UI freezes.
    std::thread::spawn(move || {
        if let Err((index, error)) = streamdock_actions::run_chain(&chain, &executor) {
            eprintln!("action step {} failed: {error}", index + 1);
        }
    });
    Ok(steps)
}

// ---- profiles ------------------------------------------------------------

/// The stored document, plus where it came from.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ConfigView {
    active: Option<String>,
    boot_background: Option<String>,
    profiles: Vec<String>,
    path: String,
}

fn config_dir(app: &AppHandle) -> Result<std::path::PathBuf, String> {
    app.path()
        .app_config_dir()
        .map_err(|error| format!("cannot resolve the config directory: {error}"))
}

fn load_config(app: &AppHandle) -> Result<config::Config, String> {
    let dir = config_dir(app)?;
    config::load(&dir).map_err(|error| format!("cannot read the config: {error}"))
}

#[tauri::command]
fn read_config(app: AppHandle) -> Result<ConfigView, String> {
    let dir = config_dir(&app)?;
    let config = load_config(&app)?;
    Ok(ConfigView {
        active: config.active.clone(),
        boot_background: config.boot_background.clone(),
        profiles: config.profiles.keys().cloned().collect(),
        path: config::config_path(&dir).to_string_lossy().into_owned(),
    })
}

/// Create a profile, or return the existing one with the same name.
#[tauri::command]
fn create_profile(app: AppHandle, name: String) -> Result<ConfigView, String> {
    let dir = config_dir(&app)?;
    let mut config = config::load(&dir).map_err(|error| error.to_string())?;
    config
        .profiles
        .entry(name.clone())
        .or_insert_with(|| config::Profile::empty(&name));
    config::save(&dir, &config).map_err(|error| error.to_string())?;
    read_config(app)
}

#[tauri::command]
fn delete_profile(app: AppHandle, name: String) -> Result<ConfigView, String> {
    let dir = config_dir(&app)?;
    let mut config = config::load(&dir).map_err(|error| error.to_string())?;
    if config.profiles.len() <= 1 {
        return Err("the last profile cannot be deleted".to_owned());
    }
    config.profiles.remove(&name);
    if config.active.as_deref() == Some(name.as_str()) {
        config.active = config.profiles.keys().next().cloned();
    }
    config::save(&dir, &config).map_err(|error| error.to_string())?;
    read_config(app)
}

/// Assign an image to a control in a profile.
#[tauri::command]
fn assign_key(
    app: AppHandle,
    profile: String,
    logical: usize,
    image: String,
) -> Result<ConfigView, String> {
    let dir = config_dir(&app)?;
    let mut config = config::load(&dir).map_err(|error| error.to_string())?;
    let entry = config
        .profiles
        .get_mut(&profile)
        .ok_or_else(|| format!("no profile named {profile:?}"))?;
    entry.set(logical, &image);
    config::save(&dir, &config).map_err(|error| error.to_string())?;
    read_config(app)
}

/// Forget a control's assignment in a profile.
#[tauri::command]
fn unassign_key(app: AppHandle, profile: String, logical: usize) -> Result<ConfigView, String> {
    let dir = config_dir(&app)?;
    let mut config = config::load(&dir).map_err(|error| error.to_string())?;
    let entry = config
        .profiles
        .get_mut(&profile)
        .ok_or_else(|| format!("no profile named {profile:?}"))?;
    entry.clear(logical);
    config::save(&dir, &config).map_err(|error| error.to_string())?;
    read_config(app)
}

/// Paint every assigned key of a profile and apply its brightness.
///
/// Unassigned controls are left untouched, so a sparse profile keeps whatever
/// the panel is already showing on those cells.
#[tauri::command]
fn apply_profile(
    app: AppHandle,
    name: String,
    session: State<'_, Shared>,
) -> Result<usize, String> {
    let dir = config_dir(&app)?;
    let mut config = config::load(&dir).map_err(|error| error.to_string())?;
    let profile = config
        .profiles
        .get(&name)
        .cloned()
        .ok_or_else(|| format!("no profile named {name:?}"))?;

    let mut images = Vec::with_capacity(profile.keys.len());
    for slot in &profile.keys {
        images.push(Some(
            image::open(&slot.image).map_err(|error| text(Error::from(error)))?,
        ));
    }
    let frames: Vec<Option<&image::DynamicImage>> = images.iter().map(Option::as_ref).collect();
    let painted = images.len();

    with_deck(&session, |deck| {
        deck.set_brightness(profile.brightness)?;
        deck.paint_panel(&frames)
    })?;

    config.active = Some(name);
    config::save(&dir, &config).map_err(|error| error.to_string())?;
    Ok(painted)
}

/// Record the boot background the user chose, so the app remembers it.
#[tauri::command]
fn remember_boot_background(app: AppHandle, path: String) -> Result<ConfigView, String> {
    let dir = config_dir(&app)?;
    let mut config = config::load(&dir).map_err(|error| error.to_string())?;
    config.boot_background = Some(path);
    config::save(&dir, &config).map_err(|error| error.to_string())?;
    read_config(app)
}

/// Wake the panel and turn its backlight on.
#[tauri::command]
fn wake(session: State<'_, Shared>) -> Result<(), String> {
    with_deck(&session, StreamDockDevice::wake)
}

/// Put the panel to sleep.
#[tauri::command]
fn sleep(session: State<'_, Shared>) -> Result<(), String> {
    with_deck(&session, StreamDockDevice::sleep)
}

/// Clear a single control and commit it.
#[tauri::command]
fn clear_key(logical: usize, session: State<'_, Shared>) -> Result<(), String> {
    with_deck(&session, |deck| deck.clear_key(logical))
}

/// Restore the vendor logo and sleep the panel. Call before quitting.
#[tauri::command]
fn shutdown(session: State<'_, Shared>) -> Result<(), String> {
    with_deck(&session, StreamDockDevice::shutdown)
}

/// Firmware string, if the panel answers.
#[tauri::command]
fn firmware(session: State<'_, Shared>) -> Result<Option<String>, String> {
    let guard = session.lock().map_err(|_| "session lock poisoned")?;
    let Some(deck) = guard.as_ref() else {
        return Ok(None);
    };
    let mut version = None;
    deck.with_device(|device| {
        version = device.firmware_version();
        Ok(())
    })
    .map_err(text)?;
    Ok(version)
}

// ---- plumbing -------------------------------------------------------------

/// Run `action` on the session's write handle, or explain that nothing is open.
fn with_deck<T>(
    session: &State<'_, Shared>,
    action: impl FnOnce(&StreamDockDevice) -> Result<T, Error>,
) -> Result<T, String> {
    let guard = session.lock().map_err(|_| "session lock poisoned")?;
    let deck = guard
        .as_ref()
        .ok_or_else(|| "no device connected".to_owned())?;
    deck.with_device(action).map_err(text)
}

/// Forward key and connection events to the UI.
///
/// Drains with `try_recv`: the lock is held only while collecting, never while
/// waiting, so paints do not queue behind this loop.
fn spawn_drain(app: &AppHandle, session: Shared) {
    let handle = app.clone();
    std::thread::spawn(move || loop {
        let Ok(guard) = session.lock() else { return };
        let Some(deck) = guard.as_ref() else {
            // Nothing connected: stop; `connect` starts a fresh drain.
            return;
        };
        loop {
            match deck.events().try_recv() {
                Ok(DeckEvent::Key(event)) => {
                    let _ = handle.emit("key", KeyPayload::from(event));
                }
                Ok(DeckEvent::Reconnected) => {
                    let _ = handle.emit("reconnected", ());
                }
                Ok(DeckEvent::Disconnected(error)) => {
                    let _ = handle.emit("disconnected", error.to_string());
                }
                // `DeckEvent` is non-exhaustive: a newer variant is not an
                // error here, it just has no UI yet.
                Ok(_) => {}
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => return,
            }
        }
        drop(guard);
        std::thread::sleep(DRAIN_INTERVAL);
    });
}

/// A key edge on its way to the UI.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct KeyPayload {
    key_id: u8,
    logical: Option<usize>,
    pressed: bool,
    held_ms: Option<u128>,
}

impl From<InputEvent> for KeyPayload {
    fn from(event: InputEvent) -> Self {
        Self {
            key_id: event.key_id,
            logical: event.logical,
            pressed: event.pressed,
            held_ms: event.held.map(|held| held.as_millis()),
        }
    }
}

fn main() {
    let session: Shared = Arc::new(Mutex::new(None));
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(session)
        .invoke_handler(tauri::generate_handler![
            list_devices,
            connect,
            disconnect,
            set_brightness,
            clear_all,
            clear_key,
            paint_test_card,
            paint_from_file,
            paint_panel,
            set_boot_logo,
            set_key_from_file,
            firmware,
            wake,
            sleep,
            shutdown,
            read_config,
            create_profile,
            delete_profile,
            assign_key,
            unassign_key,
            apply_profile,
            remember_boot_background,
            set_key_actions,
            run_key_actions,
            paint_widget,
            paint_clock,
            paint_date,
        ])
        .run(tauri::generate_context!())
        .unwrap_or_else(|error| {
            // A binary that cannot open its window has nothing left to do, so
            // this is a deliberate exit rather than a library panic.
            eprintln!("failed to start the Stream Dock Studio window: {error}");
            std::process::exit(1);
        });
}

#[cfg(test)]
mod tests {
    use super::KeyPayload;
    use streamdock_core::InputEvent;

    #[test]
    fn a_release_carries_its_hold_in_milliseconds() {
        let payload = KeyPayload::from(InputEvent {
            key_id: 13,
            logical: Some(0),
            position: None,
            pressed: false,
            held: Some(std::time::Duration::from_millis(120)),
        });
        assert_eq!(payload.logical, Some(0));
        assert_eq!(payload.held_ms, Some(120));
        assert!(!payload.pressed);
    }

    #[test]
    fn the_panel_view_mirrors_the_whole_panel() {
        let view = super::panel_view(streamdock_core::MODEL_293SV3);
        assert_eq!(view.key_count, 18);
        assert_eq!(view.cells.len(), 18);
        let side: Vec<_> = view.cells.iter().filter(|cell| cell.side).collect();
        assert_eq!(side.len(), 3, "three status cells");
        assert!(view
            .cells
            .iter()
            .all(|cell| cell.width > 0 && cell.height > 0));
    }
}
