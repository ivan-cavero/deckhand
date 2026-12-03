//! The animation scheduler: one writer thread for every key that moves.
//!
//! Animated keys (GIF, `WebP`, APNG) and live widgets (clock, date) are handed over as
//! [`Entry`] values. One thread owns them all. It picks each frame from the wall
//! clock (`Baked::frame_at`), uploads only the keys whose frame changed with
//! `queue_key_jpeg`, and sends **one** commit per tick, which is what lets fifteen
//! keys run at 60 fps on this panel. It sleeps on a condition variable when nothing
//! moves, so an idle daemon uses no CPU.
//!
//! The thread shares the panel with every other writer through [`DeckLink::run`]'s
//! lock. A *generation* counter keeps it from overwriting a newer paint: whoever
//! changes what a key shows bumps the generation before touching the panel, and a
//! frame prepared under an older generation is dropped inside the lock.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use streamdock_core::PanelSize;
use streamdock_media::Baked;
use streamdock_model::config::MAX_FPS;

use crate::clock::LocalTime;
use crate::link::Deck;
use crate::looks::{render_live, Look};

/// Longest the thread sleeps when only widgets are on the panel: the wall clock can
/// be changed under us, so it looks again at least this often.
const WIDGET_CAP: Duration = Duration::from_secs(30);
/// Slack after the minute boundary, so the redraw never lands a hair early.
const MINUTE_SLACK: Duration = Duration::from_millis(50);
/// Pause after a failed write, so a lost panel is not hammered.
const RETRY: Duration = Duration::from_millis(250);
/// "No deadline": the thread waits for a wake-up instead.
const FAR: Duration = Duration::from_secs(3600);

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// What a key plays.
#[derive(Debug, Clone)]
pub enum Source {
    /// Pre-encoded frames.
    Baked(Arc<Baked>),
    /// Redrawn when the minute changes.
    Clock,
    /// Redrawn when the day changes.
    Date,
}

/// One key the scheduler owns.
#[derive(Debug, Clone)]
pub struct Entry {
    /// Unique, so a replaced entry starts again from its first frame.
    pub id: u64,
    pub logical: usize,
    pub size: PanelSize,
    /// How often the clock is read for this key, 1..=[`MAX_FPS`].
    pub fps: u32,
    pub source: Source,
    /// When the animation started.
    pub started: Instant,
}

impl Entry {
    /// A new entry, started now.
    #[must_use]
    pub fn new(logical: usize, size: PanelSize, fps: u32, source: Source) -> Self {
        Self {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            logical,
            size,
            fps: fps.clamp(1, MAX_FPS),
            source,
            started: Instant::now(),
        }
    }

    /// The entry that plays `look` on key `logical`, or `None` for a still.
    #[must_use]
    pub fn for_look(logical: usize, size: PanelSize, look: &Look) -> Option<Self> {
        match look {
            Look::Still(_) => None,
            Look::Playing(baked, fps) => Some(Self::new(
                logical,
                size,
                *fps,
                Source::Baked(Arc::clone(baked)),
            )),
            Look::Clock => Some(Self::new(logical, size, 1, Source::Clock)),
            Look::Date => Some(Self::new(logical, size, 1, Source::Date)),
        }
    }

    fn is_animated(&self) -> bool {
        matches!(&self.source, Source::Baked(baked) if baked.jpegs.len() > 1)
    }
}

/// What a key currently shows, as far as the panel is concerned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Shown {
    Frame(usize),
    Text(String),
}

enum Bytes {
    Baked(Arc<Baked>, usize),
    Owned(Vec<u8>),
}

/// One frame to send.
pub struct Upload {
    id: u64,
    logical: usize,
    shown: Shown,
    bytes: Bytes,
}

impl Upload {
    /// The key it goes to.
    #[must_use]
    pub fn logical(&self) -> usize {
        self.logical
    }

    /// What the key will show once it is sent.
    #[must_use]
    pub fn shown(&self) -> &Shown {
        &self.shown
    }

    fn jpeg(&self) -> &[u8] {
        match &self.bytes {
            Bytes::Baked(baked, index) => baked.jpegs.get(*index).map_or(&[], Vec::as_slice),
            Bytes::Owned(bytes) => bytes,
        }
    }
}

/// Decides which frames are due. Pure apart from the clock values it is given.
#[derive(Debug, Default)]
pub struct Player {
    shown: HashMap<u64, Shown>,
}

impl Player {
    /// Whether some entry has never been painted.
    #[must_use]
    pub fn has_pending(&self, entries: &[Entry]) -> bool {
        entries
            .iter()
            .any(|entry| !self.shown.contains_key(&entry.id))
    }

    /// The frames to send now: every entry whose frame or text differs from what it shows.
    #[must_use]
    pub fn collect_due(&self, entries: &[Entry], now: Instant, time: &LocalTime) -> Vec<Upload> {
        let mut due = Vec::new();
        for entry in entries {
            let known = self.shown.get(&entry.id);
            match &entry.source {
                Source::Baked(baked) => {
                    let index = baked.frame_at(now.saturating_duration_since(entry.started));
                    let shown = Shown::Frame(index);
                    if known != Some(&shown) && index < baked.jpegs.len() {
                        due.push(Upload {
                            id: entry.id,
                            logical: entry.logical,
                            shown,
                            bytes: Bytes::Baked(Arc::clone(baked), index),
                        });
                    }
                }
                Source::Clock | Source::Date => {
                    let look = if matches!(entry.source, Source::Clock) {
                        Look::Clock
                    } else {
                        Look::Date
                    };
                    let text = if matches!(look, Look::Clock) {
                        time.clock_text()
                    } else {
                        time.date_text()
                    };
                    if known == Some(&Shown::Text(text)) {
                        continue;
                    }
                    match render_live(&look, entry.size, time) {
                        Ok((text, jpeg)) => due.push(Upload {
                            id: entry.id,
                            logical: entry.logical,
                            shown: Shown::Text(text),
                            bytes: Bytes::Owned(jpeg),
                        }),
                        Err(error) => eprintln!("sdd: key {}: {error}", entry.logical + 1),
                    }
                }
            }
        }
        due
    }

    /// Remember that `uploads` reached the panel.
    pub fn commit(&mut self, uploads: &[Upload]) {
        for upload in uploads {
            self.shown.insert(upload.id, upload.shown.clone());
        }
    }

    /// Forget entries that are gone.
    pub fn retain(&mut self, entries: &[Entry]) {
        self.shown
            .retain(|id, _| entries.iter().any(|entry| entry.id == *id));
    }
}

/// How long to wait before the next tick, or `None` when only a wake-up matters.
///
/// Animated keys set the pace: the fastest `fps` among them. With only widgets it is
/// the time to the next minute (never longer than [`WIDGET_CAP`]). Still frames need
/// no ticks at all.
#[must_use]
pub fn tick_interval(entries: &[Entry], time: &LocalTime) -> Option<Duration> {
    let fastest = entries
        .iter()
        .filter(|entry| entry.is_animated())
        .map(|entry| entry.fps)
        .max();
    if let Some(fps) = fastest {
        return Some(Duration::from_micros(1_000_000 / u64::from(fps.max(1))));
    }
    entries
        .iter()
        .any(|entry| matches!(entry.source, Source::Clock | Source::Date))
        .then(|| (time.until_next_minute() + MINUTE_SLACK).min(WIDGET_CAP))
}

struct State {
    deck: Option<Deck>,
    entries: Vec<Entry>,
    paused: bool,
    stop: bool,
}

struct Inner {
    state: Mutex<State>,
    wake: Condvar,
    generation: AtomicU64,
}

impl Inner {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Handle on the writer thread.
pub struct Scheduler {
    inner: Arc<Inner>,
    worker: Option<JoinHandle<()>>,
}

impl Scheduler {
    /// Start the thread. It sleeps until there is something to play.
    #[must_use]
    pub fn start() -> Self {
        let inner = Arc::new(Inner {
            state: Mutex::new(State {
                deck: None,
                entries: Vec::new(),
                paused: false,
                stop: false,
            }),
            wake: Condvar::new(),
            generation: AtomicU64::new(0),
        });
        let thread_inner = Arc::clone(&inner);
        let worker = thread::Builder::new()
            .name("sdd-animation".into())
            .spawn(move || run(&thread_inner))
            .map_err(|error| eprintln!("sdd: cannot start the animation thread: {error}"))
            .ok();
        Self { inner, worker }
    }

    /// Call **before** painting something over keys the scheduler may own: any frame
    /// already prepared is dropped instead of landing on top of the new paint.
    pub fn invalidate(&self) {
        self.inner.generation.fetch_add(1, Ordering::SeqCst);
    }

    /// Replace everything it plays.
    pub fn replace(&self, deck: Option<Deck>, entries: Vec<Entry>) {
        let mut state = self.inner.lock();
        self.inner.generation.fetch_add(1, Ordering::SeqCst);
        state.deck = deck;
        state.entries = entries;
        self.inner.wake.notify_all();
    }

    /// Play `entry` instead of whatever its key played.
    pub fn put(&self, entry: Entry) {
        let mut state = self.inner.lock();
        self.inner.generation.fetch_add(1, Ordering::SeqCst);
        state.entries.retain(|old| old.logical != entry.logical);
        state.entries.push(entry);
        self.inner.wake.notify_all();
    }

    /// Stop playing key `logical`.
    pub fn remove(&self, logical: usize) {
        let mut state = self.inner.lock();
        self.inner.generation.fetch_add(1, Ordering::SeqCst);
        state.entries.retain(|old| old.logical != logical);
        self.inner.wake.notify_all();
    }

    /// Stop everything (profile change, panel lost) and resume if it was paused.
    pub fn clear(&self) {
        let mut state = self.inner.lock();
        self.inner.generation.fetch_add(1, Ordering::SeqCst);
        state.entries.clear();
        state.paused = false;
        self.inner.wake.notify_all();
    }

    /// Hold the animations while the panel sleeps, or let them go on.
    pub fn pause(&self, paused: bool) {
        let mut state = self.inner.lock();
        state.paused = paused;
        self.inner.wake.notify_all();
    }

    /// How many keys it owns.
    #[must_use]
    pub fn len(&self) -> usize {
        self.inner.lock().entries.len()
    }

    /// Whether it plays nothing.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl Drop for Scheduler {
    fn drop(&mut self) {
        self.inner.lock().stop = true;
        self.inner.wake.notify_all();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

struct Work {
    entries: Vec<Entry>,
    deck: Deck,
    generation: u64,
}

/// Block until there is work: an unpainted entry or a tick that is due.
fn wait_for_work(inner: &Inner, player: &Player, next: Instant) -> Option<Work> {
    let mut state = inner.lock();
    loop {
        if state.stop {
            return None;
        }
        let Some(deck) = state.deck.clone().filter(|_| !state.paused) else {
            state = inner
                .wake
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
            continue;
        };
        if state.entries.is_empty() {
            state = inner
                .wake
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
            continue;
        }
        let now = Instant::now();
        if player.has_pending(&state.entries) || now >= next {
            return Some(Work {
                entries: state.entries.clone(),
                deck,
                generation: inner.generation.load(Ordering::SeqCst),
            });
        }
        state = inner
            .wake
            .wait_timeout(state, next - now)
            .unwrap_or_else(PoisonError::into_inner)
            .0;
    }
}

fn run(inner: &Inner) {
    let mut player = Player::default();
    let mut next = Instant::now();
    let mut complained = false;
    while let Some(work) = wait_for_work(inner, &player, next) {
        let now = Instant::now();
        let time = LocalTime::now();
        player.retain(&work.entries);
        let due = player.collect_due(&work.entries, now, &time);
        let mut retry = false;
        if !due.is_empty() {
            let sent = work.deck.with(|device| {
                // A newer paint happened since this work was taken: drop the frames.
                if inner.generation.load(Ordering::SeqCst) != work.generation {
                    return Ok(false);
                }
                for upload in &due {
                    device.queue_key_jpeg(upload.logical, upload.jpeg())?;
                }
                // One commit for every key that changed.
                device.refresh()?;
                Ok(true)
            });
            match sent {
                Ok(true) => {
                    player.commit(&due);
                    complained = false;
                }
                Ok(false) => {}
                Err(error) => {
                    retry = true;
                    if !complained {
                        eprintln!("sdd: animation write failed: {error}");
                        complained = true;
                    }
                }
            }
        }
        next = match tick_interval(&work.entries, &time) {
            _ if retry => now + RETRY,
            Some(tick) => {
                let planned = next + tick;
                if planned <= now {
                    now + tick
                } else {
                    planned
                }
            }
            None => now + FAR,
        };
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use streamdock_core::MODEL_293SV3;

    use super::*;
    use crate::testutil::MockDeck;

    fn time(second: u32) -> LocalTime {
        LocalTime {
            year: 2026,
            month: 12,
            day: 3,
            hour: 10,
            minute: 30,
            second,
        }
    }

    fn baked(frames: usize, delay_ms: u64) -> Arc<Baked> {
        Arc::new(Baked {
            jpegs: (0..frames)
                .map(|index| vec![0xFF, 0xD8, u8::try_from(index).unwrap_or(0)])
                .collect(),
            delays: vec![Duration::from_millis(delay_ms); frames],
        })
    }

    fn size() -> PanelSize {
        MODEL_293SV3.cell(0).expect("key 0").size
    }

    #[test]
    fn frames_are_chosen_from_the_clock_and_only_when_they_change() {
        let entry = Entry::new(0, size(), 10, Source::Baked(baked(3, 100)));
        let start = entry.started;
        let entries = [entry];
        let mut player = Player::default();

        let first = player.collect_due(&entries, start, &time(0));
        assert_eq!(first.len(), 1, "an unpainted key is due at once");
        assert_eq!(first[0].shown(), &Shown::Frame(0));
        player.commit(&first);

        let same = player.collect_due(&entries, start + Duration::from_millis(40), &time(0));
        assert!(same.is_empty(), "frame 0 is still frame 0");

        let second = player.collect_due(&entries, start + Duration::from_millis(130), &time(0));
        assert_eq!(second[0].shown(), &Shown::Frame(1));
        player.commit(&second);

        // A slow tick skips a frame instead of slowing the animation down.
        let skipped = player.collect_due(&entries, start + Duration::from_millis(290), &time(0));
        assert_eq!(skipped[0].shown(), &Shown::Frame(2));
        player.commit(&skipped);

        let looped = player.collect_due(&entries, start + Duration::from_millis(305), &time(0));
        assert_eq!(looped[0].shown(), &Shown::Frame(0), "it loops");
    }

    #[test]
    fn a_failed_write_is_not_remembered_so_the_frame_is_sent_again() {
        let entry = Entry::new(0, size(), 10, Source::Baked(baked(2, 100)));
        let start = entry.started;
        let entries = [entry];
        let player = Player::default();
        assert_eq!(player.collect_due(&entries, start, &time(0)).len(), 1);
        assert_eq!(
            player.collect_due(&entries, start, &time(0)).len(),
            1,
            "nothing was committed"
        );
    }

    #[test]
    fn a_clock_is_redrawn_only_when_the_minute_changes() {
        let entries = [Entry::new(1, size(), 1, Source::Clock)];
        let mut player = Player::default();
        let now = Instant::now();
        let first = player.collect_due(&entries, now, &time(5));
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].shown(), &Shown::Text("10:30".to_owned()));
        assert!(first[0].jpeg().starts_with(&[0xFF, 0xD8]));
        player.commit(&first);
        assert!(player.collect_due(&entries, now, &time(59)).is_empty());
        let mut later = time(0);
        later.minute = 31;
        assert_eq!(
            player.collect_due(&entries, now, &later)[0].shown(),
            &Shown::Text("10:31".to_owned())
        );
    }

    #[test]
    fn the_tick_follows_the_fastest_animated_key_and_is_capped() {
        let slow = Entry::new(0, size(), 5, Source::Baked(baked(4, 100)));
        let fast = Entry::new(1, size(), 20, Source::Baked(baked(4, 100)));
        let silly = Entry::new(2, size(), 500, Source::Baked(baked(4, 100)));
        assert_eq!(silly.fps, MAX_FPS, "the model's cap applies");
        assert_eq!(
            tick_interval(&[slow.clone(), fast], &time(0)),
            Some(Duration::from_millis(50))
        );
        assert_eq!(
            tick_interval(&[slow.clone(), silly], &time(0)),
            Some(Duration::from_micros(1_000_000 / 30))
        );
        assert_eq!(
            tick_interval(&[slow], &time(0)),
            Some(Duration::from_millis(200))
        );
    }

    #[test]
    fn stills_need_no_ticks_and_widgets_wait_for_the_minute() {
        assert_eq!(tick_interval(&[], &time(0)), None);
        let one_frame = Entry::new(0, size(), 30, Source::Baked(baked(1, 100)));
        assert_eq!(tick_interval(&[one_frame], &time(0)), None);
        let clock = Entry::new(0, size(), 1, Source::Clock);
        assert_eq!(
            tick_interval(std::slice::from_ref(&clock), &time(40)),
            Some(Duration::from_secs(20) + MINUTE_SLACK)
        );
        assert_eq!(
            tick_interval(&[clock], &time(0)),
            Some(WIDGET_CAP),
            "never sleeps longer than the cap"
        );
    }

    #[test]
    fn the_thread_uploads_changed_keys_with_one_commit_per_tick_and_stops_on_clear() {
        let (deck, log) = MockDeck::pair();
        let scheduler = Scheduler::start();
        let entries = vec![
            Entry::new(0, size(), 30, Source::Baked(baked(2, 40))),
            Entry::new(1, size(), 30, Source::Baked(baked(2, 40))),
        ];
        scheduler.replace(Some(deck), entries);
        std::thread::sleep(Duration::from_millis(400));
        let headers = log.count(b"BAT");
        let commits = log.count(b"STP");
        assert!(commits >= 3, "it ticked: {commits} commits");
        assert!(
            headers >= commits && headers <= commits * 2,
            "at most two keys per commit, {headers} uploads for {commits} commits"
        );
        scheduler.clear();
        std::thread::sleep(Duration::from_millis(60));
        let settled = log.count(b"STP");
        std::thread::sleep(Duration::from_millis(250));
        assert_eq!(log.count(b"STP"), settled, "nothing is written after clear");
        assert!(scheduler.is_empty());
    }

    #[test]
    fn a_still_playlist_is_painted_once_and_then_the_thread_sleeps() {
        let (deck, log) = MockDeck::pair();
        let scheduler = Scheduler::start();
        scheduler.replace(
            Some(deck),
            vec![Entry::new(0, size(), 30, Source::Baked(baked(1, 100)))],
        );
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(log.count(b"BAT"), 1);
        assert_eq!(log.count(b"STP"), 1);
    }
}
