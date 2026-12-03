//! Keeps a session open, forwards key events and runs the actions behind them.

use std::sync::mpsc::RecvTimeoutError;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use streamdock_hid::{DeckEvent, DeckSession};
use streamdock_ipc::{Event, Request};

use crate::chains::SwitchFn;
use crate::engine::{lock, Shared};
use crate::link::Deck;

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
        lock(shared).connected(Arc::clone(&session) as Deck);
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

/// How a chain switches profile: through the engine, like a client's `ApplyProfile`.
fn switcher(shared: &Shared) -> SwitchFn {
    let shared = Shared::clone(shared);
    Arc::new(move |name: &str| {
        lock(&shared)
            .handle(Request::ApplyProfile {
                name: name.to_owned(),
            })
            .map(|_| ())
    })
}

/// Handle events from one session until its worker ends.
fn pump(shared: &Shared, session: &DeckSession) {
    loop {
        match session.recv_event_timeout(POLL) {
            Ok(DeckEvent::Key(event)) => {
                let (runner, chain) = {
                    let mut engine = lock(shared);
                    let chain = event.logical.and_then(|logical| {
                        if event.pressed {
                            engine.on_press(logical)
                        } else {
                            engine.on_release(logical)
                        }
                    });
                    engine.broadcast(&Event::Key {
                        key_id: event.key_id,
                        logical: event.logical,
                        pressed: event.pressed,
                        held_ms: event
                            .held
                            .and_then(|held| u64::try_from(held.as_millis()).ok()),
                    });
                    (engine.runner(), chain)
                };
                if let Some(chain) = chain {
                    runner.spawn(chain, switcher(shared));
                }
            }
            Ok(DeckEvent::Reconnected) => lock(shared).reconnected(),
            Ok(DeckEvent::Disconnected(_)) => lock(shared).lost(),
            Ok(_) | Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}
