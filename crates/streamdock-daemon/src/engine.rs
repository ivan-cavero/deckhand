//! The daemon's state and what each request does to it.

use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use streamdock_actions::Action;
use streamdock_core::{StreamDockDevice, MODEL_293SV3};
use streamdock_ipc::{DaemonState, Event, Request, Response, ServerMessage};
use streamdock_model::{config, Config, Profile};

use crate::chains::{default_executor, Runner, SharedExecutor};
use crate::link::Deck;
use crate::looks::{self, Look, SlotLooks};
use crate::scheduler::{Entry, Scheduler};
use crate::{autoswitch, bootlogo, validate};

/// The engine, shared between the supervisor and every client thread.
pub type Shared = Arc<Mutex<Engine>>;

/// Lock the engine. A poisoned lock means a thread panicked mid-update; the
/// data is still a valid config, so keep serving instead of cascading the panic.
pub fn lock(shared: &Shared) -> MutexGuard<'_, Engine> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Everything the daemon knows.
pub struct Engine {
    dir: PathBuf,
    config: Config,
    deck: Option<Deck>,
    firmware: Option<String>,
    /// Which cells currently show something this daemon painted, so switching
    /// to a sparser profile clears the cells it no longer uses.
    painted: Vec<bool>,
    /// The prepared faces of the active profile, by logical key.
    looks: Vec<Option<SlotLooks>>,
    /// Which keys that toggle currently show their second face. In memory only: a
    /// profile that is applied starts from the first face again.
    toggled: Vec<bool>,
    /// What went wrong the last time a profile was painted, per key.
    problems: Vec<String>,
    scheduler: Scheduler,
    runner: Arc<Runner>,
    clients: Vec<(u64, Sender<ServerMessage>)>,
    next_client: u64,
    stop: Sender<()>,
}

impl Engine {
    /// An engine over a loaded config. `stop` is signalled by `Shutdown`.
    #[must_use]
    pub fn new(dir: PathBuf, config: Config, stop: Sender<()>) -> Self {
        Self::with_executor(dir, config, stop, default_executor())
    }

    /// Same, with the executor that performs actions chosen by the caller.
    #[must_use]
    pub fn with_executor(
        dir: PathBuf,
        config: Config,
        stop: Sender<()>,
        executor: SharedExecutor,
    ) -> Self {
        let count = MODEL_293SV3.key_count();
        Self {
            dir,
            config,
            deck: None,
            firmware: None,
            painted: vec![false; count],
            looks: vec![None; count],
            toggled: vec![false; count],
            problems: Vec::new(),
            scheduler: Scheduler::start(),
            runner: Runner::new(executor),
            clients: Vec::new(),
            next_client: 1,
            stop,
        }
    }

    /// The runner that performs chains and tracks held keys.
    #[must_use]
    pub fn runner(&self) -> Arc<Runner> {
        Arc::clone(&self.runner)
    }

    /// Per-key problems found the last time a profile was painted.
    #[must_use]
    pub fn problems(&self) -> &[String] {
        &self.problems
    }

    /// Register a client's outbox; returns the id to unsubscribe with.
    pub fn subscribe(&mut self, outbox: Sender<ServerMessage>) -> u64 {
        let id = self.next_client;
        self.next_client += 1;
        self.clients.push((id, outbox));
        id
    }

    /// Forget a client.
    pub fn unsubscribe(&mut self, id: u64) {
        self.clients.retain(|(client, _)| *client != id);
    }

    /// Send an event to every client, dropping the ones that went away.
    pub fn broadcast(&mut self, event: &Event) {
        self.clients
            .retain(|(_, outbox)| outbox.send(ServerMessage::Event(event.clone())).is_ok());
    }

    /// Whether the panel is open and answering.
    #[must_use]
    pub fn is_connected(&self) -> bool {
        self.deck.as_ref().is_some_and(|deck| deck.is_connected())
    }

    /// Current state, as a client sees it.
    #[must_use]
    pub fn state(&self) -> DaemonState {
        DaemonState {
            connected: self.is_connected(),
            firmware: self.firmware.clone(),
            active: self.config.active.clone(),
            version: env!("CARGO_PKG_VERSION").to_owned(),
        }
    }

    /// A panel just opened: remember it, read its firmware, paint the active profile.
    pub fn connected(&mut self, deck: Deck) {
        self.firmware = deck.firmware();
        self.deck = Some(deck);
        self.painted.fill(false);
        self.repaint_active();
        self.broadcast(&Event::Connection { connected: true });
    }

    /// The session ended for good (its worker stopped).
    pub fn disconnected(&mut self) {
        self.panel_gone();
        self.deck = None;
        self.broadcast(&Event::Connection { connected: false });
    }

    /// The panel came back after a replug: its screen is blank again.
    pub fn reconnected(&mut self) {
        self.painted.fill(false);
        self.repaint_active();
        self.broadcast(&Event::Connection { connected: true });
    }

    /// The panel went away; the session keeps retrying by itself.
    pub fn lost(&mut self) {
        self.panel_gone();
        self.broadcast(&Event::Connection { connected: false });
    }

    /// Nothing may keep writing to, or holding keys for, a panel that is not there.
    fn panel_gone(&mut self) {
        self.scheduler.clear();
        self.release_held();
    }

    fn release_held(&self) {
        let released = self.runner.release_all();
        if released > 0 {
            eprintln!("sdd: released {released} key(s) a KeyDown had left pressed");
        }
    }

    /// A key went down. Flips a toggle key (and repaints it) and returns the press chain.
    pub fn on_press(&mut self, logical: usize) -> Option<Vec<Action>> {
        let slot = self.active_slot(logical)?.clone();
        if slot.alt.is_some() {
            self.toggled[logical] = !self.toggled[logical];
            if let Err(message) = self.show_state(logical) {
                eprintln!("sdd: key {}: {message}", logical + 1);
            }
        }
        (!slot.press.is_empty()).then_some(slot.press)
    }

    /// A key came back up: the release chain, if it has one.
    #[must_use]
    pub fn on_release(&self, logical: usize) -> Option<Vec<Action>> {
        let slot = self.active_slot(logical)?;
        (!slot.release.is_empty()).then(|| slot.release.clone())
    }

    /// Whether a toggle key currently shows its second face.
    #[must_use]
    pub fn is_toggled(&self, logical: usize) -> bool {
        self.toggled.get(logical).copied().unwrap_or(false)
    }

    fn active_slot(&self, logical: usize) -> Option<&streamdock_model::KeySlot> {
        self.config
            .profiles
            .get(self.config.active.as_deref()?)?
            .slot(logical)
    }

    /// The foreground program changed to `exe`: apply the profile whose rule names it.
    ///
    /// Returns the profile applied, or `None` when no rule matches (the current
    /// profile stays) or it is already active.
    ///
    /// # Errors
    ///
    /// The problems of painting it.
    pub fn auto_switch(&mut self, exe: &str) -> Result<Option<String>, String> {
        let Some(name) = autoswitch::profile_for(&self.config.profiles, exe) else {
            return Ok(None);
        };
        if self.config.active.as_deref() == Some(name.as_str()) {
            return Ok(None);
        }
        let result = self.apply(&name);
        self.broadcast(&Event::ConfigChanged);
        result.map(|()| Some(name))
    }

    fn repaint_active(&mut self) {
        let Some(name) = self.config.active.clone() else {
            return;
        };
        if let Err(message) = self.apply(&name) {
            eprintln!("sdd: painting {name:?}: {message}");
        }
    }

    fn save(&self) -> Result<(), String> {
        config::save(&self.dir, &self.config)
            .map_err(|error| format!("cannot save the config: {error}"))
    }

    fn deck(&self) -> Result<&Deck, String> {
        self.deck
            .as_ref()
            .ok_or_else(|| "no device connected".to_owned())
    }

    /// Make `name` the active profile and, if a panel is open, paint it.
    ///
    /// A key that cannot be painted (a missing file, an undecodable animation) does not
    /// stop the others: the profile is on the panel and the error lists every key that
    /// is not.
    ///
    /// # Errors
    ///
    /// An unknown profile, a failed save or write, or the per-key problems.
    pub fn apply(&mut self, name: &str) -> Result<(), String> {
        let profile = self
            .config
            .profiles
            .get(name)
            .cloned()
            .ok_or_else(|| format!("no profile named {name:?}"))?;
        self.config.active = Some(name.to_owned());
        self.save()?;
        self.paint_profile(&profile)
    }

    fn paint_profile(&mut self, profile: &Profile) -> Result<(), String> {
        // A held key belongs to the profile that pressed it; the animations too.
        self.release_held();
        self.scheduler.clear();
        let count = MODEL_293SV3.key_count();
        self.toggled.fill(false);
        self.looks = vec![None; count];
        self.problems.clear();
        let Some(deck) = self.deck.clone() else {
            return Ok(());
        };

        let mut looks: Vec<Option<SlotLooks>> = vec![None; count];
        for slot in &profile.keys {
            if slot.logical >= count {
                self.problems.push(format!(
                    "key {}: the panel has only {count} keys",
                    slot.logical + 1
                ));
                continue;
            }
            let key = slot.logical + 1;
            let primary = match looks::prepare(&self.dir, slot.logical, &slot.face, &slot.image) {
                Ok(look) => Some(look),
                Err(error) => {
                    self.problems.push(format!("key {key}: {error}"));
                    None
                }
            };
            let alt = slot.alt.as_ref().and_then(|alt| {
                match looks::prepare(&self.dir, slot.logical, &alt.face, &alt.image) {
                    Ok(look) => Some(look),
                    Err(error) => {
                        self.problems
                            .push(format!("key {key} second state: {error}"));
                        None
                    }
                }
            });
            looks[slot.logical] = Some(SlotLooks { primary, alt });
        }

        let first = |cell: usize| -> Option<&Look> {
            looks[cell].as_ref().and_then(|slot| slot.primary.as_ref())
        };
        let frames: Vec<Option<&image::DynamicImage>> = (0..count)
            .map(|cell| match first(cell) {
                Some(Look::Still(picture)) => Some(picture),
                _ => None,
            })
            .collect();
        let entries: Vec<Entry> = (0..count)
            .filter_map(|cell| {
                let size = looks::key_size(cell).ok()?;
                Entry::for_look(cell, size, first(cell)?)
            })
            .collect();
        let shows: Vec<bool> = (0..count).map(|cell| first(cell).is_some()).collect();
        let stale: Vec<usize> = (0..count)
            .filter(|&cell| self.painted[cell] && !shows[cell])
            .collect();
        let any_still = frames.iter().any(Option::is_some);

        deck.with(|device| {
            device.set_brightness(profile.brightness)?;
            for &cell in &stale {
                device.clear_key(cell)?;
            }
            if any_still {
                device.paint_panel(&frames)?;
            }
            Ok(())
        })
        .map_err(|error| error.to_string())?;
        self.painted = shows;
        self.looks = looks;
        // Animated keys and widgets are painted by the scheduler from here on.
        self.scheduler.replace(Some(deck), entries);

        if self.problems.is_empty() {
            Ok(())
        } else {
            for problem in &self.problems {
                eprintln!("sdd: {}: {problem}", profile.name);
            }
            Err(format!(
                "{:?} is on the panel, but {} key(s) could not be painted: {}",
                profile.name,
                self.problems.len(),
                self.problems.join("; ")
            ))
        }
    }

    /// Paint key `logical` with the face its toggle state calls for.
    fn show_state(&mut self, logical: usize) -> Result<(), String> {
        let deck = self.deck()?.clone();
        let Some(slot) = self.looks.get(logical).and_then(Option::as_ref) else {
            return Ok(());
        };
        let wanted = if self.toggled[logical] {
            slot.alt.as_ref()
        } else {
            slot.primary.as_ref()
        };
        // A state whose file failed to load keeps showing what is there.
        let Some(look) = wanted else {
            return Ok(());
        };
        match look {
            Look::Still(picture) => {
                // The scheduler must let go of the key before the still lands on it.
                self.scheduler.remove(logical);
                deck.with(|device: &StreamDockDevice| device.set_key_image(logical, picture))
                    .map_err(|error| error.to_string())?;
            }
            moving => {
                let size = looks::key_size(logical)?;
                if let Some(entry) = Entry::for_look(logical, size, moving) {
                    self.scheduler.put(entry);
                }
            }
        }
        self.painted[logical] = true;
        Ok(())
    }

    /// Carry out one request.
    ///
    /// # Errors
    ///
    /// A message for a person, sent back to the client as a failure.
    pub fn handle(&mut self, request: Request) -> Result<Response, String> {
        match request {
            Request::GetState => return Ok(Response::State(self.state())),
            Request::GetConfig => return Ok(Response::Config(Box::new(self.config.clone()))),
            Request::CreateProfile { name } => self.create_profile(&name)?,
            Request::DeleteProfile { name } => self.delete_profile(&name)?,
            Request::ApplyProfile { name } => {
                let result = self.apply(&name);
                self.broadcast(&Event::ConfigChanged);
                result?;
                return Ok(Response::Ok);
            }
            Request::PutProfile { profile, previous } => {
                self.put_profile(*profile, previous.as_deref())?;
            }
            Request::SetBootLogo { path, confirm } => self.set_boot_logo(&path, confirm)?,
            Request::SetBrightness { percent } => return self.set_brightness(percent),
            Request::Wake => {
                self.scheduler.pause(false);
                return self.with_deck(StreamDockDevice::wake);
            }
            Request::Sleep => {
                self.scheduler.pause(true);
                return self.with_deck(StreamDockDevice::sleep);
            }
            Request::Shutdown => {
                // No key may stay pressed because the daemon went away. The deck is
                // otherwise left exactly as it is: stopping is not the user asking for
                // the factory logo.
                self.scheduler.clear();
                self.release_held();
                let _ = self.stop.send(());
                return Ok(Response::Ok);
            }
        }
        self.broadcast(&Event::ConfigChanged);
        Ok(Response::Ok)
    }

    fn create_profile(&mut self, name: &str) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("a profile needs a name".to_owned());
        }
        if self.config.profiles.contains_key(name) {
            return Err(format!("a profile named {name:?} already exists"));
        }
        self.config
            .profiles
            .insert(name.to_owned(), Profile::empty(name));
        self.save()
    }

    fn delete_profile(&mut self, name: &str) -> Result<(), String> {
        if self.config.profiles.len() <= 1 {
            return Err("the last profile cannot be deleted".to_owned());
        }
        self.config
            .profiles
            .remove(name)
            .ok_or_else(|| format!("no profile named {name:?}"))?;
        if self.config.active.as_deref() == Some(name) {
            let next = self.config.profiles.keys().next().cloned();
            self.config.active.clone_from(&next);
            self.save()?;
            if let Some(next) = next {
                return self.apply(&next);
            }
            return Ok(());
        }
        self.save()
    }

    /// Create or replace a profile. Everything is checked before the config changes.
    fn put_profile(&mut self, mut profile: Profile, previous: Option<&str>) -> Result<(), String> {
        let trimmed = profile.name.trim().to_owned();
        profile.name = trimmed;
        validate::profile(
            &profile,
            &validate::Context {
                dir: &self.dir,
                existing: &self.config.profiles,
                previous,
            },
        )?;
        let backup = self.config.clone();
        let name = profile.name.clone();
        if let Some(old) = previous.filter(|old| *old != name) {
            if self.config.profiles.remove(old).is_some()
                && self.config.active.as_deref() == Some(old)
            {
                self.config.active = Some(name.clone());
            }
        }
        self.config.profiles.insert(name.clone(), profile);
        if let Err(error) = self.save() {
            self.config = backup;
            return Err(error);
        }
        if self.config.active.as_deref() == Some(name.as_str()) {
            self.repaint_active();
        }
        Ok(())
    }

    /// Replace the splash the panel shows at power-on. Only when `confirm` is true.
    fn set_boot_logo(&mut self, path: &str, confirm: bool) -> Result<(), String> {
        if !confirm {
            return Err(
                "refusing to replace the boot logo without confirm: it overwrites the splash \
                 stored in the panel and there is no verified way to restore the factory one. \
                 Send the request again with confirm set to true."
                    .to_owned(),
            );
        }
        let reports = bootlogo::prepare(&looks::resolve(&self.dir, path))?;
        let deck = self.deck()?.clone();
        let warning = deck
            .with(|device| bootlogo::write(device, &reports))
            .map_err(|error| format!("the boot logo was not written: {error}"))?;
        if let Some(warning) = warning {
            eprintln!("sdd: {warning}");
        }
        self.config.boot_background = Some(path.to_owned());
        self.save()?;
        // The commit painted the logo bytes over the keys and the clean-up blanked them.
        self.painted.fill(false);
        self.repaint_active();
        Ok(())
    }

    fn set_brightness(&mut self, percent: u8) -> Result<Response, String> {
        let percent = percent.min(100);
        self.deck()?
            .with(|device| device.set_brightness(percent))
            .map_err(|error| error.to_string())?;
        if let Some(name) = self.config.active.clone() {
            if let Some(profile) = self.config.profiles.get_mut(&name) {
                profile.brightness = percent;
            }
            self.save()?;
        }
        Ok(Response::Ok)
    }

    fn with_deck(
        &self,
        action: impl FnOnce(&StreamDockDevice) -> streamdock_core::Result<()>,
    ) -> Result<Response, String> {
        self.deck()?
            .with(action)
            .map(|()| Response::Ok)
            .map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::mpsc::channel;

    use image::{Rgb, RgbImage};
    use streamdock_actions::Modifier;
    use streamdock_model::config::MAX_FPS;
    use streamdock_model::{AltFace, Face, Fit, KeySlot, Policy};

    use super::*;
    use crate::chains::tests::Recorder;
    use crate::testutil::{MockDeck, Recorded};

    struct Rig {
        engine: Engine,
        dir: PathBuf,
        recorder: Arc<Recorder>,
        log: Recorded,
    }

    fn rig(name: &str) -> Rig {
        let dir = std::env::temp_dir().join(format!("sdd-engine-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("scratch");
        let (stop, _) = channel();
        let recorder = Arc::new(Recorder::default());
        let mut engine = Engine::with_executor(
            dir.clone(),
            Config::default(),
            stop,
            Arc::clone(&recorder) as SharedExecutor,
        );
        let (deck, log) = MockDeck::pair();
        engine.connected(deck);
        log.reset();
        Rig {
            engine,
            dir,
            recorder,
            log,
        }
    }

    fn picture(dir: &Path, name: &str, shade: u8) -> String {
        let path = dir.join(name);
        RgbImage::from_pixel(8, 8, Rgb([shade, 100, 0]))
            .save(&path)
            .expect("write test image");
        path.to_string_lossy().into_owned()
    }

    fn put(rig: &mut Rig, profile: Profile, previous: Option<&str>) -> Result<Response, String> {
        rig.engine.handle(Request::PutProfile {
            profile: Box::new(profile),
            previous: previous.map(str::to_owned),
        })
    }

    fn profile_with(slots: Vec<KeySlot>) -> Profile {
        let mut profile = Profile::empty("Game");
        for slot in slots {
            profile.put(slot);
        }
        profile
    }

    #[test]
    fn profiles_can_be_created_once_and_the_last_one_is_protected() {
        let mut rig = rig("profiles");
        let engine = &mut rig.engine;
        engine
            .handle(Request::CreateProfile {
                name: " Work ".into(),
            })
            .expect("create");
        assert!(engine
            .handle(Request::CreateProfile {
                name: "Work".into()
            })
            .is_err());
        engine
            .handle(Request::DeleteProfile {
                name: "Work".into(),
            })
            .expect("delete");
        assert!(engine
            .handle(Request::DeleteProfile {
                name: "Default".into()
            })
            .is_err());
    }

    #[test]
    fn put_profile_refuses_a_missing_file_and_leaves_the_config_alone() {
        let mut rig = rig("missing");
        let missing = rig.dir.join("nope.png").to_string_lossy().into_owned();
        let profile = profile_with(vec![KeySlot::still(3, &missing)]);
        let error = put(&mut rig, profile, None).expect_err("missing file");
        assert!(
            error.contains("key 4") && error.contains("nope.png"),
            "{error}"
        );
        assert!(!rig.engine.config.profiles.contains_key("Game"));
        assert!(
            config::load(&rig.dir).expect("reload").profiles.len() == 1,
            "nothing was saved"
        );
    }

    #[test]
    fn put_profile_accepts_relative_and_absolute_paths() {
        let mut rig = rig("paths");
        picture(&rig.dir, "rel.png", 10);
        let absolute = picture(&rig.dir, "abs.png", 20);
        let profile = profile_with(vec![
            KeySlot::still(0, "rel.png"),
            KeySlot::still(1, &absolute),
        ]);
        put(&mut rig, profile, None).expect("both resolve");
        assert!(rig.engine.config.profiles.contains_key("Game"));
    }

    #[test]
    fn put_profile_checks_names_keys_brightness_fps_and_actions() {
        let mut rig = rig("fields");
        let good = picture(&rig.dir, "a.png", 1);

        let mut blank = Profile::empty("   ");
        blank.brightness = 50;
        assert!(put(&mut rig, blank, None)
            .expect_err("name")
            .contains("name"));

        let duplicate = Profile::empty("Default");
        assert!(put(&mut rig, duplicate, None)
            .expect_err("duplicate")
            .contains("already exists"));

        let outside = profile_with(vec![KeySlot::still(40, &good)]);
        assert!(put(&mut rig, outside, None)
            .expect_err("range")
            .contains("key 41"));

        let mut bright = Profile::empty("B");
        bright.brightness = 101;
        assert!(put(&mut rig, bright, None)
            .expect_err("brightness")
            .contains("brightness"));

        for fps in [0, MAX_FPS + 1] {
            let mut slot = KeySlot::still(0, &good);
            slot.face = Face::Motion {
                fps,
                fit: Fit::Cover,
            };
            let error = put(&mut rig, profile_with(vec![slot]), None).expect_err("fps");
            assert!(error.contains("fps"), "{error}");
        }

        let mut slot = KeySlot::still(5, &good);
        slot.press = vec![
            Action::Wait { millis: 1 },
            Action::Hotkey {
                key: "nonsense".into(),
                modifiers: vec![],
                repeat: 1,
            },
        ];
        let error = put(&mut rig, profile_with(vec![slot]), None).expect_err("action");
        assert!(
            error.contains("key 6") && error.contains("press step 2"),
            "{error}"
        );

        let mut rule = Profile::empty("R");
        rule.rule = Some("C:\\Games\\Wow.exe".into());
        assert!(put(&mut rig, rule, None)
            .expect_err("rule")
            .contains("executable name"));
    }

    #[test]
    fn a_motion_file_must_decode() {
        let mut rig = rig("motion");
        let junk = rig.dir.join("junk.gif");
        std::fs::write(&junk, b"not a gif at all").expect("junk");
        let mut slot = KeySlot::still(0, &junk.to_string_lossy());
        slot.face = Face::Motion {
            fps: 10,
            fit: Fit::Cover,
        };
        let error = put(&mut rig, profile_with(vec![slot]), None).expect_err("junk motion");
        assert!(
            error.contains("key 1") && error.contains("junk.gif"),
            "{error}"
        );
    }

    #[test]
    fn the_one_input_policy_is_enforced_by_put_profile() {
        let mut rig = rig("policy");
        let good = picture(&rig.dir, "a.png", 1);
        let mut slot = KeySlot::still(7, &good);
        slot.press = vec![
            Action::TypeText { text: "a".into() },
            Action::Media {
                key: streamdock_actions::MediaKey::Mute,
            },
        ];
        let mut game = profile_with(vec![slot.clone()]);
        game.policy = Some(Policy::OneInputPerPress);
        let error = put(&mut rig, game, None).expect_err("two inputs");
        assert!(
            error.contains("key 8") && error.contains("press step 2"),
            "{error}"
        );

        // The same chain is fine without the policy.
        put(&mut rig, profile_with(vec![slot]), None).expect("no policy");

        // Push to talk is allowed under it.
        let mut talk = KeySlot::still(7, &good);
        talk.press = vec![Action::KeyDown {
            key: "v".into(),
            modifiers: vec![Modifier::Control],
        }];
        talk.release = vec![Action::KeyUp {
            key: "v".into(),
            modifiers: vec![Modifier::Control],
        }];
        let mut ptt = profile_with(vec![talk]);
        ptt.name = "Voice".into();
        ptt.policy = Some(Policy::OneInputPerPress);
        put(&mut rig, ptt, None).expect("one input held");
    }

    #[test]
    fn renaming_replaces_instead_of_duplicating_and_follows_the_active_profile() {
        let mut rig = rig("rename");
        let good = picture(&rig.dir, "a.png", 1);
        put(&mut rig, profile_with(vec![KeySlot::still(0, &good)]), None).expect("create");
        rig.engine
            .handle(Request::ApplyProfile {
                name: "Game".into(),
            })
            .expect("apply");

        let mut renamed = rig.engine.config.profiles["Game"].clone();
        renamed.name = "Raid".into();
        put(&mut rig, renamed.clone(), Some("Game")).expect("rename");
        let profiles = &rig.engine.config.profiles;
        assert!(profiles.contains_key("Raid") && !profiles.contains_key("Game"));
        assert_eq!(rig.engine.state().active.as_deref(), Some("Raid"));

        // Saving under the same name with itself as previous is an update, not a clash.
        put(&mut rig, renamed.clone(), Some("Raid")).expect("update");
        // A rename onto another existing profile is a clash.
        renamed.name = "Default".into();
        assert!(put(&mut rig, renamed, Some("Raid")).is_err());
        assert_eq!(rig.engine.config.profiles.len(), 2);
    }

    #[test]
    fn a_missing_file_does_not_stop_the_other_keys_from_painting() {
        let mut rig = rig("partial");
        let good = picture(&rig.dir, "a.png", 1);
        let mut profile = profile_with(vec![
            KeySlot::still(0, &good),
            KeySlot::still(1, "never-made.png"),
            KeySlot::still(2, &good),
        ]);
        profile.name = "Mixed".into();
        rig.engine.config.profiles.insert("Mixed".into(), profile);
        let error = rig.engine.apply("Mixed").expect_err("one key is broken");
        assert!(
            error.contains("key 2") && error.contains("never-made.png"),
            "{error}"
        );
        assert_eq!(rig.engine.problems().len(), 1);
        assert_eq!(rig.log.count(b"BAT"), 2, "the other two keys were painted");
        assert_eq!(rig.engine.state().active.as_deref(), Some("Mixed"));
    }

    #[test]
    fn painting_follows_the_logical_index_and_stale_cells_are_cleared() {
        let mut rig = rig("sparse");
        let good = picture(&rig.dir, "a.png", 1);
        let mut first = profile_with(vec![KeySlot::still(4, &good), KeySlot::still(9, &good)]);
        first.name = "One".into();
        let mut second = profile_with(vec![KeySlot::still(9, &good)]);
        second.name = "Two".into();
        rig.engine.config.profiles.insert("One".into(), first);
        rig.engine.config.profiles.insert("Two".into(), second);
        rig.engine.apply("One").expect("one");
        assert_eq!(rig.log.count(b"BAT"), 2);
        assert_eq!(rig.engine.painted.iter().filter(|p| **p).count(), 2);
        assert!(rig.engine.painted[4] && rig.engine.painted[9]);
        rig.log.reset();
        rig.engine.apply("Two").expect("two");
        assert_eq!(rig.log.count(b"CLE"), 1, "key 4 is cleared");
        assert!(!rig.engine.painted[4] && rig.engine.painted[9]);
    }

    fn toggle_profile(dir: &Path) -> Profile {
        let mut slot = KeySlot::still(6, &picture(dir, "on.png", 200));
        slot.alt = Some(AltFace {
            label: "Muted".into(),
            face: Face::Image,
            image: picture(dir, "off.png", 20),
        });
        slot.press = vec![Action::Media {
            key: streamdock_actions::MediaKey::Mute,
        }];
        let mut profile = profile_with(vec![slot]);
        profile.name = "Chat".into();
        profile
    }

    #[test]
    fn a_toggle_key_flips_on_every_press_and_repaints_that_key() {
        let mut rig = rig("toggle");
        let profile = toggle_profile(&rig.dir);
        rig.engine.config.profiles.insert("Chat".into(), profile);
        rig.engine.apply("Chat").expect("apply");
        assert!(!rig.engine.is_toggled(6));
        rig.log.reset();

        let chain = rig.engine.on_press(6).expect("press chain comes back");
        assert_eq!(chain.len(), 1);
        assert!(rig.engine.is_toggled(6));
        assert_eq!((rig.log.count(b"BAT"), rig.log.count(b"STP")), (1, 1));

        rig.engine.on_press(6);
        assert!(!rig.engine.is_toggled(6), "second press flips back");
        assert_eq!(rig.log.count(b"BAT"), 2);

        // A different upload for each state: the two pictures differ.
        let uploads: Vec<Vec<u8>> = rig
            .log
            .writes()
            .into_iter()
            .filter(|report| report.get(1..4) != Some(b"CRT"))
            .collect();
        assert_ne!(uploads.first(), uploads.get(uploads.len() / 2));

        rig.engine.on_press(6);
        assert!(rig.engine.is_toggled(6));
        rig.engine.apply("Chat").expect("apply again");
        assert!(
            !rig.engine.is_toggled(6),
            "applying a profile resets the state"
        );
        assert!(
            rig.engine.on_press(5).is_none(),
            "an unassigned key does nothing"
        );
    }

    #[test]
    fn release_chains_come_back_on_key_up() {
        let mut rig = rig("release");
        let mut slot = KeySlot::still(1, &picture(&rig.dir, "a.png", 1));
        slot.press = vec![Action::KeyDown {
            key: "v".into(),
            modifiers: vec![],
        }];
        slot.release = vec![Action::KeyUp {
            key: "v".into(),
            modifiers: vec![],
        }];
        let mut profile = profile_with(vec![slot]);
        profile.name = "Talk".into();
        rig.engine.config.profiles.insert("Talk".into(), profile);
        rig.engine.apply("Talk").expect("apply");
        assert!(rig.engine.on_press(1).is_some());
        assert_eq!(rig.engine.on_release(1).expect("release chain").len(), 1);
        assert!(rig.engine.on_release(2).is_none());
    }

    fn hold(rig: &Rig) {
        let hold = [Action::KeyDown {
            key: "v".into(),
            modifiers: vec![],
        }];
        rig.engine
            .runner()
            .run(&hold, &|_| Ok(()))
            .expect("key down");
        assert_eq!(rig.engine.runner().held().len(), 1);
    }

    #[test]
    fn a_held_key_is_released_on_profile_switch_panel_loss_and_shutdown() {
        let mut rig = rig("held");
        let key_up = |recorder: &Recorder| {
            recorder
                .log()
                .iter()
                .filter(|action| matches!(action, Action::KeyUp { .. }))
                .count()
        };

        hold(&rig);
        rig.engine
            .handle(Request::CreateProfile {
                name: "Other".into(),
            })
            .expect("create");
        rig.engine
            .handle(Request::ApplyProfile {
                name: "Other".into(),
            })
            .expect("switch");
        assert!(rig.engine.runner().held().is_empty());
        assert_eq!(key_up(&rig.recorder), 1, "released by the switch");

        hold(&rig);
        rig.engine.lost();
        assert_eq!(key_up(&rig.recorder), 2, "released when the panel is lost");

        hold(&rig);
        rig.engine.handle(Request::Shutdown).expect("shutdown");
        assert_eq!(key_up(&rig.recorder), 3, "released at shutdown");
        assert!(rig.engine.runner().held().is_empty());
    }

    #[test]
    fn the_boot_logo_is_refused_without_confirm_and_nothing_is_written() {
        let mut rig = rig("logo-refused");
        let path = picture(&rig.dir, "logo.png", 5);
        let error = rig
            .engine
            .handle(Request::SetBootLogo {
                path: path.clone(),
                confirm: false,
            })
            .expect_err("needs confirm");
        assert!(error.contains("confirm"), "{error}");
        assert!(rig.log.writes().is_empty(), "no report reached the panel");

        // A missing file is refused before the panel is touched, even when confirmed.
        let error = rig
            .engine
            .handle(Request::SetBootLogo {
                path: "missing-logo.png".into(),
                confirm: true,
            })
            .expect_err("missing file");
        assert!(error.contains("missing-logo.png"), "{error}");
        assert!(rig.log.writes().is_empty());
    }

    #[test]
    fn a_confirmed_boot_logo_goes_through_the_deck_in_the_probes_order() {
        // The deck here is a recording fake: no hardware is written to.
        let mut rig = rig("logo-sent");
        let path = picture(&rig.dir, "logo.png", 5);
        let expected = bootlogo::prepare(Path::new(&path)).expect("reports");
        rig.engine
            .handle(Request::SetBootLogo {
                path: path.clone(),
                confirm: true,
            })
            .expect("written to the fake");
        let writes = rig.log.writes();
        assert_eq!(&writes[..expected.len()], expected.as_slice());
        assert_eq!(&writes[0][6..9], b"LOG");
        // Then the keys are cleared, because the commit painted over them.
        assert_eq!(&writes[expected.len()][6..9], b"CLE");
        assert_eq!(
            rig.engine.config.boot_background.as_deref(),
            Some(path.as_str())
        );
    }

    #[test]
    fn an_empty_profile_paints_nothing_and_the_state_reports_the_active_one() {
        let rig = rig("empty");
        assert_eq!(rig.engine.state().active.as_deref(), Some("Default"));
        assert!(rig.engine.state().connected);
        assert_eq!(rig.log.count(b"BAT"), 0);
        assert!(rig.engine.problems().is_empty());
    }

    #[test]
    fn auto_switch_applies_a_matching_rule_and_otherwise_keeps_the_profile() {
        let mut rig = rig("auto");
        let mut wow = Profile::empty("Wow");
        wow.rule = Some("Wow.exe".into());
        rig.engine.config.profiles.insert("Wow".into(), wow);

        assert_eq!(rig.engine.auto_switch("notepad.exe"), Ok(None));
        assert_eq!(rig.engine.state().active.as_deref(), Some("Default"));
        assert_eq!(
            rig.engine.auto_switch("WOW.EXE"),
            Ok(Some("Wow".to_owned()))
        );
        assert_eq!(rig.engine.state().active.as_deref(), Some("Wow"));
        assert_eq!(
            rig.engine.auto_switch("wow.exe"),
            Ok(None),
            "already active"
        );
        assert_eq!(rig.engine.auto_switch("explorer.exe"), Ok(None));
        assert_eq!(
            rig.engine.state().active.as_deref(),
            Some("Wow"),
            "no rule matches: it stays"
        );
    }

    fn write_gif(path: &Path) {
        use image::codecs::gif::{GifEncoder, Repeat};
        let mut encoder = GifEncoder::new(std::fs::File::create(path).expect("gif file"));
        encoder.set_repeat(Repeat::Infinite).expect("repeat");
        for shade in [0_u8, 80, 160, 240] {
            let frame = image::RgbaImage::from_pixel(30, 30, image::Rgba([shade, 50, 90, 255]));
            let delay = image::Delay::from_numer_denom_ms(40, 1);
            encoder
                .encode_frame(image::Frame::from_parts(frame, 0, 0, delay))
                .expect("frame");
        }
    }

    #[test]
    fn a_profile_mixing_stills_a_motion_key_and_widgets_plays_all_of_them() {
        let mut rig = rig("mixed-faces");
        let gif = rig.dir.join("spin.gif");
        write_gif(&gif);
        let still = picture(&rig.dir, "a.png", 9);
        let widget = |logical, widget| {
            let mut slot = KeySlot::still(logical, "");
            slot.face = Face::Widget {
                widget,
                text: String::new(),
            };
            slot
        };
        let mut motion = KeySlot::still(3, &gif.to_string_lossy());
        motion.face = Face::Motion {
            fps: 30,
            fit: Fit::Cover,
        };
        let mut profile = profile_with(vec![
            KeySlot::still(0, &still),
            widget(2, streamdock_model::WidgetKind::Clock),
            motion,
            widget(5, streamdock_model::WidgetKind::Date),
            widget(6, streamdock_model::WidgetKind::Text),
        ]);
        profile.name = "Mixed".into();
        rig.engine.config.profiles.insert("Mixed".into(), profile);
        rig.engine.apply("Mixed").expect("apply");
        assert_eq!(rig.engine.scheduler.len(), 3, "motion, clock and date move");
        std::thread::sleep(std::time::Duration::from_millis(500));
        // Still and text are painted at once (2 BATs); the three moving keys upload on top.
        assert!(
            rig.log.count(b"BAT") > 2 + 3,
            "{} uploads",
            rig.log.count(b"BAT")
        );
        assert!(rig.log.count(b"STP") > 5, "the animation committed");
        rig.engine
            .apply("Default")
            .expect("back to an empty profile");
        assert!(
            rig.engine.scheduler.is_empty(),
            "the profile change stops the animation"
        );
        std::thread::sleep(std::time::Duration::from_millis(60));
        let settled = rig.log.count(b"STP");
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert_eq!(rig.log.count(b"STP"), settled);
    }

    #[test]
    fn applying_without_a_deck_still_records_it() {
        let dir = std::env::temp_dir().join(format!("sdd-engine-nodeck-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (stop, _) = channel();
        let mut engine = Engine::new(dir, Config::default(), stop);
        engine
            .handle(Request::CreateProfile {
                name: "Edit".into(),
            })
            .expect("create");
        engine
            .handle(Request::ApplyProfile {
                name: "Edit".into(),
            })
            .expect("apply");
        assert_eq!(engine.state().active.as_deref(), Some("Edit"));
        assert!(!engine.state().connected);
        assert!(engine.handle(Request::Wake).is_err(), "no device to wake");
    }
}
