//! A background session: key events and the heartbeat, away from the caller's
//! thread.
//!
//! [`StreamDockDevice`] is a synchronous handle: reads block, and a panel that
//! receives no `CONNECT` for long enough goes to sleep. A UI cannot do either
//! on its own thread, so this module owns two handles to the same device:
//!
//! * a **reader** handle that blocks on input reports, and
//! * a **writer** handle that the caller reaches through
//!   [`DeckSession::with_device`].
//!
//! [`StreamDockDevice`] is `Send` but not `Sync` (the HID backend keeps
//! non-atomic state), so the writer lives behind a mutex and the reader is
//! owned outright by the worker thread.
//!
//! The worker also watches the connection. A failed read or a failed heartbeat
//! marks the session lost and starts reopening with [`crate::open_known`]
//! (~1 ms, reusing the path) and only falls back to enumeration when that fails.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use streamdock_core::protocol::HEARTBEAT_INTERVAL;
use streamdock_core::{DeviceInfo, Error, InputEvent, Result, StreamDockDevice};

/// Longest single blocking read the worker issues before checking the stop
/// flag and the heartbeat timer. This bounds the join in [`DeckSession::stop`]
/// while the panel is **connected**; a worker that is mid-reconnect also waits
/// out [`RECONNECT_DELAY`] and its own open attempt first.
const READ_SLICE: Duration = Duration::from_millis(250);
/// Pause between reconnect attempts while the panel is gone.
const RECONNECT_DELAY: Duration = Duration::from_millis(500);
/// Brightness the session handshake sets, matching the captured connect
/// sequence (`LIG 46`, i.e. 70 percent).
pub const HANDSHAKE_BRIGHTNESS: u8 = 70;

/// Whether the panel is currently reachable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionState {
    /// A handle is open and the heartbeat is being sent.
    Connected,
    /// The panel was lost; the worker is retrying.
    Lost,
}

/// What the background thread reports to the caller.
#[derive(Debug)]
#[non_exhaustive]
pub enum DeckEvent {
    /// A key went down or up, with its position resolved.
    Key(InputEvent),
    /// The panel came back after being lost. Whatever was on it is gone:
    /// unplugging cuts power, so the app must repaint.
    ///
    /// The worker has already replayed the connect handshake, which also sets
    /// the brightness to [`HANDSHAKE_BRIGHTNESS`]; re-apply the user's
    /// brightness in response to this event if it differs.
    Reconnected,
    /// The panel went away, with the failure that revealed it.
    Disconnected(Error),
}

/// A running session over one panel.
///
/// Dropping the session stops the worker but does **not** sleep the panel;
/// call [`StreamDockDevice::shutdown`] through [`DeckSession::with_device`]
/// first if that is what you want.
#[derive(Debug)]
pub struct DeckSession {
    writer: Arc<Mutex<Option<StreamDockDevice>>>,
    state: Arc<Mutex<ConnectionState>>,
    // Behind a mutex only so the session is `Sync`: one consumer reads it.
    events: Mutex<Receiver<DeckEvent>>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl DeckSession {
    /// Open the first supported panel and start the session.
    ///
    /// This enumerates once; later opens reuse the path.
    ///
    /// # Errors
    ///
    /// Returns [`Error::NotFound`] when no panel is attached, or an error from
    /// opening the handles or spawning the worker.
    pub fn open_first() -> Result<Self> {
        let info = crate::first_vendor_interface()?;
        Self::open(&info)
    }

    /// Start a session over an already discovered panel.
    ///
    /// Sends the session handshake before reading, because a panel that booted
    /// into its demo loop routes key presses to its **keyboard** interface
    /// instead of the vendor one. That interface is claimed by the OS, so the
    /// presses are lost and the vendor interface looks silent. `DIS`, `LIG`
    /// and the captured `QUCMD` are what the official app sends at connect and
    /// what takes the firmware out of that state.
    ///
    /// # Errors
    ///
    /// Fails if either handle cannot be opened, the handshake cannot be written,
    /// or the worker cannot start.
    pub fn open(info: &DeviceInfo) -> Result<Self> {
        let writer = crate::open(info)?;
        writer.begin_session_preserving(HANDSHAKE_BRIGHTNESS)?;
        let reader = crate::open_reader(info)?;

        let writer = Arc::new(Mutex::new(Some(writer)));
        let state = Arc::new(Mutex::new(ConnectionState::Connected));
        let stop = Arc::new(AtomicBool::new(false));
        let (sender, events) = std::sync::mpsc::channel();

        let worker = {
            let writer = Arc::clone(&writer);
            let state = Arc::clone(&state);
            let stop = Arc::clone(&stop);
            let info = info.clone();
            thread::Builder::new()
                .name("streamdock-session".into())
                .spawn(move || run(reader, &info, &writer, &state, &sender, &stop))
                .map_err(|error| Error::WorkerSpawn {
                    message: error.to_string(),
                })?
        };

        Ok(Self {
            writer,
            state,
            events: Mutex::new(events),
            stop,
            worker: Some(worker),
        })
    }

    /// Run `action` with the write handle.
    ///
    /// The write handle is the panel's only writing channel; holds are short
    /// (a key paint is milliseconds). Returns [`Error::Disconnected`] while
    /// the panel is lost.
    ///
    /// # Errors
    ///
    /// Propagates the driver error, or [`Error::Disconnected`] when the panel
    /// is currently unreachable.
    pub fn with_device<T>(&self, action: impl FnOnce(&StreamDockDevice) -> Result<T>) -> Result<T> {
        let guard = lock(&self.writer)?;
        let device = guard.as_ref().ok_or(Error::Disconnected)?;
        action(device)
    }

    /// The next event, if one is already waiting.
    ///
    /// The channel closes when the session stops, which shows as
    /// [`TryRecvError::Disconnected`].
    ///
    /// # Errors
    ///
    /// `Empty` when nothing is waiting, `Disconnected` once the session stopped.
    pub fn try_recv_event(&self) -> std::result::Result<DeckEvent, TryRecvError> {
        let events = self.events.lock().map_err(|_| TryRecvError::Disconnected)?;
        events.try_recv()
    }

    /// Wait up to `timeout` for the next event: key edges and connection changes.
    ///
    /// # Errors
    ///
    /// `Timeout` when nothing arrived, `Disconnected` once the session stopped.
    pub fn recv_event_timeout(
        &self,
        timeout: Duration,
    ) -> std::result::Result<DeckEvent, RecvTimeoutError> {
        let events = self
            .events
            .lock()
            .map_err(|_| RecvTimeoutError::Disconnected)?;
        events.recv_timeout(timeout)
    }

    /// Current connection state, without waiting for an event.
    ///
    /// # Errors
    ///
    /// Returns [`Error::LockPoisoned`] if the state lock was poisoned.
    pub fn state(&self) -> Result<ConnectionState> {
        Ok(*lock(&self.state)?)
    }

    /// Stop the worker and wait for it to finish.
    ///
    /// Idempotent. The panel is left as it is; the caller decides whether to
    /// sleep it or leave the last frame on screen.
    ///
    /// # Errors
    ///
    /// Returns [`Error::WorkerPanicked`] if the worker had panicked.
    pub fn stop(&mut self) -> Result<()> {
        self.stop.store(true, Ordering::Relaxed);
        let Some(worker) = self.worker.take() else {
            return Ok(());
        };
        worker.join().map_err(|_| Error::WorkerPanicked)
    }
}

impl Drop for DeckSession {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(worker) = self.worker.take() {
            // Best effort: a panicking worker has already reported itself.
            let _ = worker.join();
        }
    }
}

/// The worker loop: read events, keep the panel awake, recover from loss.
fn run(
    mut reader: StreamDockDevice,
    info: &DeviceInfo,
    writer: &Mutex<Option<StreamDockDevice>>,
    state: &Mutex<ConnectionState>,
    events: &Sender<DeckEvent>,
    stop: &AtomicBool,
) {
    let mut last_heartbeat = Instant::now();

    while !stop.load(Ordering::Relaxed) {
        match reader.read_event(READ_SLICE) {
            Ok(Some(event)) => {
                if events.send(DeckEvent::Key(event)).is_err() {
                    return; // The receiver is gone; nobody wants events.
                }
            }
            // `read_event` returns `None` both on a timeout and on a report it
            // does not model, so nothing is sent to the caller in either case.
            Ok(None) => {}
            Err(error) => {
                if !recover(&mut reader, info, writer, state, events, stop, error) {
                    return;
                }
                last_heartbeat = Instant::now();
                continue;
            }
        }

        if last_heartbeat.elapsed() >= HEARTBEAT_INTERVAL {
            // Keep the real cause: a heartbeat can fail because the panel was
            // unplugged, the pipe broke, or a short write was accepted, and
            // those deserve different messages.
            let failure = match lock(writer) {
                Ok(guard) => guard.as_ref().map_or_else(
                    || Some(Error::Disconnected),
                    |device| device.heartbeat().err(),
                ),
                Err(error) => {
                    let _ = events.send(DeckEvent::Disconnected(error));
                    return;
                }
            };
            if let Some(error) = failure {
                if !recover(&mut reader, info, writer, state, events, stop, error) {
                    return;
                }
            }
            last_heartbeat = Instant::now();
        }
    }
}

/// Mark the session lost and retry until a panel opens or `stop` is set.
///
/// Returns `false` when the caller should stop the worker: either the session
/// was asked to stop or the event receiver is gone.
fn recover(
    reader: &mut StreamDockDevice,
    info: &DeviceInfo,
    writer: &Mutex<Option<StreamDockDevice>>,
    state: &Mutex<ConnectionState>,
    events: &Sender<DeckEvent>,
    stop: &AtomicBool,
    error: Error,
) -> bool {
    if let Ok(mut guard) = lock(writer) {
        *guard = None;
    }
    if let Ok(mut guard) = lock(state) {
        *guard = ConnectionState::Lost;
    }
    if events.send(DeckEvent::Disconnected(error)).is_err() {
        return false;
    }

    while !stop.load(Ordering::Relaxed) {
        thread::sleep(RECONNECT_DELAY);

        // Try the remembered path first: it is ~1 ms against ~170 ms for
        // enumeration, and it is the common case after a replug.
        let reopened = crate::open_known(&info.path, info.model)
            .or_else(|_| crate::first_vendor_interface().and_then(|fresh| crate::open(&fresh)));
        let Ok(fresh) = reopened else {
            continue;
        };

        // A panel that was just replugged boots back into its demo loop, which
        // routes key presses to the keyboard interface and makes the vendor one
        // look silent. Replay the same handshake `open` sends, for the same
        // reason; if it fails, treat the panel as still down and keep retrying.
        if fresh
            .begin_session_preserving(HANDSHAKE_BRIGHTNESS)
            .is_err()
        {
            continue;
        }

        let Ok(fresh_reader) = crate::open_reader(info) else {
            continue;
        };

        // Whatever was down when the panel vanished cannot be trusted to
        // release, so both handles start from a clean slate.
        // Best effort: a poisoned tracker is not a reason to stay down.
        let _ = fresh.reset_key_state();
        let _ = fresh_reader.reset_key_state();
        if let Ok(mut guard) = lock(writer) {
            *guard = Some(fresh);
        }
        *reader = fresh_reader;
        if let Ok(mut guard) = lock(state) {
            *guard = ConnectionState::Connected;
        }
        if events.send(DeckEvent::Reconnected).is_err() {
            return false;
        }
        return true;
    }
    false
}

/// Lock a mutex, turning poisoning into a driver error.
fn lock<T>(mutex: &Mutex<T>) -> Result<MutexGuard<'_, T>> {
    mutex.lock().map_err(|_| Error::LockPoisoned)
}
