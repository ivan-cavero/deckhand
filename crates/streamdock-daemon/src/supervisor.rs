//! Keeps a session open, forwards key events and runs the actions behind them.

use std::sync::mpsc::RecvTimeoutError;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use streamdock_hid::{DeckEvent, DeckSession};
use streamdock_ipc::Event;

use crate::engine::{lock, Shared};

/// How often an idle supervisor wakes to notice the daemon is stopping.
const POLL: Duration = Duration::from_millis(500);
/// Pause between attempts to find a panel that is not plugged in.
const SEARCH_DELAY: Duration = Duration::from_secs(1);

/// Run until the process ends. Spawn this on its own thread.
pub fn run(shared: &Shared) {
    loop {
        let Ok(session) =
            streamdock_hid::first_vendor_interface().and_then(|info| DeckSession::open(&info))
        else {
            thread::sleep(SEARCH_DELAY);
            continue;
        };
        let session = Arc::new(session);
        lock(shared).connected(Arc::clone(&session));
        if let Some(started) = crate::STARTED.get() {
            eprintln!(
                "sdd: deck ready {:.1} ms after start",
                started.elapsed().as_secs_f64() * 1000.0
            );
        }
        pump(shared, &session);
        lock(shared).disconnected();
    }
}

/// Handle events from one session until its worker ends.
fn pump(shared: &Shared, session: &DeckSession) {
    loop {
        match session.recv_event_timeout(POLL) {
            Ok(DeckEvent::Key(event)) => {
                let chain = if event.pressed {
                    event
                        .logical
                        .and_then(|logical| lock(shared).chain_for(logical))
                } else {
                    None
                };
                lock(shared).broadcast(&Event::Key {
                    key_id: event.key_id,
                    logical: event.logical,
                    pressed: event.pressed,
                    held_ms: event
                        .held
                        .and_then(|held| u64::try_from(held.as_millis()).ok()),
                });
                if let Some(chain) = chain {
                    run_chain(chain);
                }
            }
            Ok(DeckEvent::Reconnected) => lock(shared).reconnected(),
            Ok(DeckEvent::Disconnected(_)) => lock(shared).lost(),
            Ok(_) | Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// Run a chain on its own thread: it can wait or launch programs for seconds.
fn run_chain(chain: Vec<streamdock_actions::Action>) {
    #[cfg(windows)]
    thread::spawn(move || {
        let executor = streamdock_actions::WindowsExecutor;
        if let Err((index, error)) = streamdock_actions::run_chain(&chain, &executor) {
            eprintln!("sdd: action step {} failed: {error}", index + 1);
        }
    });
    #[cfg(not(windows))]
    drop(chain);
}
