//! The daemon's state and what each request does to it.

use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use image::DynamicImage;
use streamdock_actions::Action;
use streamdock_core::{StreamDockDevice, MODEL_293SV3};
use streamdock_hid::{ConnectionState, DeckSession};
use streamdock_ipc::{DaemonState, Event, Request, Response, ServerMessage};
use streamdock_model::{config, Config, Profile};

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
    deck: Option<Arc<DeckSession>>,
    firmware: Option<String>,
    /// Which cells currently show something this daemon painted, so switching
    /// to a sparser profile clears the cells it no longer uses.
    painted: Vec<bool>,
    clients: Vec<(u64, Sender<ServerMessage>)>,
    next_client: u64,
    stop: Sender<()>,
}

impl Engine {
    /// An engine over a loaded config. `stop` is signalled by `Shutdown`.
    #[must_use]
    pub fn new(dir: PathBuf, config: Config, stop: Sender<()>) -> Self {
        Self {
            dir,
            config,
            deck: None,
            firmware: None,
            painted: vec![false; MODEL_293SV3.key_count()],
            clients: Vec::new(),
            next_client: 1,
            stop,
        }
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
        self.deck.as_ref().is_some_and(|deck| {
            deck.state()
                .is_ok_and(|state| state == ConnectionState::Connected)
        })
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
    pub fn connected(&mut self, session: Arc<DeckSession>) {
        self.firmware = session
            .with_device(|deck| Ok(deck.firmware_version()))
            .ok()
            .flatten();
        self.deck = Some(session);
        self.painted.fill(false);
        self.repaint_active();
        self.broadcast(&Event::Connection { connected: true });
    }

    /// The session ended for good (its worker stopped).
    pub fn disconnected(&mut self) {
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
        self.broadcast(&Event::Connection { connected: false });
    }

    /// The action chain for a pressed control in the active profile, if any.
    #[must_use]
    pub fn chain_for(&self, logical: usize) -> Option<Vec<Action>> {
        let profile = self.config.profiles.get(self.config.active.as_deref()?)?;
        let slot = profile.keys.iter().find(|slot| slot.logical == logical)?;
        (!slot.actions.is_empty()).then(|| slot.actions.clone())
    }

    fn repaint_active(&mut self) {
        let Some(name) = self.config.active.clone() else {
            return;
        };
        if let Err(message) = self.apply(&name) {
            eprintln!("sdd: could not paint {name:?}: {message}");
        }
    }

    fn save(&self) -> Result<(), String> {
        config::save(&self.dir, &self.config)
            .map_err(|error| format!("cannot save the config: {error}"))
    }

    fn deck(&self) -> Result<&Arc<DeckSession>, String> {
        self.deck
            .as_ref()
            .ok_or_else(|| "no device connected".to_owned())
    }

    fn profile_mut(&mut self, name: &str) -> Result<&mut Profile, String> {
        self.config
            .profiles
            .get_mut(name)
            .ok_or_else(|| format!("no profile named {name:?}"))
    }

    /// Make `name` the active profile and, if a panel is open, paint it.
    fn apply(&mut self, name: &str) -> Result<(), String> {
        let profile = self
            .config
            .profiles
            .get(name)
            .cloned()
            .ok_or_else(|| format!("no profile named {name:?}"))?;
        self.config.active = Some(name.to_owned());
        self.save()?;
        let Some(deck) = self.deck.clone() else {
            return Ok(());
        };
        let count = MODEL_293SV3.key_count();
        let mut images: Vec<Option<DynamicImage>> = (0..count).map(|_| None).collect();
        let mut failed = Vec::new();
        for slot in &profile.keys {
            if slot.logical >= count {
                continue;
            }
            match image::open(&slot.image) {
                Ok(picture) => images[slot.logical] = Some(picture),
                Err(error) => failed.push(format!("key {}: {error}", slot.logical + 1)),
            }
        }
        let frames: Vec<Option<&DynamicImage>> = images.iter().map(Option::as_ref).collect();
        let stale: Vec<usize> = (0..count)
            .filter(|&cell| self.painted[cell] && frames[cell].is_none())
            .collect();
        deck.with_device(|device| {
            device.set_brightness(profile.brightness)?;
            for &cell in &stale {
                device.clear_key(cell)?;
            }
            device.paint_panel(&frames)
        })
        .map_err(|error| error.to_string())?;
        for (cell, frame) in frames.iter().enumerate() {
            self.painted[cell] = frame.is_some();
        }
        if failed.is_empty() {
            Ok(())
        } else {
            Err(failed.join("; "))
        }
    }

    fn paint_key(&mut self, logical: usize, image: Option<&DynamicImage>) -> Result<(), String> {
        let deck = self.deck()?.clone();
        deck.with_device(|device: &StreamDockDevice| match image {
            Some(picture) => device.set_key_image(logical, picture),
            None => device.clear_key(logical),
        })
        .map_err(|error| error.to_string())?;
        self.painted[logical] = image.is_some();
        Ok(())
    }

    fn check_logical(logical: usize) -> Result<(), String> {
        let count = MODEL_293SV3.key_count();
        if logical < count {
            Ok(())
        } else {
            Err(format!(
                "key {logical} does not exist; the panel has {count}"
            ))
        }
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
            Request::ApplyProfile { name } => self.apply(&name)?,
            Request::SetKeyImage {
                profile,
                logical,
                image,
            } => {
                self.set_key_image(&profile, logical, image.as_deref())?;
            }
            Request::SetKeyActions {
                profile,
                logical,
                actions,
            } => {
                self.set_key_actions(&profile, logical, actions)?;
            }
            Request::SetBrightness { percent } => return self.set_brightness(percent),
            Request::Wake => return self.with_deck(StreamDockDevice::wake),
            Request::Sleep => return self.with_deck(StreamDockDevice::sleep),
            Request::Shutdown => {
                // The deck is left exactly as it is: the daemon stopping is not
                // the user asking for the factory logo.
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

    fn set_key_image(
        &mut self,
        profile: &str,
        logical: usize,
        image: Option<&str>,
    ) -> Result<(), String> {
        Self::check_logical(logical)?;
        // Open the picture first: a bad file must not leave a half edit.
        let picture = match image {
            Some(path) => Some(image::open(path).map_err(|error| format!("{path}: {error}"))?),
            None => None,
        };
        let entry = self.profile_mut(profile)?;
        match image {
            Some(path) => entry.set(logical, path),
            None => entry.clear(logical),
        }
        self.save()?;
        if self.config.active.as_deref() == Some(profile) && self.deck.is_some() {
            self.paint_key(logical, picture.as_ref())?;
        }
        Ok(())
    }

    fn set_key_actions(
        &mut self,
        profile: &str,
        logical: usize,
        actions: Vec<Action>,
    ) -> Result<(), String> {
        for (index, action) in actions.iter().enumerate() {
            streamdock_actions::validate(action)
                .map_err(|error| format!("step {}: {error}", index + 1))?;
        }
        let entry = self.profile_mut(profile)?;
        let slot = entry
            .keys
            .iter_mut()
            .find(|slot| slot.logical == logical)
            .ok_or_else(|| {
                format!(
                    "key {} has no image in {profile:?}; give it one first",
                    logical + 1
                )
            })?;
        slot.actions = actions;
        self.save()
    }

    fn set_brightness(&mut self, percent: u8) -> Result<Response, String> {
        let percent = percent.min(100);
        self.deck()?
            .with_device(|device| device.set_brightness(percent))
            .map_err(|error| error.to_string())?;
        if let Some(name) = self.config.active.clone() {
            self.profile_mut(&name)?.brightness = percent;
            self.save()?;
        }
        Ok(Response::Ok)
    }

    fn with_deck(
        &self,
        action: impl FnOnce(&StreamDockDevice) -> streamdock_core::Result<()>,
    ) -> Result<Response, String> {
        self.deck()?
            .with_device(action)
            .map(|()| Response::Ok)
            .map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;

    use image::{Rgb, RgbImage};

    use super::*;

    fn engine(name: &str) -> (Engine, PathBuf) {
        let dir = std::env::temp_dir().join(format!("sdd-engine-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("scratch");
        let (stop, _) = channel();
        (Engine::new(dir.clone(), Config::default(), stop), dir)
    }

    fn jpeg(dir: &std::path::Path, name: &str) -> String {
        let path = dir.join(name);
        RgbImage::from_pixel(8, 8, Rgb([200, 100, 0]))
            .save(&path)
            .expect("write test image");
        path.to_string_lossy().into_owned()
    }

    #[test]
    fn profiles_can_be_created_once_and_the_last_one_is_protected() {
        let (mut engine, _) = engine("profiles");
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
    fn a_key_image_is_validated_before_the_config_changes() {
        let (mut engine, dir) = engine("image");
        let bad = Request::SetKeyImage {
            profile: "Default".into(),
            logical: 1,
            image: Some(dir.join("missing.png").to_string_lossy().into_owned()),
        };
        assert!(engine.handle(bad).is_err());
        assert!(engine.config.profiles["Default"].keys.is_empty());

        let good = Request::SetKeyImage {
            profile: "Default".into(),
            logical: 1,
            image: Some(jpeg(&dir, "a.png")),
        };
        engine.handle(good).expect("set");
        assert_eq!(engine.config.profiles["Default"].keys.len(), 1);
        assert!(config::load(&dir).expect("reload").profiles["Default"]
            .get(1)
            .is_some());
    }

    #[test]
    fn a_key_outside_the_panel_is_refused() {
        let (mut engine, _) = engine("range");
        let error = engine
            .handle(Request::SetKeyImage {
                profile: "Default".into(),
                logical: 99,
                image: None,
            })
            .expect_err("out of range");
        assert!(error.contains("99"));
    }

    #[test]
    fn actions_need_an_image_and_must_be_valid() {
        let (mut engine, dir) = engine("actions");
        let hotkey = Action::Hotkey {
            key: "enter".into(),
            modifiers: vec![],
            repeat: 1,
        };
        let early = Request::SetKeyActions {
            profile: "Default".into(),
            logical: 0,
            actions: vec![hotkey.clone()],
        };
        assert!(engine.handle(early).is_err(), "no image yet");

        engine
            .handle(Request::SetKeyImage {
                profile: "Default".into(),
                logical: 0,
                image: Some(jpeg(&dir, "b.png")),
            })
            .expect("image");
        let bad = Request::SetKeyActions {
            profile: "Default".into(),
            logical: 0,
            actions: vec![Action::Hotkey {
                key: "nonsense".into(),
                modifiers: vec![],
                repeat: 1,
            }],
        };
        assert!(engine.handle(bad).is_err());
        engine
            .handle(Request::SetKeyActions {
                profile: "Default".into(),
                logical: 0,
                actions: vec![hotkey],
            })
            .expect("valid");
        assert!(engine.chain_for(0).is_some());
        assert!(engine.chain_for(5).is_none());
    }

    #[test]
    fn applying_a_profile_without_a_deck_still_records_it() {
        let (mut engine, _) = engine("apply");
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
