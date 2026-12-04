//! Stream Dock Studio, the native window.
//!
//! The window owns no deck and keeps no profile of its own: it talks to the daemon (`sdd`),
//! which it starts if nobody has. `studio --screenshot out.png` renders one frame without a window
//! (add `--demo` to fill it with the built-in presets), which is how the design is checked.
//!
//! The window has no system frame: the title bar, its buttons and the resize border are ours.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod appicon;
mod assets;
mod autostart;
mod brief;
mod draw;
mod examples;
mod faces;
mod gfx;
mod icons;
mod keys;
mod net;
mod presets;
mod single;
mod ui;
mod wow;

/// The WoW tests point the app at a scratch client through an environment variable, which is
/// process-wide: they take this lock so they never overlap.
#[cfg(test)]
pub(crate) static WOW_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
mod wow_icons;
mod wow_sync;

use std::num::NonZeroU32;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gfx::{Canvas, Fonts};
use net::{Net, NetMsg};
use streamdock_model::settings;
use ui::{Cmd, Nav, PickFor, Ui, WinCmd};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, MouseButton, StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{CursorIcon, ResizeDirection, Window, WindowId};

/// Width of the invisible border that resizes the window, in logical pixels.
const EDGE: f64 = 6.0;

/// Things that arrive from other threads.
#[derive(Debug)]
pub enum UserEvent {
    Net(NetMsg),
    Picked(PickFor, Vec<PathBuf>),
    Tray(Tray),
}

/// What the notification-area icon asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tray {
    Open,
    Quit,
    QuitAndStop,
}

struct App {
    fonts: Fonts,
    ui: Ui,
    net: Net,
    proxy: EventLoopProxy<UserEvent>,
    window: Option<Arc<Window>>,
    surface: Option<softbuffer::Surface<Arc<Window>, Arc<Window>>>,
    scale: f32,
    mods: ModifiersState,
    started: Instant,
    first_frame_logged: bool,
    timing: bool,
    cursor: (f64, f64),
    last_bar_click: Option<Instant>,
    drawn_phase: bool,
    saved: settings::UiSettings,
    /// Kept alive for as long as the program runs; dropping it removes the icon.
    tray: Option<tray_icon::TrayIcon>,
    hidden: bool,
    background: bool,
}

impl App {
    fn edge(&self, x: f64, y: f64) -> Option<ResizeDirection> {
        let window = self.window.as_ref()?;
        if window.is_maximized() {
            return None;
        }
        let size = window.inner_size();
        let (w, h) = (f64::from(size.width), f64::from(size.height));
        let edge = EDGE * f64::from(self.scale);
        let (l, r, t, b) = (x < edge, x >= w - edge, y < edge, y >= h - edge);
        Some(match (l, r, t, b) {
            (true, _, true, _) => ResizeDirection::NorthWest,
            (_, true, true, _) => ResizeDirection::NorthEast,
            (true, _, _, true) => ResizeDirection::SouthWest,
            (_, true, _, true) => ResizeDirection::SouthEast,
            (true, ..) => ResizeDirection::West,
            (_, true, ..) => ResizeDirection::East,
            (_, _, true, _) => ResizeDirection::North,
            (_, _, _, true) => ResizeDirection::South,
            _ => return None,
        })
    }

    /// The X: hide in the tray when that is the choice and the tray icon exists, otherwise quit.
    fn close(&mut self, el: &ActiveEventLoop) {
        let s = self.ui.settings();
        self.save(&s);
        if self.ui.close_to_tray && self.tray.is_some() {
            self.hidden = true;
            if let Some(window) = &self.window {
                window.set_visible(false);
            }
        } else {
            el.exit();
        }
    }

    fn show(&mut self) {
        self.hidden = false;
        if let Some(window) = &self.window {
            window.set_visible(true);
            window.set_minimized(false);
            window.focus_window();
        }
        self.dirty();
    }

    fn phase(&self) -> bool {
        (self.started.elapsed().as_secs_f32() * 2.0) as i64 % 2 == 0
    }

    fn redraw(&mut self) {
        let phase = self.phase();
        let (Some(window), Some(surface)) = (self.window.clone(), self.surface.as_mut()) else {
            return;
        };
        let size = window.inner_size();
        let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else {
            return;
        };
        let frame_start = Instant::now();
        self.ui.maximized = window.is_maximized();
        self.ui.time = self.started.elapsed().as_secs_f32();
        self.drawn_phase = phase;
        self.ui.w = size.width as f32 / self.scale;
        self.ui.h = size.height as f32 / self.scale;
        let Some(mut canvas) = Canvas::new(size.width, size.height, self.scale, &mut self.fonts)
        else {
            return;
        };
        self.ui.render(&mut canvas);
        let pixels = canvas.pm.data();
        if surface.resize(w, h).is_err() {
            return;
        }
        let Ok(mut buffer) = surface.buffer_mut() else {
            return;
        };
        for (dst, src) in buffer.iter_mut().zip(pixels.as_chunks::<4>().0) {
            *dst = (u32::from(src[0]) << 16) | (u32::from(src[1]) << 8) | u32::from(src[2]);
        }
        window.pre_present_notify();
        let _ = buffer.present();
        if self.timing {
            eprintln!(
                "frame {:.2} ms",
                frame_start.elapsed().as_secs_f64() * 1000.0
            );
            if !self.first_frame_logged {
                eprintln!(
                    "first frame {:.1} ms after start",
                    self.started.elapsed().as_secs_f64() * 1000.0
                );
                self.first_frame_logged = true;
            }
        }
    }

    fn dirty(&self) {
        if self.hidden {
            return;
        }
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }

    /// Do what the UI asked for: talk to the daemon, open dialogs, use the clipboard, save settings.
    fn run_cmds(&mut self) {
        for cmd in self.ui.take_cmds() {
            match cmd {
                Cmd::Send(request) => {
                    if self.net.send(request).is_none() {
                        self.ui.toast =
                            Some("Not connected to the daemon (sdd). Starting it...".to_owned());
                    }
                }
                Cmd::Pick(purpose) => pick(purpose, self.proxy.clone()),
                Cmd::Clipboard(text) => {
                    if arboard::Clipboard::new()
                        .and_then(|mut c| c.set_text(text))
                        .is_err()
                    {
                        self.ui.toast = Some("Could not use the clipboard.".to_owned());
                    }
                }
                Cmd::ReadClipboard => {
                    match arboard::Clipboard::new().and_then(|mut c| c.get_text()) {
                        Ok(text) => self.ui.import_answer(&text),
                        Err(_) => self.ui.toast = Some("The clipboard has no text.".to_owned()),
                    }
                }
                Cmd::Save(s) => self.save(&s),
            }
        }
    }

    fn save(&mut self, s: &settings::UiSettings) {
        if *s != self.saved {
            let _ = settings::save(&assets::config_dir(), s);
            self.saved = s.clone();
        }
    }

    fn click(&mut self, el: &ActiveEventLoop) {
        if let Some(dir) = self.edge(self.cursor.0, self.cursor.1) {
            if let Some(window) = &self.window {
                let _ = window.drag_resize_window(dir);
            }
            return;
        }
        let command = self.ui.press();
        if let Some(window) = self.window.clone() {
            match command {
                Some(WinCmd::Minimize) => window.set_minimized(true),
                Some(WinCmd::ToggleMaximize) => {
                    window.set_maximized(!window.is_maximized());
                    self.ui.maximized = window.is_maximized();
                    let s = self.ui.settings();
                    self.save(&s);
                }
                Some(WinCmd::Close) => self.close(el),
                Some(WinCmd::Drag) => {
                    let again = self
                        .last_bar_click
                        .is_some_and(|t| t.elapsed() < Duration::from_millis(400));
                    self.last_bar_click = Some(Instant::now());
                    if again {
                        window.set_maximized(!window.is_maximized());
                    } else {
                        let _ = window.drag_window();
                    }
                }
                None => {}
            }
        }
        self.run_cmds();
        self.dirty();
    }

    fn key(&mut self, key: &Key) -> bool {
        if self.ui.capture_key(key, self.mods) {
            return true;
        }
        let ctrl = self.mods.control_key();
        let changed = match key {
            Key::Named(NamedKey::ArrowLeft) => self.ui.nav(Nav::Left),
            Key::Named(NamedKey::ArrowRight) => self.ui.nav(Nav::Right),
            Key::Named(NamedKey::ArrowUp) => self.ui.nav(Nav::Up),
            Key::Named(NamedKey::ArrowDown) => self.ui.nav(Nav::Down),
            Key::Named(NamedKey::Enter) => self.ui.nav(Nav::Enter),
            Key::Named(NamedKey::Escape) => self.ui.nav(Nav::Escape),
            Key::Named(NamedKey::Tab) => self.ui.nav(Nav::Tab),
            Key::Named(NamedKey::Backspace) => self.ui.nav(Nav::Backspace),
            Key::Character(s) if ctrl && s.eq_ignore_ascii_case("k") => {
                self.ui.toggle_palette();
                true
            }
            Key::Character(s) if ctrl && s.eq_ignore_ascii_case("v") && self.ui.typing() => {
                if let Ok(text) = arboard::Clipboard::new().and_then(|mut c| c.get_text()) {
                    let mut changed = false;
                    for ch in text.chars().filter(|c| !c.is_control()) {
                        changed |= self.ui.text(ch);
                    }
                    changed
                } else {
                    false
                }
            }
            Key::Character(s) if !ctrl && !self.ui.typing() && s.eq_ignore_ascii_case("d") => {
                self.ui.toggle_drawer();
                true
            }
            Key::Character(s) if !ctrl && !self.ui.typing() && s.eq_ignore_ascii_case("t") => {
                self.ui.toggle_theme();
                true
            }
            Key::Named(NamedKey::Space) if self.ui.typing() => self.ui.text(' '),
            Key::Character(s) if !ctrl => {
                let mut changed = false;
                for ch in s.chars() {
                    changed |= self.ui.text(ch);
                }
                changed
            }
            _ => false,
        };
        self.run_cmds();
        changed
    }
}

/// The notification-area icon: click to open, right-click for the menu.
fn make_tray(proxy: EventLoopProxy<UserEvent>) -> Option<tray_icon::TrayIcon> {
    use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
    use tray_icon::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

    let (rgba, w, h) = appicon::tray_rgba()?;
    let icon = tray_icon::Icon::from_rgba(rgba, w, h).ok()?;
    let open = MenuItem::new("Open Stream Dock Studio", true, None);
    let quit = MenuItem::new("Quit (the deck keeps working)", true, None);
    let stop = MenuItem::new("Quit and stop the deck service", true, None);
    let menu = Menu::new();
    menu.append_items(&[&open, &PredefinedMenuItem::separator(), &quit, &stop])
        .ok()?;
    let (open_id, quit_id, stop_id) = (open.id().clone(), quit.id().clone(), stop.id().clone());
    let menu_proxy = proxy.clone();
    MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
        let action = if event.id == open_id {
            Tray::Open
        } else if event.id == quit_id {
            Tray::Quit
        } else if event.id == stop_id {
            Tray::QuitAndStop
        } else {
            return;
        };
        let _ = menu_proxy.send_event(UserEvent::Tray(action));
    }));
    TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
        if let TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        } = event
        {
            let _ = proxy.send_event(UserEvent::Tray(Tray::Open));
        }
    }));
    TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .with_tooltip("Stream Dock Studio")
        .with_icon(icon)
        .build()
        .ok()
}

/// Ask for a file on a thread of its own: the dialog blocks, the window must not.
fn pick(purpose: PickFor, proxy: EventLoopProxy<UserEvent>) {
    std::thread::spawn(move || {
        let dialog = rfd::FileDialog::new();
        let dialog = match purpose {
            PickFor::FaceImage | PickFor::BootLogo | PickFor::MyImages => {
                dialog.add_filter("Pictures", &["png", "jpg", "jpeg", "webp", "bmp", "gif"])
            }
            PickFor::FaceMotion => dialog.add_filter(
                "Animations and video",
                &["gif", "webp", "png", "mp4", "webm", "mov", "mkv", "avi"],
            ),
            PickFor::AiAnswer => dialog.add_filter("Profile", &["json", "txt", "md"]),
            PickFor::Launch => dialog,
            PickFor::WowFolder => {
                dialog.set_title("Pick the WoW Forever folder (the one with Wow.exe)")
            }
        };
        let files = if purpose == PickFor::MyImages {
            dialog.pick_files().unwrap_or_default()
        } else {
            dialog.pick_file().into_iter().collect()
        };
        if !files.is_empty() {
            let _ = proxy.send_event(UserEvent::Picked(purpose, files));
        }
    });
}

impl ApplicationHandler<UserEvent> for App {
    fn new_events(&mut self, _el: &ActiveEventLoop, cause: StartCause) {
        if matches!(cause, StartCause::ResumeTimeReached { .. }) && self.phase() != self.drawn_phase
        {
            self.dirty();
        }
    }

    fn user_event(&mut self, el: &ActiveEventLoop, event: UserEvent) {
        match event {
            UserEvent::Net(message) => self.ui.on_net(message),
            UserEvent::Picked(purpose, files) => self.ui.picked(purpose, files),
            UserEvent::Tray(Tray::Open) => self.show(),
            UserEvent::Tray(Tray::Quit) => {
                let s = self.ui.settings();
                self.save(&s);
                el.exit();
                return;
            }
            UserEvent::Tray(Tray::QuitAndStop) => {
                let s = self.ui.settings();
                self.save(&s);
                self.net.send(streamdock_ipc::Request::Shutdown);
                // Give the request a moment to leave before the process ends.
                std::thread::sleep(Duration::from_millis(250));
                el.exit();
                return;
            }
        }
        self.run_cmds();
        self.dirty();
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        // Idle means idle: the loop only wakes by itself while something on screen moves.
        if self.ui.animating() {
            let t = self.started.elapsed().as_secs_f64();
            let next = ((t * 2.0).floor() + 1.0) / 2.0 - t + 0.005;
            el.set_control_flow(ControlFlow::WaitUntil(
                Instant::now() + Duration::from_secs_f64(next.max(0.01)),
            ));
        } else {
            el.set_control_flow(ControlFlow::Wait);
        }
    }

    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let s = self.saved.clone();
        let attrs = Window::default_attributes()
            .with_title("Stream Dock Studio")
            .with_decorations(false)
            .with_window_icon(appicon::window_icon())
            .with_inner_size(LogicalSize::new(
                f64::from(s.width.max(1100.0)),
                f64::from(s.height.max(760.0)),
            ))
            .with_min_inner_size(LogicalSize::new(1100.0, 760.0))
            .with_visible(!self.background)
            .with_maximized(s.maximized);
        let Ok(window) = el.create_window(attrs) else {
            el.exit();
            return;
        };
        let window = Arc::new(window);
        self.scale = window.scale_factor() as f32;
        if let Ok(context) = softbuffer::Context::new(window.clone()) {
            self.surface = softbuffer::Surface::new(&context, window.clone()).ok();
        }
        self.window = Some(window);
        self.tray = make_tray(self.proxy.clone());
        if self.background {
            if self.tray.is_some() {
                self.hidden = true;
            } else if let Some(window) = &self.window {
                // No tray icon to find it by: show the window rather than run invisibly.
                window.set_visible(true);
            }
        }
        self.dirty();
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        if self.timing && !matches!(event, WindowEvent::RedrawRequested) {
            let text = format!("{event:?}");
            eprintln!("event {}", text.chars().take(48).collect::<String>());
        }
        match event {
            WindowEvent::CloseRequested => self.close(el),
            WindowEvent::Resized(_) => {
                if let Some(window) = &self.window {
                    self.ui.maximized = window.is_maximized();
                    if !self.ui.maximized {
                        let size = window.inner_size();
                        let (w, h) = (
                            size.width as f32 / self.scale,
                            size.height as f32 / self.scale,
                        );
                        let mut s = self.ui.settings();
                        s.width = w;
                        s.height = h;
                        self.save(&s);
                    }
                }
                self.dirty();
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                self.scale = scale_factor as f32;
                self.dirty();
            }
            WindowEvent::RedrawRequested => self.redraw(),
            WindowEvent::ModifiersChanged(m) => self.mods = m.state(),
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = (position.x, position.y);
                if let Some(window) = &self.window {
                    window.set_cursor(match self.edge(position.x, position.y) {
                        Some(ResizeDirection::North | ResizeDirection::South) => {
                            CursorIcon::NsResize
                        }
                        Some(ResizeDirection::East | ResizeDirection::West) => CursorIcon::EwResize,
                        Some(ResizeDirection::NorthEast | ResizeDirection::SouthWest) => {
                            CursorIcon::NeswResize
                        }
                        Some(ResizeDirection::NorthWest | ResizeDirection::SouthEast) => {
                            CursorIcon::NwseResize
                        }
                        None => CursorIcon::Default,
                    });
                }
                if self.ui.mouse_move(
                    position.x as f32 / self.scale,
                    position.y as f32 / self.scale,
                ) {
                    self.dirty();
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let dy = match delta {
                    winit::event::MouseScrollDelta::LineDelta(_, y) => y * 48.0,
                    winit::event::MouseScrollDelta::PixelDelta(p) => p.y as f32 / self.scale,
                };
                if self.ui.wheel(self.cursor.0 as f32 / self.scale, dy) {
                    self.dirty();
                }
            }
            WindowEvent::CursorLeft { .. } => {
                if self.ui.mouse_move(-1.0, -1.0) {
                    self.dirty();
                }
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => self.click(el),
            WindowEvent::KeyboardInput { event, .. }
                if event.state == ElementState::Pressed && self.key(&event.logical_key) =>
            {
                self.dirty();
            }
            _ => {}
        }
    }
}

struct Options {
    screenshot: Option<String>,
    size: (u32, u32),
    scale: f32,
    profile: Option<String>,
    select: usize,
    palette: Option<String>,
    drawer: bool,
    dark: Option<bool>,
    timing: bool,
    library: Option<usize>,
    sheet: Option<usize>,
    goal: String,
    time: f32,
    maximized: bool,
    demo: bool,
    install: Option<String>,
    background: bool,
    wow: Option<String>,
}

fn parse() -> Options {
    let mut o = Options {
        screenshot: None,
        size: (1360, 860),
        scale: 1.0,
        profile: None,
        select: 0,
        palette: None,
        drawer: false,
        dark: None,
        timing: false,
        library: None,
        sheet: None,
        goal: String::new(),
        time: 0.0,
        maximized: false,
        demo: false,
        install: None,
        background: false,
        wow: None,
    };
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < args.len() {
        let next = args.get(i + 1).cloned().unwrap_or_default();
        let mut takes_value = true;
        match args[i].as_str() {
            "--screenshot" => o.screenshot = Some(next),
            "--size" => {
                if let Some((w, h)) = next.split_once('x') {
                    o.size = (w.parse().unwrap_or(1360), h.parse().unwrap_or(860));
                }
            }
            "--scale" => o.scale = next.parse().unwrap_or(1.0),
            "--profile" => o.profile = Some(next),
            "--select" => o.select = next.parse().unwrap_or(0),
            "--palette" => o.palette = Some(next),
            "--library" => o.library = Some(next.parse().unwrap_or(0)),
            "--sheet" => o.sheet = Some(next.parse().unwrap_or(2)),
            "--goal" => o.goal = next,
            "--install-demo" => o.install = Some(next),
            "--time" => o.time = next.parse().unwrap_or(0.0),
            flag => {
                takes_value = false;
                match flag {
                    "--drawer" => o.drawer = true,
                    "--dark" => o.dark = Some(true),
                    "--light" => o.dark = Some(false),
                    "--timing" => o.timing = true,
                    "--maximized" => o.maximized = true,
                    "--demo" => o.demo = true,
                    "--background" => o.background = true,
                    "--wow" => o.wow = Some(next),
                    _ => {}
                }
            }
        }
        i += if takes_value { 2 } else { 1 };
    }
    o
}

fn main() {
    let started = Instant::now();
    let o = parse();
    let Ok(mut fonts) = Fonts::load() else {
        eprintln!("studio: embedded fonts failed to load");
        return;
    };
    let mut saved = settings::load(&assets::config_dir());
    if let Some(dark) = o.dark {
        saved.dark = dark;
    }

    if let Some(path) = &o.screenshot {
        // A frame without a window or a daemon: the real config on disk, or the presets with --demo.
        let (lw, lh) = (o.size.0 as f32 / o.scale, o.size.1 as f32 / o.scale);
        let mut ui = Ui::new(lw, lh, &saved);
        ui.offline_snapshot(
            o.demo,
            o.profile.as_deref(),
            o.select,
            o.drawer,
            o.library,
            o.sheet,
            &o.goal,
            o.palette.clone(),
            o.maximized,
            o.time,
        );
        if let Some(mode) = &o.wow {
            ui.wow_on = true;
            let filled = if mode == "ready" { 6 } else { 0 };
            let available = match mode.as_str() {
                "game" => crate::wow_sync::Available::NoGame,
                "nodata" => crate::wow_sync::Available::NoData,
                _ => crate::wow_sync::Available::Ready,
            };
            ui.wow_status = Some(crate::wow_sync::Status {
                available,
                root: Some("C:\\World of Warcraft\\_forever_".to_owned()),
                account: Some("WTF\\Account\\<account>".to_owned()),
                filled,
                updated: 1_765_000_000,
            });
            ui.modal = Some(ui::Modal::Wow {
                status: ui
                    .wow_status
                    .clone()
                    .unwrap_or_else(crate::wow_sync::status),
                error: if mode == "error" {
                    Some("A profile named \"WoW Forever\" already exists and is not the integration's.".to_owned())
                } else {
                    None
                },
                busy: false,
            });
        }
        let Some(mut canvas) = Canvas::new(o.size.0, o.size.1, o.scale, &mut fonts) else {
            return;
        };
        ui.render(&mut canvas);
        if let Some(active) = &o.install {
            // Developer aid: keep the presets as the real config, with this one active.
            let mut config = ui.config_for_install();
            config.active = Some(active.clone());
            let _ = streamdock_model::config::save(&assets::config_dir(), &config);
        }
        match canvas.pm.save_png(path) {
            Ok(()) => println!(
                "wrote {path} in {:.1} ms",
                started.elapsed().as_secs_f64() * 1000.0
            ),
            Err(e) => eprintln!("studio: {e}"),
        }
        return;
    }

    let Ok(el) = EventLoop::<UserEvent>::with_user_event().build() else {
        return;
    };
    let proxy = el.create_proxy();
    if !single::claim(proxy.clone()) {
        return;
    }
    // First run: have the deck come up with the PC. Offered once; the Settings switch undoes it.
    if !saved.setup_done && autostart::set(autostart::Entry::Service, true).is_ok() {
        saved.setup_done = true;
        let _ = settings::save(&assets::config_dir(), &saved);
    }
    let net = net::start(proxy.clone());
    let ui = Ui::new(saved.width, saved.height, &saved);
    let mut app = App {
        fonts,
        ui,
        net,
        proxy,
        window: None,
        surface: None,
        scale: 1.0,
        mods: ModifiersState::empty(),
        started,
        first_frame_logged: false,
        timing: o.timing,
        cursor: (0.0, 0.0),
        last_bar_click: None,
        drawn_phase: true,
        saved,
        tray: None,
        hidden: false,
        background: o.background,
    };
    let _ = el.run_app(&mut app);
}
