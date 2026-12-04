//! The Studio window state: what it mirrors from the daemon, what is being edited, and what
//! every click, key and daemon message does.
//!
//! Nothing here is mock data. The profiles are the daemon's; an edit is applied locally and
//! sent as a \`PutProfile\`, and the daemon's answer (or its failure) is what the screen
//! settles on. Drawing lives in \`draw.rs\`; this file never touches pixels.

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;

use streamdock_core::MODEL_293SV3;
use streamdock_ipc::{DaemonState, Event, Request};
use streamdock_model::settings::UiSettings;
use streamdock_model::{
    Action, AltFace, Config, Face, Fit, IconStyle, KeySlot, MediaKey, Modifier, Policy, Profile,
    WidgetKind,
};
use tiny_skia::Pixmap;

use crate::keys::{self, Chord};
use crate::net::NetMsg;
use crate::{assets, brief, presets};

pub(crate) const TOP: f32 = 48.0;
const STRIP_COLUMN: usize = 5;

/// Preset tones offered next to an icon, as \`#rrggbb\`.
pub(crate) const TONES: [&str; 8] = [
    "#1b1a17", "#e5391f", "#1f4fd8", "#d9c9a3", "#2f6b4f", "#f2eee3", "#8a3ffc", "#e8a317",
];

pub(crate) fn tone_rgb(tone: &str) -> u32 {
    u32::from_str_radix(tone.trim_start_matches('#'), 16).unwrap_or(0x1b1a17)
}

// ---- what the shell must do -----------------------------------------------------

/// What the window shell must do after a click.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WinCmd {
    Drag,
    Minimize,
    ToggleMaximize,
    Close,
}

/// A file the user must pick; the answer comes back as \`Ui::picked\`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PickFor {
    FaceImage,
    FaceMotion,
    BootLogo,
    MyImages,
    AiAnswer,
    Launch,
    WowFolder,
}

/// Work for the window shell, which owns the threads, the clipboard and the files.
#[derive(Debug)]
pub enum Cmd {
    Send(Request),
    Pick(PickFor),
    Clipboard(String),
    ReadClipboard,
    Save(UiSettings),
}

// ---- interaction state ------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Hit {
    Key(usize),
    Profile(usize),
    MoreProfiles,
    NewProfile,
    Step(usize),
    DeleteStep(usize),
    AddStep(usize),
    Chain(usize),
    StateTab(usize),
    AddState,
    RemoveState,
    Diagnostics,
    Library,
    Search,
    Back,
    Theme,
    Settings,
    AutoService,
    AutoWindow,
    CloseBehaviour,
    OpenConfig,
    PaletteItem(usize),
    Scrim,
    Inert,
    FaceMode(usize),
    PickPack(usize),
    PickStyle(usize),
    PickIcon(usize),
    PickMine(usize),
    PickTone(usize),
    IconPage(usize),
    ChooseFile(usize),
    FitMode(usize),
    Fps(usize),
    WidgetKind(usize),
    Field(Target),
    CaptureStep,
    Media(usize),
    WaitDelta(i64),
    SwitchTo(usize),
    Browse,
    RecordMacro,
    ProfileOpt(usize),
    Drag,
    Minimize,
    Maximize,
    Close,
    LibTab(usize),
    LibCategory(usize),
    LibAdd(usize),
    LibImport,
    BackToDeck,
    SheetOption(usize),
    SheetClose,
    CopyBrief,
    ImportAnswer,
    PasteAnswer,
    CopyRepair,
    SheetCreate,
    Brightness(u8),
    Wake,
    Sleep,
    BootLogoChoose,
    ModalConfirm,
    ModalCancel,
    DeleteProfile,
    WowInstall,
    WowSync,
    WowIcons,
    WowPickFolder,
    WowPanel,
    WowToggle,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Target {
    Label,
    Widget,
    Step,
    ProfileName,
    Rule,
    Goal,
    NewName,
    Typed,
}

pub(crate) struct Field {
    pub target: Target,
    pub buf: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Focus {
    Profiles,
    Deck,
    Inspector,
}

#[derive(Clone, Copy)]
pub enum Nav {
    Left,
    Right,
    Up,
    Down,
    Enter,
    Escape,
    Tab,
    Backspace,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum View {
    Deck,
    Library,
}

/// What a captured key combination is for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Capture {
    /// Replace the combination of the chosen step.
    Step,
    /// Append a new step of this kind (0 hotkey, 1 hold).
    New(u8),
    /// Record every combination as a hotkey step until Escape.
    Record,
}

#[derive(Clone, Copy)]
pub(crate) struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    fn contains(self, px: f32, py: f32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }
}

pub(crate) struct Palette {
    pub query: String,
    pub cursor: usize,
}

pub(crate) struct Sheet {
    pub option: usize,
    pub name: String,
    pub goal: String,
    /// Problems found in the last answer pasted back from an AI.
    pub errors: Vec<String>,
}

pub(crate) enum Modal {
    BootLogo {
        path: Option<PathBuf>,
        typed: String,
    },
    DeleteProfile(String),
    Settings,
    /// The WoW Bridge: what the game has saved, and what can be done with it.
    Wow {
        status: crate::wow_sync::Status,
        error: Option<String>,
        busy: bool,
    },
}

pub struct Ui {
    pub w: f32,
    pub h: f32,
    pub time: f32,
    pub maximized: bool,
    pub(crate) dark: bool,
    // The daemon, as last heard.
    pub(crate) online: bool,
    pub(crate) state: Option<DaemonState>,
    pub(crate) config: Config,
    pub(crate) loaded: bool,
    pub(crate) pressed: BTreeSet<usize>,
    pub(crate) last_key: Option<(usize, Option<u64>)>,
    // Selection and editing.
    pub(crate) active: String,
    pub(crate) selected: usize,
    pub(crate) state_idx: usize,
    pub(crate) chain: usize,
    pub(crate) step: Option<usize>,
    pub(crate) face_mode: usize,
    pub(crate) pack: usize,
    pub(crate) style: IconStyle,
    pub(crate) icon_page: usize,
    pub(crate) fit: Fit,
    pub(crate) field: Option<Field>,
    pub(crate) capture: Option<Capture>,
    // Chrome.
    pub(crate) hover: Option<Hit>,
    pub(crate) focus: Focus,
    pub(crate) keyboard: bool,
    pub(crate) palette: Option<Palette>,
    pub(crate) drawer: bool,
    pub(crate) view: View,
    pub(crate) lib_tab: usize,
    pub(crate) lib_cat: usize,
    pub(crate) sheet: Option<Sheet>,
    pub(crate) modal: Option<Modal>,
    pub(crate) toast: Option<String>,
    pub(crate) scroll: f32,
    /// Start-up entries as last read from Windows (refreshed when Settings opens).
    pub(crate) auto_service: bool,
    pub(crate) auto_window: bool,
    /// The X hides the window in the tray instead of quitting.
    pub(crate) close_to_tray: bool,
    /// First-run set-up was done; kept so saving settings does not forget it.
    pub(crate) setup_done: bool,
    /// The WoW bridge: whether the player asked Studio to watch the game, and the last look.
    pub(crate) wow_on: bool,
    pub(crate) wow_status: Option<crate::wow_sync::Status>,
    /// The profile name the integration writes (kept so a renamed one is not overwritten).
    pub(crate) wow_profile: String,
    pub(crate) content_h: f32,
    pub(crate) mine: Vec<PathBuf>,
    pub(crate) thumbs: HashMap<String, Option<Pixmap>>,
    pub(crate) hits: Vec<(Rect, Hit)>,
    pub(crate) cmds: Vec<Cmd>,
    pending: Option<WinCmd>,
}

impl Ui {
    pub fn new(w: f32, h: f32, settings: &UiSettings) -> Self {
        Self {
            w,
            h,
            time: 0.0,
            maximized: settings.maximized,
            dark: settings.dark,
            online: false,
            state: None,
            config: Config::default(),
            loaded: false,
            pressed: BTreeSet::new(),
            last_key: None,
            active: String::new(),
            selected: 0,
            state_idx: 0,
            chain: 0,
            step: None,
            face_mode: 0,
            pack: settings.pack.min(1),
            style: IconStyle::Plain,
            icon_page: 0,
            fit: Fit::Cover,
            field: None,
            capture: None,
            hover: None,
            focus: Focus::Deck,
            keyboard: false,
            palette: None,
            drawer: false,
            view: View::Deck,
            lib_tab: 0,
            lib_cat: 0,
            sheet: None,
            modal: None,
            toast: None,
            scroll: 0.0,
            auto_service: false,
            auto_window: false,
            close_to_tray: settings.close_to_tray,
            setup_done: settings.setup_done,
            wow_on: settings.wow_bridge,
            wow_status: None,
            wow_profile: String::new(),
            content_h: 0.0,
            mine: Vec::new(),
            thumbs: HashMap::new(),
            hits: Vec::new(),
            cmds: Vec::new(),
            pending: None,
        }
    }

    /// Fill the window without a daemon, for the screenshot mode: the config on disk, plus every
    /// built-in preset when `demo` is set.
    #[allow(clippy::too_many_arguments)]
    pub fn offline_snapshot(
        &mut self,
        demo: bool,
        profile: Option<&str>,
        select: usize,
        drawer: bool,
        library: Option<usize>,
        sheet: Option<usize>,
        goal: &str,
        palette: Option<String>,
        maximized: bool,
        time: f32,
    ) {
        self.config = streamdock_model::config::load(&assets::config_dir()).unwrap_or_default();
        if demo {
            self.config.profiles.clear();
            for preset in presets::all() {
                let mut p = preset.profile;
                if presets::prepare(&mut p).is_ok() {
                    self.config.profiles.insert(p.name.clone(), p);
                }
            }
        }
        self.loaded = true;
        self.online = true;
        self.state = Some(DaemonState {
            connected: true,
            firmware: Some("V3.HSV293S.02.009".to_owned()),
            active: None,
            version: env!("CARGO_PKG_VERSION").to_owned(),
        });
        self.active = profile
            .map(str::to_owned)
            .filter(|n| self.config.profiles.contains_key(n))
            .or_else(|| self.config.profiles.keys().next().cloned())
            .unwrap_or_default();
        self.selected = select.min(MODEL_293SV3.key_count() - 1);
        self.reset_editor();
        self.drawer = drawer;
        self.maximized = maximized;
        self.time = time;
        if let Some(tab) = library {
            self.view = View::Library;
            self.lib_tab = tab;
        }
        if let Some(option) = sheet {
            self.sheet = Some(Sheet {
                option,
                name: String::new(),
                goal: goal.to_owned(),
                errors: Vec::new(),
            });
        }
        self.palette = palette.map(|query| Palette { query, cursor: 0 });
    }

    /// The config as the screenshot mode built it (used to install the presets for a real run).
    pub fn config_for_install(&self) -> Config {
        self.config.clone()
    }

    pub fn settings(&self) -> UiSettings {
        UiSettings {
            dark: self.dark,
            width: self.w,
            height: self.h,
            maximized: self.maximized,
            pack: self.pack,
            close_to_tray: self.close_to_tray,
            setup_done: self.setup_done,
            wow_bridge: self.wow_on,
        }
    }

    fn save_settings(&mut self) {
        let settings = self.settings();
        self.cmds.push(Cmd::Save(settings));
    }

    // ---- the WoW bridge ----

    /// Look at the game now and keep what was found for Settings to show.
    pub(crate) fn look_at_wow(&mut self) {
        self.wow_status = Some(crate::wow_sync::status());
    }

    /// The profile the integration would write, without touching anything.
    pub(crate) fn wow_preview(&self) -> Option<Profile> {
        crate::wow_sync::preview(&self.wow_name())
    }

    fn wow_name(&self) -> String {
        if self.wow_profile.is_empty() {
            crate::wow_sync::PROFILE.to_owned()
        } else {
            self.wow_profile.clone()
        }
    }

    /// Build the profile from the addon and send it, choosing a free name if the last one is taken
    /// by a profile that is no longer the integration's.
    pub(crate) fn sync_wow(&mut self) {
        let wanted = self.wow_name();
        let name = if self.config.profiles.contains_key(&wanted) {
            wanted
        } else {
            unique_name(&self.config, &wanted, crate::wow_sync::PROFILE)
        };
        match crate::wow_sync::build(&name) {
            Some(profile) => {
                self.wow_profile.clone_from(&profile.name);
                let keys = profile.keys.len();
                self.commit(profile);
                self.say(format!(
                    "WoW bridge: {keys} key(s) from the game. Press them on the deck."
                ));
            }
            None => self.say("The addon has not saved anything yet. Use it in game, then /reload."),
        }
        self.look_at_wow();
    }

    pub fn take_cmds(&mut self) -> Vec<Cmd> {
        std::mem::take(&mut self.cmds)
    }

    pub(crate) fn send(&mut self, request: Request) {
        self.cmds.push(Cmd::Send(request));
    }

    pub(crate) fn say(&mut self, text: impl Into<String>) {
        self.toast = Some(text.into());
    }

    /// Show a failure in the WoW panel where the action was, so it is not lost as a toast.
    pub(crate) fn set_wow_error(&mut self, message: String) {
        let status = self
            .wow_status
            .clone()
            .unwrap_or_else(crate::wow_sync::status);
        self.modal = Some(Modal::Wow {
            status,
            error: Some(message),
            busy: false,
        });
    }

    // ---- reading the model ----

    pub(crate) fn names(&self) -> Vec<String> {
        self.config.profiles.keys().cloned().collect()
    }

    pub(crate) fn profile(&self) -> Option<&Profile> {
        self.config.profiles.get(&self.active)
    }

    pub(crate) fn slot_at(&self, logical: usize) -> Option<&KeySlot> {
        self.profile()?.slot(logical)
    }

    pub(crate) fn slot(&self) -> Option<&KeySlot> {
        self.slot_at(self.selected)
    }

    /// Whether the second state is the one being looked at (only when the slot has one).
    pub(crate) fn alt_shown(&self) -> bool {
        self.state_idx == 1 && self.slot().is_some_and(|s| s.alt.is_some())
    }

    /// The face, label and file of the chosen key in the state being edited.
    pub(crate) fn current(&self) -> Option<(Face, String, String)> {
        let slot = self.slot()?;
        if self.alt_shown() {
            let alt = slot.alt.as_ref()?;
            Some((alt.face.clone(), alt.label.clone(), alt.image.clone()))
        } else {
            Some((slot.face.clone(), slot.label.clone(), slot.image.clone()))
        }
    }

    pub(crate) fn policy(&self) -> Option<Policy> {
        self.profile().and_then(|p| p.policy)
    }

    /// Whether the window must keep waking up by itself (a moving face on screen).
    pub fn animating(&self) -> bool {
        self.view == View::Deck
            && self
                .profile()
                .is_some_and(|p| p.keys.iter().any(|s| matches!(s.face, Face::Motion { .. })))
    }

    pub(crate) fn thumb(&mut self, path: &str) -> Option<&Pixmap> {
        if path.is_empty() {
            return None;
        }
        self.thumbs
            .entry(path.to_owned())
            .or_insert_with(|| assets::thumbnail(std::path::Path::new(path)))
            .as_ref()
    }

    fn at(&self, x: f32, y: f32) -> Option<Hit> {
        self.hits
            .iter()
            .rev()
            .find(|(r, _)| r.contains(x, y))
            .map(|&(_, h)| h)
    }

    // ---- the daemon ----

    pub fn on_net(&mut self, message: NetMsg) {
        match message {
            NetMsg::Online => self.online = true,
            NetMsg::Offline => {
                self.online = false;
                self.state = None;
            }
            NetMsg::State(state) => {
                if let Some(name) = &state.active {
                    if self.config.profiles.contains_key(name) {
                        self.active.clone_from(name);
                    }
                }
                self.state = Some(state);
            }
            NetMsg::Config(config) => {
                self.config = *config;
                self.loaded = true;
                if !self.config.profiles.contains_key(&self.active) {
                    self.active = self
                        .state
                        .as_ref()
                        .and_then(|s| s.active.clone())
                        .or_else(|| self.config.active.clone())
                        .filter(|n| self.config.profiles.contains_key(n))
                        .or_else(|| self.config.profiles.keys().next().cloned())
                        .unwrap_or_default();
                }
                self.thumbs.clear();
            }
            NetMsg::Event(Event::Key {
                logical,
                pressed,
                held_ms,
                ..
            }) => {
                if let Some(index) = logical {
                    if pressed {
                        self.pressed.insert(index);
                        if self.view == View::Deck
                            && self.field.is_none()
                            && self.capture.is_none()
                            && self.modal.is_none()
                            && self.sheet.is_none()
                        {
                            self.select(index);
                        }
                    } else {
                        self.pressed.remove(&index);
                    }
                    self.last_key = Some((index, held_ms));
                }
            }
            NetMsg::Event(Event::Connection { connected }) => {
                if let Some(state) = &mut self.state {
                    state.connected = connected;
                }
                if !connected {
                    self.pressed.clear();
                }
            }
            NetMsg::Event(Event::ConfigChanged) => {
                self.send(Request::GetConfig);
                self.send(Request::GetState);
            }
            NetMsg::Failed { message, .. } => {
                self.say(message);
                self.send(Request::GetConfig);
            }
            NetMsg::Done { .. } => {}
        }
    }

    /// Send a profile to the daemon, keeping a local copy so the screen does not wait.
    pub(crate) fn commit(&mut self, profile: Profile) {
        let previous = self.active.clone();
        if previous != profile.name {
            self.config.profiles.remove(&previous);
            self.active.clone_from(&profile.name);
        }
        self.config
            .profiles
            .insert(profile.name.clone(), profile.clone());
        self.send(Request::PutProfile {
            profile: Box::new(profile),
            previous: Some(previous),
        });
    }

    /// Change the active profile in place.
    pub(crate) fn edit_profile(&mut self, change: impl FnOnce(&mut Profile)) {
        let Some(mut profile) = self.profile().cloned() else {
            self.say("No profile to edit yet.");
            return;
        };
        change(&mut profile);
        self.commit(profile);
    }

    /// Change the chosen key's slot, which must already exist.
    pub(crate) fn edit_slot(&mut self, change: impl FnOnce(&mut KeySlot)) {
        let logical = self.selected;
        self.edit_profile(|profile| {
            if let Some(mut slot) = profile.slot(logical).cloned() {
                change(&mut slot);
                profile.put(slot);
            }
        });
    }

    fn chain_mut(slot: &mut KeySlot, chain: usize) -> &mut Vec<Action> {
        if chain == 0 {
            &mut slot.press
        } else {
            &mut slot.release
        }
    }

    // ---- faces ----

    /// Make the chosen key show a face. Creates the slot when the key was empty.
    pub(crate) fn set_face(&mut self, face: Face, image: String, label: Option<String>) {
        let logical = self.selected;
        let alt = self.alt_shown();
        self.edit_profile(|profile| {
            let mut slot = profile
                .slot(logical)
                .cloned()
                .unwrap_or_else(|| KeySlot::still(logical, ""));
            if alt {
                if let Some(a) = &mut slot.alt {
                    a.face = face;
                    a.image = image;
                    if let Some(l) = label {
                        a.label = l;
                    }
                }
            } else {
                slot.face = face;
                slot.image = image;
                if let Some(l) = label {
                    slot.label = l;
                }
            }
            profile.put(slot);
        });
        self.thumbs.clear();
    }

    /// Draw and store an icon face, then show it on the key.
    pub(crate) fn set_icon(&mut self, name: &str, style: IconStyle, tone: &str, label: &str) {
        let Some(path) = assets::bake_icon(name, style, tone_rgb(tone), label) else {
            self.say("Could not draw that icon.");
            return;
        };
        let face = Face::Icon {
            name: name.to_owned(),
            style,
            tone: tone.to_owned(),
        };
        self.set_face(
            face,
            path.to_string_lossy().into_owned(),
            Some(label.to_owned()),
        );
    }

    /// Redraw the chosen key's icon after the style, colour, icon or label changed.
    fn redraw_icon(
        &mut self,
        change: impl FnOnce(&mut String, &mut IconStyle, &mut String, &mut String),
    ) {
        let Some((Face::Icon { name, style, tone }, label, _)) = self.current() else {
            return;
        };
        let (mut name, mut style, mut tone, mut label) = (name, style, tone, label);
        change(&mut name, &mut style, &mut tone, &mut label);
        self.style = style;
        self.set_icon(&name, style, &tone, &label);
    }

    pub fn picked(&mut self, purpose: PickFor, files: Vec<PathBuf>) {
        let Some(file) = files.first().cloned() else {
            return;
        };
        match purpose {
            PickFor::FaceImage => match assets::bake_still(&file, self.fit) {
                Ok(path) => {
                    let label = self.current().map(|(_, l, _)| l).unwrap_or_default();
                    self.set_face(
                        Face::Image,
                        path.to_string_lossy().into_owned(),
                        Some(label),
                    );
                }
                Err(e) => self.say(format!("Cannot use that picture: {e}")),
            },
            PickFor::FaceMotion => self.pick_motion(&file),
            PickFor::MyImages => {
                for f in files {
                    match assets::import(&f, "mine") {
                        Ok(p) => {
                            if !self.mine.contains(&p) {
                                self.mine.push(p);
                            }
                        }
                        Err(e) => self.say(format!("Cannot import {}: {e}", f.display())),
                    }
                }
            }
            PickFor::Launch => {
                let value = file.to_string_lossy().into_owned();
                self.set_step_action(|a| {
                    if let Action::Launch { path, .. } = a {
                        *path = value;
                    }
                });
            }
            PickFor::BootLogo => {
                self.modal = Some(Modal::BootLogo {
                    path: Some(file),
                    typed: String::new(),
                })
            }
            PickFor::WowFolder => match crate::wow_sync::use_folder(&file) {
                Ok(()) => {
                    self.look_at_wow();
                    self.say("WoW Forever found. Install the addon, then /reload in game.");
                }
                Err(message) => self.set_wow_error(message),
            },
            PickFor::AiAnswer => match std::fs::read_to_string(&file) {
                Ok(text) => self.import_answer(&text),
                Err(e) => self.say(format!("Cannot read that file: {e}")),
            },
        }
    }

    fn pick_motion(&mut self, file: &std::path::Path) {
        let ext = file
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let stored = if matches!(ext.as_str(), "mp4" | "webm" | "mov" | "mkv" | "avi") {
            assets::video_to_gif(file, 10)
        } else {
            assets::import(file, "motion").map_err(|e| e.to_string())
        };
        match stored {
            Ok(path) => {
                let fps = match &self.current() {
                    Some((Face::Motion { fps, .. }, _, _)) => *fps,
                    _ => 10,
                };
                let label = self.current().map(|(_, l, _)| l).unwrap_or_default();
                let fit = self.fit;
                self.set_face(
                    Face::Motion { fps, fit },
                    path.to_string_lossy().into_owned(),
                    Some(label),
                );
            }
            Err(e) => self.say(e),
        }
    }

    // ---- two states ----

    fn add_state(&mut self) {
        let Some(slot) = self.slot().cloned() else {
            return;
        };
        let alt = AltFace {
            label: slot.label.clone(),
            face: slot.face.clone(),
            image: slot.image.clone(),
        };
        self.edit_slot(|s| s.alt = Some(alt));
        self.state_idx = 1;
    }

    fn remove_state(&mut self) {
        self.edit_slot(|s| s.alt = None);
        self.state_idx = 0;
    }

    // ---- steps ----

    pub(crate) fn chain_actions(&self) -> Vec<Action> {
        self.slot()
            .map(|s| {
                if self.chain == 0 {
                    s.press.clone()
                } else {
                    s.release.clone()
                }
            })
            .unwrap_or_default()
    }

    fn set_step_action(&mut self, change: impl FnOnce(&mut Action)) {
        let (Some(i), chain) = (self.step, self.chain) else {
            return;
        };
        self.edit_slot(|slot| {
            if let Some(a) = Self::chain_mut(slot, chain).get_mut(i) {
                change(a);
            }
        });
    }

    /// One more step of this kind (see \`ADD_KINDS\`) at the end of the chain being edited.
    fn add_step(&mut self, kind: usize) {
        if self.slot().is_none() {
            self.say("Give the key a face first.");
            return;
        }
        if kind == 1 || kind == 6 {
            self.capture = Some(Capture::New(if kind == 6 { 1 } else { 0 }));
            self.say("Press the combination now (Esc cancels).");
            return;
        }
        let action = match kind {
            0 => Action::Launch {
                path: String::new(),
                arguments: Vec::new(),
            },
            2 => Action::TypeText {
                text: String::new(),
            },
            3 => Action::Media {
                key: MediaKey::PlayPause,
            },
            4 => Action::Url {
                url: "https://".into(),
            },
            5 => Action::Wait { millis: 250 },
            _ => Action::SwitchProfile {
                name: self
                    .names()
                    .into_iter()
                    .find(|n| *n != self.active)
                    .unwrap_or_default(),
            },
        };
        self.push_action(action);
    }

    fn push_action(&mut self, action: Action) {
        let chain = self.chain;
        let mut at = 0;
        self.edit_slot(|slot| {
            let list = Self::chain_mut(slot, chain);
            list.push(action);
            at = list.len() - 1;
        });
        self.step = Some(at);
        if let Some(Action::TypeText { .. } | Action::Url { .. }) = self.chain_actions().get(at) {
            let buf = match self.chain_actions().get(at) {
                Some(Action::Url { url }) => url.clone(),
                _ => String::new(),
            };
            self.field = Some(Field {
                target: Target::Step,
                buf,
            });
        }
    }

    fn delete_step(&mut self, i: usize) {
        let chain = self.chain;
        self.edit_slot(|slot| {
            let list = Self::chain_mut(slot, chain);
            if i < list.len() {
                list.remove(i);
            }
        });
        self.step = None;
        self.field = None;
    }

    fn apply_chord(&mut self, chord: Chord, capture: Capture) {
        match capture {
            Capture::Step => {
                let Chord { key, modifiers } = chord;
                self.set_step_action(|a| match a {
                    Action::Hotkey {
                        key: k,
                        modifiers: m,
                        ..
                    }
                    | Action::KeyDown {
                        key: k,
                        modifiers: m,
                    }
                    | Action::KeyUp {
                        key: k,
                        modifiers: m,
                    } => {
                        *k = key;
                        *m = modifiers;
                    }
                    _ => {}
                });
            }
            Capture::New(0) | Capture::Record => {
                self.push_action(Action::Hotkey {
                    key: chord.key,
                    modifiers: chord.modifiers,
                    repeat: 1,
                });
                if capture == Capture::New(0) {
                    self.capture = None;
                } else {
                    self.capture = Some(Capture::Record);
                }
            }
            Capture::New(_) => {
                // Hold: the key goes down when pressed on the deck and up when released.
                let (down, up) = (
                    Action::KeyDown {
                        key: chord.key.clone(),
                        modifiers: chord.modifiers.clone(),
                    },
                    Action::KeyUp {
                        key: chord.key,
                        modifiers: chord.modifiers,
                    },
                );
                self.edit_slot(|slot| {
                    slot.press.push(down);
                    slot.release.push(up);
                });
                self.capture = None;
            }
        }
    }

    /// A key press while capturing. Returns whether it was consumed.
    pub fn capture_key(
        &mut self,
        key: &winit::keyboard::Key,
        mods: winit::keyboard::ModifiersState,
    ) -> bool {
        let Some(capture) = self.capture else {
            return false;
        };
        if matches!(
            key,
            winit::keyboard::Key::Named(winit::keyboard::NamedKey::Escape)
        ) {
            self.capture = None;
            return true;
        }
        if let Some(chord) = keys::chord(key, mods) {
            self.apply_chord(chord, capture);
        }
        true
    }

    // ---- events ----

    pub fn mouse_move(&mut self, x: f32, y: f32) -> bool {
        let hit = self.at(x, y);
        let changed = hit != self.hover;
        self.hover = hit;
        self.keyboard = false;
        changed
    }

    pub fn wheel(&mut self, x: f32, dy: f32) -> bool {
        let inspector = (self.w * 0.30).clamp(340.0, 392.0);
        if self.view != View::Deck || x < self.w - inspector {
            return false;
        }
        let max = (self.content_h - (self.h - TOP - 160.0)).max(0.0);
        let next = (self.scroll - dy).clamp(0.0, max);
        let changed = (next - self.scroll).abs() > f32::EPSILON;
        self.scroll = next;
        changed
    }

    pub fn press(&mut self) -> Option<WinCmd> {
        self.keyboard = false;
        self.commit_field();
        match self.hover {
            Some(hit) => self.activate(hit),
            None => {
                self.palette = None;
            }
        }
        self.pending.take()
    }

    pub(crate) fn select(&mut self, index: usize) {
        if index != self.selected {
            self.selected = index;
            self.reset_editor();
        }
    }

    pub(crate) fn reset_editor(&mut self) {
        self.scroll = 0.0;
        self.state_idx = 0;
        self.chain = 0;
        self.step = None;
        self.field = None;
        self.capture = None;
        self.face_mode = match self.slot().map(|s| &s.face) {
            Some(Face::Motion { .. }) => 2,
            Some(Face::Widget { .. }) => 3,
            Some(Face::Image) => 1,
            _ => 0,
        };
        let icon = match self.slot().map(|s| s.face.clone()) {
            Some(Face::Icon { name, style, .. }) => Some((name, style)),
            _ => None,
        };
        if let Some((name, style)) = icon {
            self.pack = usize::from(name.starts_with("game/"));
            self.style = style;
        }
    }

    pub(crate) fn apply_profile(&mut self, name: &str) {
        self.active = name.to_owned();
        self.send(Request::ApplyProfile {
            name: name.to_owned(),
        });
        self.reset_editor();
        self.view = View::Deck;
    }

    fn activate(&mut self, hit: Hit) {
        self.toast = None;
        match hit {
            Hit::Drag => self.pending = Some(WinCmd::Drag),
            Hit::Minimize => self.pending = Some(WinCmd::Minimize),
            Hit::Maximize => self.pending = Some(WinCmd::ToggleMaximize),
            Hit::Close => self.pending = Some(WinCmd::Close),
            Hit::Key(i) => {
                self.focus = Focus::Deck;
                self.select(i);
            }
            Hit::Profile(i) => {
                let names = self.names();
                if let Some(n) = names.get(i) {
                    self.focus = Focus::Profiles;
                    self.apply_profile(&n.clone());
                }
            }
            Hit::MoreProfiles => {
                self.palette = Some(Palette {
                    query: "switch".into(),
                    cursor: 0,
                })
            }
            Hit::NewProfile => {
                self.sheet = Some(Sheet {
                    option: 2,
                    name: String::new(),
                    goal: String::new(),
                    errors: Vec::new(),
                })
            }
            Hit::Step(i) => {
                self.step = Some(i);
                self.field = None;
                self.capture = None;
                if let Some(a) = self.chain_actions().get(i) {
                    let buf = match a {
                        Action::TypeText { text } => Some(text.clone()),
                        Action::Url { url } => Some(url.clone()),
                        Action::Launch { path, .. } => Some(path.clone()),
                        _ => None,
                    };
                    if let Some(buf) = buf {
                        self.field = Some(Field {
                            target: Target::Step,
                            buf,
                        });
                    }
                }
            }
            Hit::DeleteStep(i) => self.delete_step(i),
            Hit::AddStep(k) => self.add_step(k),
            Hit::Chain(i) => {
                self.chain = i;
                self.step = None;
                self.field = None;
            }
            Hit::StateTab(i) => {
                self.state_idx = i;
                self.face_mode = match self.current().map(|c| c.0) {
                    Some(Face::Motion { .. }) => 2,
                    Some(Face::Widget { .. }) => 3,
                    Some(Face::Image) => 1,
                    _ => 0,
                };
            }
            Hit::AddState => self.add_state(),
            Hit::RemoveState => self.remove_state(),
            Hit::Diagnostics => {
                self.drawer = !self.drawer;
                self.view = View::Deck;
            }
            Hit::Library => {
                self.view = if self.view == View::Library {
                    View::Deck
                } else {
                    View::Library
                }
            }
            Hit::BackToDeck => self.view = View::Deck,
            Hit::Back => self.drawer = false,
            Hit::Search => {
                self.palette = Some(Palette {
                    query: String::new(),
                    cursor: 0,
                })
            }
            Hit::Settings => {
                self.auto_service = crate::autostart::enabled(crate::autostart::Entry::Service);
                self.auto_window = crate::autostart::enabled(crate::autostart::Entry::Window);
                self.look_at_wow();
                self.modal = Some(Modal::Settings);
            }
            Hit::WowPanel => {
                self.look_at_wow();
                let status = self
                    .wow_status
                    .clone()
                    .unwrap_or_else(crate::wow_sync::status);
                self.modal = Some(Modal::Wow {
                    status,
                    error: None,
                    busy: false,
                });
            }
            Hit::WowToggle => {
                self.wow_on = !self.wow_on;
                self.save_settings();
                if self.wow_on {
                    self.say("WoW bridge on. The addon's file is read when you press Sync; its icons are downloaded from the CDN.");
                }
            }
            Hit::AutoService => {
                let want = !self.auto_service;
                match crate::autostart::set(crate::autostart::Entry::Service, want) {
                    Ok(()) => self.auto_service = want,
                    Err(message) => self.toast = Some(message),
                }
            }
            Hit::AutoWindow => {
                let want = !self.auto_window;
                match crate::autostart::set(crate::autostart::Entry::Window, want) {
                    Ok(()) => self.auto_window = want,
                    Err(message) => self.toast = Some(message),
                }
            }
            Hit::CloseBehaviour => {
                self.close_to_tray = !self.close_to_tray;
                self.save_settings();
            }
            Hit::WowPickFolder => {
                self.cmds.push(Cmd::Pick(PickFor::WowFolder));
            }
            Hit::WowInstall => match crate::wow_sync::install_addon() {
                Ok(message) => {
                    self.look_at_wow();
                    self.modal = Some(Modal::Wow {
                        status: self
                            .wow_status
                            .clone()
                            .unwrap_or_else(crate::wow_sync::status),
                        error: None,
                        busy: false,
                    });
                    self.say(message);
                }
                Err(message) => self.set_wow_error(message),
            },
            Hit::WowSync => {
                self.sync_wow();
                if let Some(status) = self.wow_status.clone() {
                    self.modal = Some(Modal::Wow {
                        status,
                        error: None,
                        busy: false,
                    });
                }
            }
            Hit::WowIcons => {
                self.say("Fetching the game icons from the CDN, one download per icon...");
                let (fetched, failure) = crate::wow_sync::fetch_icons();
                match failure {
                    Some(message) => {
                        self.set_wow_error(format!("Some icons could not be downloaded: {message}"))
                    }
                    None => {
                        self.say(format!("{fetched} icon(s) downloaded. Sync to use them."));
                        if let Some(status) = self.wow_status.clone() {
                            self.modal = Some(Modal::Wow {
                                status,
                                error: None,
                                busy: false,
                            });
                        }
                    }
                }
            }
            Hit::OpenConfig => {
                let _ = std::process::Command::new("explorer")
                    .arg(crate::assets::config_dir())
                    .spawn();
            }
            Hit::Theme => {
                self.dark = !self.dark;
                self.save_settings();
            }
            Hit::PaletteItem(i) => self.palette_run(i),
            Hit::Scrim => self.palette = None,
            Hit::Inert => {}
            Hit::FaceMode(i) => self.face_mode = i,
            Hit::PickPack(i) => {
                self.pack = i;
                self.icon_page = 0;
                self.save_settings();
            }
            Hit::PickStyle(i) => {
                self.style = [IconStyle::Plain, IconStyle::Arcane, IconStyle::Tactical][i.min(2)];
                if matches!(self.current(), Some((Face::Icon { .. }, _, _))) {
                    let style = self.style;
                    self.redraw_icon(|_, s, _, _| *s = style);
                }
            }
            Hit::PickIcon(i) => {
                let list = icon_list(self.pack);
                let index = self.icon_page * ICONS_PER_PAGE + i;
                if let Some(name) = list.get(index) {
                    let (tone, label) = match self.current() {
                        Some((Face::Icon { tone, .. }, label, _)) => (tone, label),
                        Some((_, label, _)) => (TONES[2].to_owned(), label),
                        None => (TONES[2].to_owned(), pretty_name(name)),
                    };
                    let label = if label.is_empty() {
                        pretty_name(name)
                    } else {
                        label
                    };
                    let style = self.style;
                    self.set_icon(name, style, &tone, &label);
                }
            }
            Hit::PickMine(i) => {
                if let Some(path) = self.mine.get(i).cloned() {
                    self.picked(PickFor::FaceImage, vec![path]);
                }
            }
            Hit::PickTone(i) => {
                let tone = TONES[i.min(7)].to_owned();
                if matches!(self.current(), Some((Face::Icon { .. }, _, _))) {
                    self.redraw_icon(|_, _, t, _| *t = tone);
                }
            }
            Hit::IconPage(delta) => {
                let pages = icon_list(self.pack).len().div_ceil(ICONS_PER_PAGE).max(1);
                self.icon_page = if delta == 0 {
                    (self.icon_page + pages - 1) % pages
                } else {
                    (self.icon_page + 1) % pages
                };
            }
            Hit::ChooseFile(0) => self.cmds.push(Cmd::Pick(PickFor::FaceImage)),
            Hit::ChooseFile(_) => self.cmds.push(Cmd::Pick(PickFor::FaceMotion)),
            Hit::FitMode(i) => {
                self.fit = [Fit::Cover, Fit::Contain, Fit::Stretch][i.min(2)];
                if let Some((Face::Motion { fps, .. }, _, _)) = self.current() {
                    let fit = self.fit;
                    let image = self.current().map(|c| c.2).unwrap_or_default();
                    self.set_face(Face::Motion { fps, fit }, image, None);
                }
            }
            Hit::Fps(i) => {
                let fps = [5, 10, 15, 30][i.min(3)];
                if let Some((Face::Motion { fit, .. }, _, image)) = self.current() {
                    self.set_face(Face::Motion { fps, fit }, image, None);
                }
            }
            Hit::WidgetKind(i) => {
                let widget = [WidgetKind::Clock, WidgetKind::Date, WidgetKind::Text][i.min(2)];
                let text = match self.current() {
                    Some((Face::Widget { text, .. }, _, _)) => text,
                    _ => String::new(),
                };
                let label = self.current().map(|c| c.1).unwrap_or_default();
                self.set_face(Face::Widget { widget, text }, String::new(), Some(label));
            }
            Hit::Field(target) => {
                let buf = match (target, self.current()) {
                    (Target::Label, Some((_, label, _))) => label,
                    (Target::Widget, Some((Face::Widget { text, .. }, _, _))) => text,
                    (Target::ProfileName, _) => self.active.clone(),
                    (Target::Rule, _) => self
                        .profile()
                        .and_then(|p| p.rule.clone())
                        .unwrap_or_default(),
                    (Target::Goal, _) => self
                        .sheet
                        .as_ref()
                        .map(|s| s.goal.clone())
                        .unwrap_or_default(),
                    (Target::NewName, _) => self
                        .sheet
                        .as_ref()
                        .map(|s| s.name.clone())
                        .unwrap_or_default(),
                    (Target::Typed, _) => match &self.modal {
                        Some(Modal::BootLogo { typed, .. }) => typed.clone(),
                        _ => String::new(),
                    },
                    _ => String::new(),
                };
                self.field = Some(Field { target, buf });
            }
            Hit::CaptureStep => {
                self.capture = Some(Capture::Step);
                self.say("Press the combination now (Esc cancels).");
            }
            Hit::Media(i) => {
                const KEYS: [MediaKey; 7] = [
                    MediaKey::PlayPause,
                    MediaKey::Next,
                    MediaKey::Previous,
                    MediaKey::Stop,
                    MediaKey::Mute,
                    MediaKey::VolumeUp,
                    MediaKey::VolumeDown,
                ];
                let key = KEYS[i.min(6)];
                self.set_step_action(|a| {
                    if let Action::Media { key: k } = a {
                        *k = key;
                    }
                });
            }
            Hit::WaitDelta(d) => self.set_step_action(|a| {
                if let Action::Wait { millis } = a {
                    *millis = millis.saturating_add_signed(d).clamp(10, 60_000);
                }
            }),
            Hit::SwitchTo(i) => {
                let names = self.names();
                if let Some(name) = names.get(i).cloned() {
                    self.set_step_action(|a| {
                        if let Action::SwitchProfile { name: n } = a {
                            *n = name;
                        }
                    });
                }
            }
            Hit::Browse => self.cmds.push(Cmd::Pick(PickFor::Launch)),
            Hit::RecordMacro => {
                if self.capture == Some(Capture::Record) {
                    self.capture = None;
                } else if self.slot().is_some() {
                    self.capture = Some(Capture::Record);
                    self.say("Recording: press the combinations in order. Esc stops.");
                } else {
                    self.say("Give the key a face first.");
                }
            }
            Hit::ProfileOpt(i) => self.profile_option(i),
            Hit::LibTab(i) => self.lib_tab = i,
            Hit::LibCategory(i) => self.lib_cat = i,
            Hit::LibAdd(i) => self.add_preset(i),
            Hit::LibImport => self.cmds.push(Cmd::Pick(PickFor::MyImages)),
            Hit::SheetOption(i) => {
                if let Some(s) = &mut self.sheet {
                    s.option = i;
                }
            }
            Hit::SheetClose => self.sheet = None,
            Hit::CopyBrief => {
                let goal = self
                    .sheet
                    .as_ref()
                    .map(|s| s.goal.clone())
                    .unwrap_or_default();
                self.cmds.push(Cmd::Clipboard(brief::brief(&goal)));
                self.say("Brief copied. Paste it into your AI chat.");
            }
            Hit::ImportAnswer => self.cmds.push(Cmd::Pick(PickFor::AiAnswer)),
            Hit::PasteAnswer => self.cmds.push(Cmd::ReadClipboard),
            Hit::CopyRepair => {
                let errors = self
                    .sheet
                    .as_ref()
                    .map(|s| s.errors.clone())
                    .unwrap_or_default();
                self.cmds.push(Cmd::Clipboard(brief::repair(&errors)));
                self.say("Fix request copied. Paste it back into the same AI chat.");
            }
            Hit::SheetCreate => self.sheet_create(),
            Hit::Brightness(percent) => self.send(Request::SetBrightness { percent }),
            Hit::Wake => self.send(Request::Wake),
            Hit::Sleep => self.send(Request::Sleep),
            Hit::BootLogoChoose => self.cmds.push(Cmd::Pick(PickFor::BootLogo)),
            Hit::ModalConfirm => self.modal_confirm(),
            Hit::ModalCancel => self.modal = None,
            Hit::DeleteProfile => {
                if self.config.profiles.len() > 1 {
                    self.modal = Some(Modal::DeleteProfile(self.active.clone()));
                } else {
                    self.say("The last profile cannot be deleted.");
                }
            }
        }
    }

    fn profile_option(&mut self, i: usize) {
        if i == 0 {
            self.edit_profile(|p| {
                p.policy = if p.policy.is_some() {
                    None
                } else {
                    Some(Policy::OneInputPerPress)
                }
            });
        }
    }

    fn modal_confirm(&mut self) {
        match self.modal.take() {
            Some(Modal::BootLogo {
                path: Some(path),
                typed,
            }) if typed == "REPLACE" => {
                self.send(Request::SetBootLogo {
                    path: path.to_string_lossy().into_owned(),
                    confirm: true,
                });
                self.say("Sending the boot logo. Do not unplug the deck.");
            }
            Some(Modal::DeleteProfile(name)) => self.send(Request::DeleteProfile { name }),
            other => self.modal = other,
        }
    }

    fn sheet_create(&mut self) {
        let Some(sheet) = self.sheet.take() else {
            return;
        };
        match sheet.option {
            0 => {
                let name = unique_name(&self.config, sheet.name.trim(), "New profile");
                self.send(Request::CreateProfile { name: name.clone() });
                self.apply_profile(&name);
            }
            1 => {
                self.view = View::Library;
                self.lib_tab = 0;
            }
            _ => {}
        }
    }

    /// Add a built-in preset as a new profile and show it on the deck.
    fn add_preset(&mut self, i: usize) {
        let Some(preset) = presets::all().into_iter().nth(i) else {
            return;
        };
        let mut profile = preset.profile;
        profile.name = unique_name(&self.config, &profile.name, "Profile");
        match presets::prepare(&mut profile) {
            Ok(()) => {
                let name = profile.name.clone();
                self.config.profiles.insert(name.clone(), profile.clone());
                self.send(Request::PutProfile {
                    profile: Box::new(profile),
                    previous: None,
                });
                self.apply_profile(&name);
                self.say(format!("Added {name}."));
            }
            Err(e) => self.say(e),
        }
    }

    /// A profile written by an AI (or by hand): check it, draw its icons, hand it to the daemon.
    pub fn import_answer(&mut self, text: &str) {
        match brief::parse(text) {
            Ok(mut profile) => {
                profile.name = unique_name(&self.config, &profile.name, "Imported profile");
                match presets::prepare(&mut profile) {
                    Ok(()) => {
                        let name = profile.name.clone();
                        self.config.profiles.insert(name.clone(), profile.clone());
                        self.send(Request::PutProfile {
                            profile: Box::new(profile),
                            previous: None,
                        });
                        self.sheet = None;
                        self.apply_profile(&name);
                        self.say(format!("Imported {name}."));
                    }
                    Err(e) => self.show_errors(vec![e]),
                }
            }
            Err(errors) => self.show_errors(errors),
        }
    }

    fn show_errors(&mut self, errors: Vec<String>) {
        if let Some(sheet) = &mut self.sheet {
            sheet.errors = errors;
        } else {
            self.say(errors.first().cloned().unwrap_or_default());
        }
    }

    // ---- text fields ----

    pub fn text(&mut self, ch: char) -> bool {
        if ch.is_control() {
            return false;
        }
        if let Some(p) = &mut self.palette {
            p.query.push(ch);
            p.cursor = 0;
            return true;
        }
        if let Some(f) = &mut self.field {
            if f.buf.chars().count() < 300 {
                f.buf.push(ch);
            }
            self.live_field();
            return true;
        }
        if self.sheet.as_ref().is_some_and(|s| s.option == 2) {
            self.field = Some(Field {
                target: Target::Goal,
                buf: self
                    .sheet
                    .as_ref()
                    .map(|s| s.goal.clone())
                    .unwrap_or_default(),
            });
            return self.text(ch);
        }
        false
    }

    /// Fields that show their effect while typing (the brief, the profile and key names stay local until Enter).
    fn live_field(&mut self) {
        if let Some(Field {
            target: Target::Goal,
            buf,
        }) = &self.field
        {
            let buf = buf.clone();
            if let Some(s) = &mut self.sheet {
                s.goal = buf;
            }
        }
        if let Some(Field {
            target: Target::NewName,
            buf,
        }) = &self.field
        {
            let buf = buf.clone();
            if let Some(s) = &mut self.sheet {
                s.name = buf;
            }
        }
        if let Some(Field {
            target: Target::Typed,
            buf,
        }) = &self.field
        {
            let buf = buf.clone();
            if let Some(Modal::BootLogo { typed, .. }) = &mut self.modal {
                *typed = buf;
            }
        }
    }

    pub(crate) fn commit_field(&mut self) {
        let Some(Field { target, buf }) = self.field.take() else {
            return;
        };
        match target {
            Target::Label => {
                if let Some((Face::Icon { name, style, tone }, _, _)) = self.current() {
                    self.set_icon(&name, style, &tone, &buf);
                } else {
                    self.edit_slot(|s| s.label = buf);
                }
            }
            Target::Widget => {
                if let Some((Face::Widget { widget, .. }, label, _)) = self.current() {
                    self.set_face(
                        Face::Widget { widget, text: buf },
                        String::new(),
                        Some(label),
                    );
                }
            }
            Target::Step => self.set_step_action(|a| match a {
                Action::TypeText { text } => *text = buf,
                Action::Url { url } => *url = buf,
                Action::Launch { path, .. } => *path = buf,
                _ => {}
            }),
            Target::ProfileName => {
                let name = buf.trim().to_owned();
                if !name.is_empty()
                    && name != self.active
                    && !self.config.profiles.contains_key(&name)
                {
                    self.edit_profile(|p| p.name = name);
                }
            }
            Target::Rule => {
                let rule = buf.trim().to_owned();
                self.edit_profile(|p| p.rule = if rule.is_empty() { None } else { Some(rule) });
            }
            Target::Goal | Target::NewName | Target::Typed => {
                self.field = Some(Field { target, buf });
                self.live_field();
                self.field = None;
            }
        }
    }

    pub fn toggle_palette(&mut self) {
        self.palette = if self.palette.is_some() {
            None
        } else {
            Some(Palette {
                query: String::new(),
                cursor: 0,
            })
        };
    }

    pub fn toggle_drawer(&mut self) {
        if !self.typing() {
            self.drawer = !self.drawer;
            self.view = View::Deck;
        }
    }

    pub fn toggle_theme(&mut self) {
        if !self.typing() {
            self.dark = !self.dark;
            self.save_settings();
        }
    }

    /// Whether letters go into a text field rather than being shortcuts.
    pub fn typing(&self) -> bool {
        self.palette.is_some()
            || self.field.is_some()
            || self.capture.is_some()
            || self.sheet.is_some()
            || self.modal.is_some()
    }

    pub fn nav(&mut self, key: Nav) -> bool {
        self.keyboard = true;
        self.toast = None;
        if self.palette.is_some() {
            return self.palette_nav(key);
        }
        if self.field.is_some() {
            return match key {
                Nav::Enter | Nav::Tab => {
                    self.commit_field();
                    true
                }
                Nav::Escape => {
                    self.field = None;
                    true
                }
                Nav::Backspace => {
                    if let Some(f) = &mut self.field {
                        f.buf.pop();
                    }
                    self.live_field();
                    true
                }
                _ => false,
            };
        }
        if self.modal.is_some() {
            if matches!(key, Nav::Escape) {
                self.modal = None;
                return true;
            }
            return false;
        }
        if self.sheet.is_some() {
            return match key {
                Nav::Escape => {
                    self.sheet = None;
                    true
                }
                Nav::Left | Nav::Right => {
                    if let Some(s) = &mut self.sheet {
                        s.option = if matches!(key, Nav::Left) {
                            s.option.saturating_sub(1)
                        } else {
                            (s.option + 1).min(2)
                        };
                    }
                    true
                }
                _ => false,
            };
        }
        if self.view == View::Library {
            return matches!(key, Nav::Escape) && {
                self.view = View::Deck;
                true
            };
        }
        match key {
            Nav::Tab => {
                self.focus = match self.focus {
                    Focus::Profiles => Focus::Deck,
                    Focus::Deck => Focus::Inspector,
                    Focus::Inspector => Focus::Profiles,
                };
                true
            }
            Nav::Escape => {
                let was = self.drawer || self.step.is_some();
                self.drawer = false;
                self.step = None;
                was
            }
            _ => match self.focus {
                Focus::Deck => self.move_selection(key),
                Focus::Profiles => {
                    let names = self.names();
                    let n = names.len();
                    if n == 0 {
                        return false;
                    }
                    let now = names.iter().position(|x| *x == self.active).unwrap_or(0);
                    let next = match key {
                        Nav::Left | Nav::Up => (now + n - 1) % n,
                        Nav::Right | Nav::Down => (now + 1) % n,
                        _ => return false,
                    };
                    self.apply_profile(&names[next].clone());
                    true
                }
                Focus::Inspector => {
                    let n = self.chain_actions().len();
                    if n == 0 {
                        return false;
                    }
                    match key {
                        Nav::Up => {
                            self.step = Some(self.step.map_or(n - 1, |s| s.saturating_sub(1)))
                        }
                        Nav::Down => self.step = Some(self.step.map_or(0, |s| (s + 1).min(n - 1))),
                        Nav::Backspace => {
                            if let Some(s) = self.step {
                                self.delete_step(s);
                            }
                        }
                        _ => return false,
                    }
                    true
                }
            },
        }
    }

    fn move_selection(&mut self, key: Nav) -> bool {
        let Some(cell) = MODEL_293SV3.cell(self.selected) else {
            return false;
        };
        let (mut row, mut col) = (cell.position.row as i32, cell.position.column as i32);
        match key {
            Nav::Left => col -= 1,
            Nav::Right => col += 1,
            Nav::Up => row -= 1,
            Nav::Down => row += 1,
            _ => return false,
        }
        if !(0..=2).contains(&row) || !(0..=STRIP_COLUMN as i32).contains(&col) {
            return false;
        }
        if let Some(c) = MODEL_293SV3
            .cells()
            .find(|c| c.position.row as i32 == row && c.position.column as i32 == col)
        {
            self.select(c.logical);
            return true;
        }
        false
    }

    // ---- palette ----

    fn commands(&self) -> Vec<(String, String, Command)> {
        let mut out = Vec::new();
        for (i, name) in self.names().iter().enumerate() {
            let rule = self.config.profiles.get(name).and_then(|p| p.rule.clone());
            out.push((
                format!("Switch to {name}"),
                rule.map_or("manual".to_owned(), |r| format!("auto: {r}")),
                Command::Profile(i),
            ));
        }
        out.push((
            "New profile".into(),
            "blank, preset or with an AI".into(),
            Command::NewProfile,
        ));
        out.push((
            "Open library".into(),
            "presets and icons".into(),
            Command::Library,
        ));
        for i in 0..MODEL_293SV3.key_count() {
            if let Some(c) = MODEL_293SV3.cell(i) {
                let name = self.slot_at(i).map_or("empty", |s| {
                    if s.label.is_empty() {
                        "key"
                    } else {
                        s.label.as_str()
                    }
                });
                out.push((
                    format!("Select key {}", i + 1),
                    format!(
                        "{name}  row {} col {}",
                        c.position.row + 1,
                        c.position.column + 1
                    ),
                    Command::Key(i),
                ));
            }
        }
        out.push(("Open diagnostics".into(), "D".into(), Command::Diagnostics));
        out.push(("Switch paper / night".into(), "T".into(), Command::Theme));
        for b in [25u8, 50, 75, 100] {
            out.push((
                format!("Brightness {b}%"),
                "deck".into(),
                Command::Brightness(b),
            ));
        }
        out.push(("Wake deck".into(), "deck".into(), Command::Wake));
        out.push(("Sleep deck".into(), "deck".into(), Command::Sleep));
        out
    }

    pub(crate) fn matches(&self) -> Vec<(String, String, usize)> {
        let q = self
            .palette
            .as_ref()
            .map(|p| p.query.to_lowercase())
            .unwrap_or_default();
        let terms: Vec<&str> = q.split_whitespace().collect();
        self.commands()
            .into_iter()
            .enumerate()
            .filter(|(_, (l, h, _))| {
                let hay = format!("{} {}", l.to_lowercase(), h.to_lowercase());
                terms.iter().all(|t| hay.contains(t))
            })
            .take(8)
            .map(|(i, (l, h, _))| (l, h, i))
            .collect()
    }

    fn palette_nav(&mut self, key: Nav) -> bool {
        let n = self.matches().len();
        let Some(p) = &mut self.palette else {
            return false;
        };
        match key {
            Nav::Escape => self.palette = None,
            Nav::Down => p.cursor = if n == 0 { 0 } else { (p.cursor + 1) % n },
            Nav::Up => p.cursor = if n == 0 { 0 } else { (p.cursor + n - 1) % n },
            Nav::Backspace => {
                p.query.pop();
                p.cursor = 0;
            }
            Nav::Enter => {
                let c = p.cursor;
                self.palette_run(c);
            }
            _ => return false,
        }
        true
    }

    fn palette_run(&mut self, index: usize) {
        let found = self.matches().get(index).map(|m| m.2);
        self.palette = None;
        let Some(command) = found
            .and_then(|i| self.commands().into_iter().nth(i))
            .map(|c| c.2)
        else {
            return;
        };
        match command {
            Command::Profile(i) => {
                if let Some(n) = self.names().get(i).cloned() {
                    self.apply_profile(&n);
                }
            }
            Command::Key(i) => {
                self.focus = Focus::Deck;
                self.view = View::Deck;
                self.select(i);
            }
            Command::Diagnostics => {
                self.drawer = true;
                self.view = View::Deck;
            }
            Command::Theme => {
                self.dark = !self.dark;
                self.save_settings();
            }
            Command::Library => self.view = View::Library,
            Command::NewProfile => {
                self.sheet = Some(Sheet {
                    option: 2,
                    name: String::new(),
                    goal: String::new(),
                    errors: Vec::new(),
                })
            }
            Command::Brightness(b) => self.send(Request::SetBrightness { percent: b }),
            Command::Wake => self.send(Request::Wake),
            Command::Sleep => self.send(Request::Sleep),
        }
    }
}

#[derive(Clone)]
enum Command {
    Profile(usize),
    Key(usize),
    Diagnostics,
    Theme,
    Library,
    NewProfile,
    Brightness(u8),
    Wake,
    Sleep,
}

pub(crate) const ICONS_PER_PAGE: usize = 18;

/// The icon names of a pack: 0 Lucide, 1 game icons.
pub(crate) fn icon_list(pack: usize) -> Vec<&'static str> {
    crate::icons::NAMES
        .iter()
        .copied()
        .filter(|n| n.starts_with("game/") == (pack == 1))
        .collect()
}

pub(crate) fn pretty_name(name: &str) -> String {
    let base = name.rsplit('/').next().unwrap_or(name).replace('-', " ");
    let mut c = base.chars();
    let word: String = match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    };
    word.chars().take(10).collect()
}

pub(crate) fn unique_name(config: &Config, wanted: &str, fallback: &str) -> String {
    let base = if wanted.trim().is_empty() {
        fallback.to_owned()
    } else {
        wanted.trim().to_owned()
    };
    if !config.profiles.contains_key(&base) {
        return base;
    }
    (2..)
        .map(|n| format!("{base} {n}"))
        .find(|n| !config.profiles.contains_key(n))
        .unwrap_or(base)
}

/// Helper kept for the drawing code: the modifiers of an action as text.
/// A server timestamp as a short date, or "never" when it was not recorded.
pub(crate) fn when(stamp: u64) -> String {
    if stamp == 0 {
        return "never".to_owned();
    }
    let days = stamp / 86_400;
    let (year, month, day) = civil_from_days(days as i64);
    format!("{day:02}/{month:02}/{year}")
}

/// Days since 1970-01-01 to a Gregorian date, without pulling in a date library.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m as u32, d as u32)
}

pub(crate) fn mods_label(modifiers: &[Modifier]) -> String {
    modifiers
        .iter()
        .map(|m| match m {
            Modifier::Control => "Ctrl",
            Modifier::Shift => "Shift",
            Modifier::Alt => "Alt",
            Modifier::Meta => "Win",
        })
        .collect::<Vec<_>>()
        .join(" + ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gfx::{Canvas, Fonts};
    use std::sync::Once;
    use winit::keyboard::{Key, ModifiersState};

    static INIT: Once = Once::new();

    /// Every test works in its own scratch config directory, never the user's.
    fn scratch() {
        INIT.call_once(|| {
            let dir = std::env::temp_dir().join(format!("studio-ui-tests-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::env::set_var("STREAMDOCK_CONFIG_DIR", dir);
        });
    }

    fn demo(profile: &str) -> Ui {
        scratch();
        let mut ui = Ui::new(1360.0, 860.0, &UiSettings::default());
        ui.offline_snapshot(
            true,
            Some(profile),
            0,
            false,
            None,
            None,
            "",
            None,
            false,
            0.0,
        );
        ui.take_cmds();
        ui
    }

    fn render(ui: &mut Ui) {
        let mut fonts = Fonts::load().expect("embedded fonts");
        let mut canvas = Canvas::new(1360, 860, 1.0, &mut fonts).expect("canvas");
        ui.render(&mut canvas);
    }

    /// Render, scrolling the inspector down until the control is visible; true if it ever is.
    fn reveal(ui: &mut Ui, hit: Hit) -> bool {
        ui.scroll = 0.0;
        for _ in 0..30 {
            render(ui);
            if ui.hits.iter().any(|(_, h)| *h == hit) {
                return true;
            }
            let before = ui.scroll;
            ui.scroll += 150.0;
            render(ui);
            ui.scroll = ui.scroll.min((ui.content_h - 200.0).max(0.0));
            if (ui.scroll - before).abs() < f32::EPSILON {
                break;
            }
        }
        render(ui);
        ui.hits.iter().any(|(_, h)| *h == hit)
    }

    fn click(ui: &mut Ui, hit: Hit) -> Option<WinCmd> {
        assert!(reveal(ui, hit), "{hit:?} is not on screen");
        let (r, _) = ui
            .hits
            .iter()
            .find(|(_, h)| *h == hit)
            .copied()
            .expect("revealed");
        ui.mouse_move(r.x + r.w / 2.0, r.y + r.h / 2.0);
        ui.press()
    }

    fn on_screen(ui: &mut Ui, hit: Hit) -> bool {
        reveal(ui, hit)
    }

    fn sent(ui: &mut Ui) -> Vec<Request> {
        ui.take_cmds()
            .into_iter()
            .filter_map(|c| if let Cmd::Send(r) = c { Some(r) } else { None })
            .collect()
    }

    #[test]
    fn choosing_a_profile_asks_the_daemon_to_apply_it() {
        let mut ui = demo("Discord");
        let first = ui.names()[0].clone();
        assert_ne!(first, ui.active);
        click(&mut ui, Hit::Profile(0));
        assert_eq!(ui.active, first);
        assert!(sent(&mut ui)
            .iter()
            .any(|r| matches!(r, Request::ApplyProfile { name } if *name == first)));
    }

    #[test]
    fn the_more_card_opens_the_palette_with_every_profile() {
        let mut ui = demo("Discord");
        click(&mut ui, Hit::MoreProfiles);
        assert!(ui.palette.is_some());
        assert!(ui.matches().len() >= 5, "the profiles are listed");
    }

    #[test]
    fn picking_an_icon_draws_it_stores_it_and_sends_the_profile() {
        let mut ui = demo("Desktop");
        ui.select(10); // an empty key
        click(&mut ui, Hit::PickIcon(0));
        let requests = sent(&mut ui);
        let Some(Request::PutProfile { profile, previous }) = requests
            .into_iter()
            .find(|r| matches!(r, Request::PutProfile { .. }))
        else {
            panic!("no profile sent")
        };
        assert_eq!(previous.as_deref(), Some("Desktop"));
        let slot = profile.slot(10).expect("key 11 now has a face");
        assert!(matches!(slot.face, Face::Icon { .. }));
        assert!(
            std::path::Path::new(&slot.image).is_file(),
            "the drawn face exists on disk: {}",
            slot.image
        );
    }

    #[test]
    fn changing_the_style_redraws_the_same_icon() {
        let mut ui = demo("WoW Raid");
        let before = ui.slot().map(|s| s.image.clone());
        click(&mut ui, Hit::PickStyle(2));
        let after = ui.slot().cloned().expect("slot");
        assert!(matches!(
            after.face,
            Face::Icon {
                style: IconStyle::Tactical,
                ..
            }
        ));
        assert_ne!(Some(after.image), before, "a new picture was drawn");
    }

    #[test]
    fn a_captured_combination_becomes_a_hotkey_step() {
        let mut ui = demo("Desktop");
        click(&mut ui, Hit::AddStep(1));
        assert_eq!(ui.capture, Some(Capture::New(0)));
        let mut mods = ModifiersState::empty();
        mods |= ModifiersState::CONTROL | ModifiersState::ALT;
        assert!(ui.capture_key(&Key::Character("k".into()), mods));
        assert!(ui.capture.is_none());
        let press = ui.slot().expect("slot").press.clone();
        assert!(
            matches!(press.last(), Some(Action::Hotkey { key, modifiers, .. }) if key == "k" && modifiers == &vec![Modifier::Control, Modifier::Alt])
        );
        assert!(sent(&mut ui)
            .iter()
            .any(|r| matches!(r, Request::PutProfile { .. })));
    }

    #[test]
    fn hold_creates_a_key_down_on_press_and_a_key_up_on_release() {
        let mut ui = demo("Desktop");
        click(&mut ui, Hit::AddStep(6));
        ui.capture_key(&Key::Character("j".into()), ModifiersState::empty());
        let slot = ui.slot().expect("slot");
        assert!(matches!(slot.press.last(), Some(Action::KeyDown { key, .. }) if key == "j"));
        assert!(matches!(slot.release.last(), Some(Action::KeyUp { key, .. }) if key == "j"));
    }

    #[test]
    fn a_game_profile_offers_no_waits_and_no_second_step() {
        let mut ui = demo("WoW Raid");
        assert!(!on_screen(&mut ui, Hit::AddStep(5)), "wait is blocked");
        assert!(
            !on_screen(&mut ui, Hit::AddStep(7)),
            "switch profile is blocked"
        );
        assert!(
            !on_screen(&mut ui, Hit::RecordMacro),
            "recording is blocked"
        );
        assert!(
            !on_screen(&mut ui, Hit::AddStep(1)),
            "the key already has its one input"
        );
    }

    #[test]
    fn the_theme_choice_is_saved() {
        let mut ui = demo("Desktop");
        assert!(!ui.dark);
        click(&mut ui, Hit::Theme);
        let saved: Vec<UiSettings> = ui
            .take_cmds()
            .into_iter()
            .filter_map(|c| if let Cmd::Save(s) = c { Some(s) } else { None })
            .collect();
        assert!(
            saved.last().is_some_and(|s| s.dark),
            "dark mode was asked to be saved"
        );
    }

    #[test]
    fn the_wow_panel_lists_what_the_addon_saved_and_syncs_it() {
        let dir = std::env::temp_dir().join(format!("deckhand-wow-ui-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let root = dir.join("_forever_");
        std::fs::create_dir_all(root.join("Interface").join("AddOns").join("DeckhandBridge"))
            .expect("addon dir");
        std::fs::write(root.join("Wow.exe"), b"x").expect("exe");
        std::fs::write(
            root.join("Interface")
                .join("AddOns")
                .join("DeckhandBridge")
                .join("DeckhandBridge.toc"),
            b"## Interface: 16001",
        )
        .expect("toc");
        let account = root.join("WTF").join("Account").join("A#1");
        std::fs::create_dir_all(account.join("SavedVariables")).expect("saved dir");
        std::fs::write(
            account.join("SavedVariables").join("DeckhandBridge.lua"),
            r#"DeckhandBridgeDB = { ["interface"] = 16001, ["mod"] = 1, ["updated"] = 1765000000,
                ["slots"] = {
                    ["slot1"] = { ["kind"] = "spell", ["id"] = 133, ["name"] = "Fireball", ["icon"] = 135812 },
                    ["slot4"] = { ["kind"] = "item", ["id"] = 13446, ["name"] = "Major Healing Potion", ["icon"] = 134831, ["itemID"] = 13446 },
                } }"#,
        )
        .expect("saved file");
        let _guard = crate::WOW_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        std::env::set_var("STREAMDOCK_WOW_DIR", &root);

        let mut ui = demo("Desktop");
        ui.wow_on = true;
        ui.look_at_wow();
        let status = ui.wow_status.clone().expect("status");
        assert_eq!(status.filled, 2, "the panel counts what the addon saved");

        ui.activate(Hit::WowPanel);
        assert!(
            matches!(ui.modal, Some(Modal::Wow { .. })),
            "the panel opens"
        );
        ui.activate(Hit::WowSync);
        let name = ui.wow_profile.clone();
        assert!(!name.is_empty(), "the integration named its profile");
        let profile = ui
            .config
            .profiles
            .get(&name)
            .expect("profile in the editor");
        assert_eq!(profile.keys.len(), 2);
        assert_eq!(profile.policy, Some(Policy::OneInputPerPress));
        assert!(
            profile.slot(0).is_some_and(|slot| !slot.image.is_empty()),
            "the first face was drawn"
        );
        // The env var stays set for the rest of the process; the other tests do not read it.
        std::env::remove_var("STREAMDOCK_WOW_DIR");
        let requests = sent(&mut ui);
        assert!(
            requests
                .iter()
                .any(|request| matches!(request, Request::PutProfile { profile, .. } if profile.name == name)),
            "the profile went to the daemon"
        );
    }

    #[test]
    fn the_switch_is_saved_with_the_rest_of_the_settings() {
        let mut ui = demo("Desktop");
        assert!(!ui.wow_on);
        ui.activate(Hit::WowToggle);
        let saved: Vec<UiSettings> = ui
            .take_cmds()
            .into_iter()
            .filter_map(|cmd| {
                if let Cmd::Save(settings) = cmd {
                    Some(settings)
                } else {
                    None
                }
            })
            .collect();
        assert!(saved.last().is_some_and(|settings| settings.wow_bridge));
    }

    #[test]
    fn the_boot_logo_needs_the_confirmation_word_and_then_goes_to_the_daemon() {
        let mut ui = demo("Desktop");
        ui.picked(
            PickFor::BootLogo,
            vec![std::path::PathBuf::from("logo.png")],
        );
        assert!(
            !on_screen(&mut ui, Hit::ModalConfirm),
            "nothing to press yet"
        );
        click(&mut ui, Hit::Field(Target::Typed));
        for ch in "REPLACE".chars() {
            ui.text(ch);
        }
        click(&mut ui, Hit::ModalConfirm);
        let requests = sent(&mut ui);
        assert!(requests
            .iter()
            .any(|r| matches!(r, Request::SetBootLogo { confirm: true, .. })));
    }

    #[test]
    fn a_wrong_confirmation_word_never_sends_the_logo() {
        let mut ui = demo("Desktop");
        ui.picked(
            PickFor::BootLogo,
            vec![std::path::PathBuf::from("logo.png")],
        );
        click(&mut ui, Hit::Field(Target::Typed));
        for ch in "replace".chars() {
            ui.text(ch);
        }
        assert!(!on_screen(&mut ui, Hit::ModalConfirm));
        assert!(!sent(&mut ui)
            .iter()
            .any(|r| matches!(r, Request::SetBootLogo { .. })));
    }

    #[test]
    fn an_answer_from_an_ai_is_checked_and_either_added_or_explained() {
        let mut ui = demo("Desktop");
        ui.sheet = Some(Sheet {
            option: 2,
            name: String::new(),
            goal: String::new(),
            errors: Vec::new(),
        });
        ui.import_answer("{ \"name\": \"X\", \"brightness\": 70, \"keys\": [ { \"logical\": 40, \"face\": { \"kind\": \"icon\", \"name\": \"nope\", \"style\": \"plain\", \"tone\": \"#000000\" } } ] }");
        assert!(
            ui.sheet.as_ref().is_some_and(|s| !s.errors.is_empty()),
            "errors are shown and the sheet stays open"
        );
        assert!(!sent(&mut ui)
            .iter()
            .any(|r| matches!(r, Request::PutProfile { .. })));
        ui.import_answer("{ \"name\": \"Mine\", \"brightness\": 70, \"keys\": [ { \"logical\": 0, \"label\": \"Go\", \"face\": { \"kind\": \"icon\", \"name\": \"play\", \"style\": \"plain\", \"tone\": \"#1f4fd8\" }, \"press\": [ { \"kind\": \"hotkey\", \"key\": \"f5\", \"modifiers\": [], \"repeat\": 1 } ] } ] }");
        assert!(ui.sheet.is_none());
        let requests = sent(&mut ui);
        assert!(requests.iter().any(|r| matches!(r, Request::PutProfile { profile, .. } if profile.name == "Mine" && std::path::Path::new(&profile.keys[0].image).is_file())));
    }

    #[test]
    fn pressing_a_key_on_the_deck_lights_it_here_and_selects_it() {
        let mut ui = demo("Desktop");
        ui.on_net(NetMsg::Event(Event::Key {
            key_id: 5,
            logical: Some(4),
            pressed: true,
            held_ms: None,
        }));
        assert!(ui.pressed.contains(&4));
        assert_eq!(ui.selected, 4);
        ui.on_net(NetMsg::Event(Event::Key {
            key_id: 5,
            logical: Some(4),
            pressed: false,
            held_ms: Some(120),
        }));
        assert!(ui.pressed.is_empty());
        assert_eq!(ui.last_key, Some((4, Some(120))));
    }

    #[test]
    fn a_failed_request_shows_the_daemons_message_and_asks_for_the_truth() {
        let mut ui = demo("Desktop");
        ui.on_net(NetMsg::Failed {
            request: 9,
            message: "key 3 step 1: nonsense".into(),
        });
        assert_eq!(ui.toast.as_deref(), Some("key 3 step 1: nonsense"));
        assert!(sent(&mut ui)
            .iter()
            .any(|r| matches!(r, Request::GetConfig)));
    }

    #[test]
    fn every_screen_renders_and_every_icon_exists() {
        scratch();
        let before = crate::gfx::MISSING_ICONS.load(std::sync::atomic::Ordering::Relaxed);
        let names: Vec<String> = demo("Desktop").names();
        for name in &names {
            for dark in [false, true] {
                let mut ui = demo(name);
                ui.dark = dark;
                render(&mut ui);
            }
        }
        for tab in 0..2 {
            let mut ui = demo("Desktop");
            ui.view = View::Library;
            ui.lib_tab = tab;
            render(&mut ui);
        }
        for option in 0..3 {
            let mut ui = demo("Desktop");
            ui.sheet = Some(Sheet {
                option,
                name: String::new(),
                goal: "goal".into(),
                errors: vec!["/keys/0/logical: 99 does not exist".into()],
            });
            render(&mut ui);
        }
        let mut ui = demo("Desktop");
        ui.drawer = true;
        render(&mut ui);
        ui.drawer = false;
        ui.palette = Some(Palette {
            query: String::new(),
            cursor: 0,
        });
        render(&mut ui);
        ui.palette = None;
        ui.modal = Some(Modal::Settings);
        render(&mut ui);
        ui.modal = Some(Modal::BootLogo {
            path: None,
            typed: String::new(),
        });
        render(&mut ui);
        assert_eq!(
            crate::gfx::MISSING_ICONS.load(std::sync::atomic::Ordering::Relaxed),
            before,
            "an icon name is not in the embedded set"
        );
    }

    #[test]
    #[ignore = "writes pictures for a person to look at"]
    fn snapshots_for_review() {
        let dir = std::env::var("STUDIO_SNAP_DIR").expect("STUDIO_SNAP_DIR");
        let mut fonts = Fonts::load().expect("fonts");
        let mut ui = demo("WARDOGS");
        ui.scroll = 260.0;
        let mut canvas = Canvas::new(1360, 860, 1.0, &mut fonts).expect("canvas");
        ui.render(&mut canvas);
        canvas
            .pm
            .save_png(std::path::Path::new(&dir).join("scrolled.png"))
            .expect("png");
        ui.scroll = 0.0;
        ui.modal = Some(Modal::Settings);
        ui.render(&mut canvas);
        canvas
            .pm
            .save_png(std::path::Path::new(&dir).join("settings.png"))
            .expect("png");
    }
}
