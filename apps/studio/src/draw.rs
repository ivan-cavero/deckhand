//! Everything the Studio draws. Immediate mode: each frame also records the clickable regions,
//! which the next mouse event hit-tests against (see \`Ui::mouse_move\`).

use streamdock_core::MODEL_293SV3;
use streamdock_model::{
    Action, Face, Fit, IconStyle, KeySlot, MediaKey, Policy, Profile, WidgetKind,
};

use crate::gfx::{rgb, rgba, Canvas, FontId};
use crate::ui::{
    icon_list, mods_label, pretty_name, tone_rgb, Capture, Field, Focus, Hit, Modal, Rect, Target,
    Ui, View, ICONS_PER_PAGE, TONES, TOP,
};

const UI: FontId = FontId::Ui;
const MED: FontId = FontId::UiMedium;
const BOLD: FontId = FontId::UiBold;
const MONO: FontId = FontId::Mono;
const STRIP_COLUMN: usize = 5;
const CATEGORIES: [&str; 7] = [
    "All",
    "Streaming",
    "Games",
    "Dev",
    "Editing",
    "Desktop",
    "Audio",
];

#[derive(Clone, Copy)]
pub(crate) struct Th {
    pub paper: u32,
    pub panel: u32,
    pub raised: u32,
    pub ink: u32,
    pub ink2: u32,
    pub ink3: u32,
    pub line: u32,
    pub dot: u32,
    pub red: u32,
    pub blue: u32,
    pub body: u32,
}

pub(crate) fn theme(dark: bool) -> Th {
    if dark {
        Th {
            paper: 0x14130F,
            panel: 0x1B1A15,
            raised: 0x25231C,
            ink: 0xECE8DC,
            ink2: 0xA8A393,
            ink3: 0x8E8975,
            line: 0x37342C,
            dot: 0x25231D,
            red: 0xFF5A3C,
            blue: 0x7C9DFF,
            body: 0x0B0A08,
        }
    } else {
        Th {
            paper: 0xEFEBE2,
            panel: 0xF7F4EC,
            raised: 0xFCFAF5,
            ink: 0x1B1A17,
            ink2: 0x5E5A50,
            ink3: 0x6A6558,
            line: 0xD3CDBD,
            dot: 0xDCD6C6,
            red: 0xCF2B12,
            blue: 0x1F4FD8,
            body: 0x24231F,
        }
    }
}

fn action_kind(a: &Action) -> &'static str {
    match a {
        Action::Launch { .. } => "launch",
        Action::Url { .. } => "open url",
        Action::Hotkey { .. } => "hotkey",
        Action::TypeText { .. } => "type text",
        Action::Media { .. } => "media",
        Action::Wait { .. } => "wait",
        Action::KeyDown { .. } => "hold key",
        Action::KeyUp { .. } => "release key",
        Action::SwitchProfile { .. } => "switch profile",
    }
}

fn action_icon(a: &Action) -> &'static str {
    match a {
        Action::Launch { .. } => "play",
        Action::Url { .. } => "globe",
        Action::Hotkey { .. } | Action::KeyDown { .. } | Action::KeyUp { .. } => "keyboard",
        Action::TypeText { .. } => "type",
        Action::Media { .. } => "audio-lines",
        Action::Wait { .. } => "timer",
        _ => "layout-grid",
    }
}

fn media_name(k: MediaKey) -> &'static str {
    match k {
        MediaKey::PlayPause => "Play / Pause",
        MediaKey::Next => "Next",
        MediaKey::Previous => "Previous",
        MediaKey::Stop => "Stop",
        MediaKey::Mute => "Mute",
        MediaKey::VolumeUp => "Volume up",
        MediaKey::VolumeDown => "Volume down",
    }
}

fn action_value(a: &Action) -> String {
    let combo = |key: &str, mods: &[streamdock_model::Modifier]| {
        let m = mods_label(mods);
        let k = crate::keys::Chord {
            key: key.to_owned(),
            modifiers: Vec::new(),
        }
        .label();
        if m.is_empty() {
            k
        } else {
            format!("{m} + {k}")
        }
    };
    match a {
        Action::Launch { path, .. } => {
            if path.is_empty() {
                "choose a program".to_owned()
            } else {
                path.clone()
            }
        }
        Action::Url { url } => url.clone(),
        Action::Hotkey { key, modifiers, .. }
        | Action::KeyDown { key, modifiers }
        | Action::KeyUp { key, modifiers } => combo(key, modifiers),
        Action::TypeText { text } => {
            if text.is_empty() {
                "text to type".to_owned()
            } else {
                text.clone()
            }
        }
        Action::Media { key } => media_name(*key).to_owned(),
        Action::Wait { millis } => format!("{millis} ms"),
        Action::SwitchProfile { name } => name.clone(),
    }
}

impl Ui {
    pub fn render(&mut self, c: &mut Canvas<'_>) {
        self.hits.clear();
        let t = theme(self.dark);
        let (w, h) = (self.w, self.h);
        c.clear(rgb(t.paper));
        self.top_bar(c, &t);
        match self.view {
            View::Deck => {
                let inspector = (w * 0.30).clamp(340.0, 392.0);
                let sheet_w = w - inspector;
                self.profiles_row(c, &t, sheet_w);
                self.sheet(c, &t, sheet_w);
                self.inspector(c, &t, sheet_w, TOP, inspector, h - TOP);
            }
            View::Library => self.library(c, &t),
        }
        // Scrolled content can slide up past its panel: draw the bar again so it stays on top.
        self.top_bar(c, &t);
        if self.sheet.is_some() {
            self.new_profile_sheet(c, &t);
        }
        if self.modal.is_some() {
            self.modal_box(c, &t);
        }
        if self.palette.is_some() {
            self.palette_overlay(c, &t);
        }
        if let Some(msg) = self.toast.clone() {
            let lines = wrap(c, &msg, 13.0, (w - 80.0).min(640.0));
            let bh = 20.0 + lines.len() as f32 * 18.0;
            let bw = lines
                .iter()
                .map(|l| c.width(UI, l, 13.0))
                .fold(0.0_f32, f32::max)
                + 28.0;
            c.fill(24.0, h - 24.0 - bh, bw, bh, 6.0, rgb(t.ink));
            for (i, l) in lines.iter().enumerate() {
                c.text(
                    UI,
                    l,
                    38.0,
                    h - 24.0 - bh + 22.0 + i as f32 * 18.0,
                    13.0,
                    rgb(t.paper),
                );
            }
        }
        if !self.maximized {
            c.stroke(0.0, 0.0, w, h, 0.0, 1.0, rgb(t.line));
        }
    }

    // ---- small widgets ----

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn button(
        &mut self,
        c: &mut Canvas<'_>,
        t: &Th,
        x: f32,
        y: f32,
        label: &str,
        icon: Option<&'static str>,
        hit: Hit,
        primary: bool,
    ) -> f32 {
        let iw = if icon.is_some() { 22.0 } else { 0.0 };
        let bw = c.width(MED, label, 13.0) + 28.0 + iw;
        let on = self.hover == Some(hit);
        let (bg, fg) = if primary {
            (if on { t.red } else { t.ink }, t.paper)
        } else {
            (if on { t.raised } else { t.paper }, t.ink)
        };
        c.fill(x, y, bw, 30.0, 6.0, rgb(bg));
        if !primary {
            c.stroke(x, y, bw, 30.0, 6.0, 1.0, rgb(t.line));
        }
        let mut tx = x + 14.0;
        if let Some(i) = icon {
            c.icon(i, x + 20.0, y + 15.0, 15.0, rgb(fg), 2.0);
            tx += iw;
        }
        c.text(MED, label, tx, y + 20.0, 13.0, rgb(fg));
        self.hits.push((Rect::new(x, y, bw, 30.0), hit));
        bw
    }

    /// A small rounded chip; returns its width.
    fn chip(
        &mut self,
        c: &mut Canvas<'_>,
        t: &Th,
        x: f32,
        y: f32,
        label: &str,
        on: bool,
        hit: Hit,
    ) -> f32 {
        let cw = c.width(MED, label, 12.0) + 22.0;
        let hov = self.hover == Some(hit);
        c.fill(
            x,
            y,
            cw,
            26.0,
            13.0,
            rgb(if on {
                t.ink
            } else if hov {
                t.raised
            } else {
                t.paper
            }),
        );
        if !on {
            c.stroke(x, y, cw, 26.0, 13.0, 1.0, rgb(t.line));
        }
        c.text(
            MED,
            label,
            x + 11.0,
            y + 17.5,
            12.0,
            rgb(if on { t.paper } else { t.ink }),
        );
        self.hits.push((Rect::new(x, y, cw, 26.0), hit));
        cw
    }

    /// A text input. Shows the live buffer while it is being edited.
    #[allow(clippy::too_many_arguments)]
    fn input(
        &mut self,
        c: &mut Canvas<'_>,
        t: &Th,
        x: f32,
        y: f32,
        w: f32,
        target: Target,
        value: &str,
        placeholder: &str,
    ) {
        let editing = self.field.as_ref().is_some_and(|f| f.target == target);
        c.fill(x, y, w, 32.0, 6.0, rgb(t.paper));
        c.stroke(
            x,
            y,
            w,
            32.0,
            6.0,
            if editing { 2.0 } else { 1.0 },
            rgb(if editing { t.red } else { t.line }),
        );
        let shown = if editing {
            self.field
                .as_ref()
                .map(|f| f.buf.clone())
                .unwrap_or_default()
        } else {
            value.to_owned()
        };
        if shown.is_empty() && !editing {
            c.text(UI, placeholder, x + 12.0, y + 21.0, 13.5, rgb(t.ink3));
        } else {
            let mut text = shown;
            while c.width(UI, &text, 13.5) > w - 28.0 && text.chars().count() > 1 {
                text.remove(0);
            }
            c.text(UI, &text, x + 12.0, y + 21.0, 13.5, rgb(t.ink));
            if editing {
                let tw = c.width(UI, &text, 13.5);
                c.fill(x + 13.0 + tw, y + 8.0, 2.0, 16.0, 0.0, rgb(t.red));
            }
        }
        self.hits
            .push((Rect::new(x, y, w, 32.0), Hit::Field(target)));
    }

    // ---- top bar ----

    fn top_bar(&mut self, c: &mut Canvas<'_>, t: &Th) {
        let w = self.w;
        c.fill(0.0, 0.0, w, TOP, 0.0, rgb(t.panel));
        c.fill(0.0, TOP - 1.0, w, 1.0, 0.0, rgb(t.line));
        self.hits.push((Rect::new(0.0, 0.0, w, TOP), Hit::Drag));
        for r in 0..2 {
            for col in 0..3 {
                let chosen = r == 0 && col == 1;
                c.fill(
                    18.0 + col as f32 * 10.0,
                    14.0 + r as f32 * 10.0,
                    8.0,
                    8.0,
                    2.0,
                    rgb(if chosen { t.red } else { t.ink }),
                );
            }
        }
        c.text(BOLD, "Stream Dock Studio", 58.0, 31.0, 17.0, rgb(t.ink));

        let bw = 46.0;
        let start = w - bw * 3.0;
        for (i, (hit, icon)) in [
            (Hit::Minimize, "minus"),
            (
                Hit::Maximize,
                if self.maximized { "copy" } else { "square" },
            ),
            (Hit::Close, "x"),
        ]
        .into_iter()
        .enumerate()
        {
            let x = start + i as f32 * bw;
            let on = self.hover == Some(hit);
            let close = hit == Hit::Close;
            if on {
                c.fill(
                    x,
                    0.0,
                    bw,
                    TOP - 1.0,
                    0.0,
                    if close { rgb(0xE81123) } else { rgb(t.raised) },
                );
            }
            let col = if on && close {
                rgb(0xFFFFFF)
            } else {
                rgb(t.ink)
            };
            c.icon(
                icon,
                x + bw / 2.0,
                TOP / 2.0,
                if icon == "square" { 13.0 } else { 16.0 },
                col,
                1.8,
            );
            self.hits.push((Rect::new(x, 0.0, bw, TOP - 1.0), hit));
        }

        let mut x = start - 12.0;
        let sw = c.width(MED, "Search", 13.0) + 100.0;
        x -= sw;
        let hov = self.hover == Some(Hit::Search);
        c.fill(
            x,
            9.0,
            sw,
            30.0,
            6.0,
            rgb(if hov { t.raised } else { t.paper }),
        );
        c.stroke(x, 9.0, sw, 30.0, 6.0, 1.0, rgb(t.line));
        c.icon("search", x + 20.0, 24.0, 15.0, rgb(t.ink2), 2.0);
        c.text(MED, "Search", x + 36.0, 29.0, 13.0, rgb(t.ink));
        c.text_right(MONO, "Ctrl K", x + sw - 10.0, 28.0, 10.5, rgb(t.ink3));
        self.hits.push((Rect::new(x, 9.0, sw, 30.0), Hit::Search));

        x -= 8.0 + 34.0;
        if self.wow_on {
            x -= 8.0 + 62.0;
            let hov = self.hover == Some(Hit::WowPanel);
            c.fill(
                x,
                9.0,
                62.0,
                30.0,
                6.0,
                rgb(if hov { t.raised } else { t.paper }),
            );
            c.stroke(x, 9.0, 62.0, 30.0, 6.0, 1.0, rgb(t.line));
            c.icon("game/spell-book", x + 15.0, 24.0, 15.0, rgb(t.ink), 2.0);
            c.text(MED, "WoW", x + 28.0, 29.0, 13.0, rgb(t.ink));
            self.hits
                .push((Rect::new(x, 9.0, 62.0, 30.0), Hit::WowPanel));
        }
        let hov = self.hover == Some(Hit::Theme);
        c.fill(
            x,
            9.0,
            34.0,
            30.0,
            6.0,
            rgb(if hov { t.raised } else { t.paper }),
        );
        c.stroke(x, 9.0, 34.0, 30.0, 6.0, 1.0, rgb(t.line));
        c.icon(
            if self.dark { "sun" } else { "moon" },
            x + 17.0,
            24.0,
            16.0,
            rgb(t.ink),
            2.0,
        );
        self.hits.push((Rect::new(x, 9.0, 34.0, 30.0), Hit::Theme));

        x -= 8.0 + 34.0;
        let hov = self.hover == Some(Hit::Settings);
        let on = matches!(self.modal, Some(Modal::Settings));
        c.fill(
            x,
            9.0,
            34.0,
            30.0,
            6.0,
            rgb(if on {
                t.ink
            } else if hov {
                t.raised
            } else {
                t.paper
            }),
        );
        if !on {
            c.stroke(x, 9.0, 34.0, 30.0, 6.0, 1.0, rgb(t.line));
        }
        c.icon(
            "settings",
            x + 17.0,
            24.0,
            16.0,
            rgb(if on { t.paper } else { t.ink }),
            2.0,
        );
        self.hits
            .push((Rect::new(x, 9.0, 34.0, 30.0), Hit::Settings));

        for (label, icon, hit, on) in [
            ("Diagnostics", "cpu", Hit::Diagnostics, self.drawer),
            (
                "Library",
                "library",
                Hit::Library,
                self.view == View::Library,
            ),
        ] {
            let bw = c.width(MED, label, 13.0) + 50.0;
            x -= 8.0 + bw;
            let hov = self.hover == Some(hit);
            c.fill(
                x,
                9.0,
                bw,
                30.0,
                6.0,
                rgb(if on {
                    t.ink
                } else if hov {
                    t.raised
                } else {
                    t.paper
                }),
            );
            if !on {
                c.stroke(x, 9.0, bw, 30.0, 6.0, 1.0, rgb(t.line));
            }
            c.icon(
                icon,
                x + 20.0,
                24.0,
                15.0,
                rgb(if on { t.paper } else { t.ink }),
                2.0,
            );
            c.text(
                MED,
                label,
                x + 36.0,
                29.0,
                13.0,
                rgb(if on { t.paper } else { t.ink }),
            );
            self.hits.push((Rect::new(x, 9.0, bw, 30.0), hit));
        }

        // What the hardware reports is cobalt; what is wrong is vermilion.
        let (text, good) = match (&self.state, self.online) {
            (Some(s), true) if s.connected => (
                format!(
                    "293SV3  connected  {}",
                    if w >= 1280.0 {
                        s.firmware.clone().unwrap_or_default()
                    } else {
                        String::new()
                    }
                )
                .trim_end()
                .to_owned(),
                true,
            ),
            (Some(_), true) => ("293SV3  not found: plug it in".to_owned(), false),
            (None, true) => ("asking the daemon...".to_owned(), true),
            _ => ("daemon not running".to_owned(), false),
        };
        let sw = c.width(MONO, &text, 11.0);
        x -= sw + 34.0;
        if x > 330.0 {
            c.circle(x, 24.0, 4.0, rgb(if good { t.blue } else { t.red }));
            c.text(
                MONO,
                &text,
                x + 12.0,
                28.0,
                11.0,
                rgb(if good { t.blue } else { t.red }),
            );
        }
    }

    // ---- profiles ----

    fn profiles_row(&mut self, c: &mut Canvas<'_>, t: &Th, sheet_w: f32) {
        let y = TOP;
        let rowh = 104.0;
        c.fill(0.0, y, sheet_w, rowh, 0.0, rgb(t.panel));
        c.fill(0.0, y + rowh - 1.0, sheet_w, 1.0, 0.0, rgb(t.line));
        let names = self.names();
        let (ch, cw) = (76.0, 188.0);
        let room = sheet_w - 48.0 - 76.0 - 12.0;
        let fit = ((room / (cw + 12.0)) as usize).max(1);
        let total = names.len();
        let shown = if total <= fit {
            total
        } else {
            fit.saturating_sub(1).max(1)
        };
        let active_i = names.iter().position(|n| *n == self.active).unwrap_or(0);
        let mut order: Vec<usize> = (0..shown).collect();
        if active_i >= shown && !order.is_empty() {
            order.pop();
            order.push(active_i);
        }
        let mut x = 24.0;
        for &i in &order {
            let name = names[i].clone();
            let Some(profile) = self.config.profiles.get(&name).cloned() else {
                continue;
            };
            let active = name == self.active;
            let hov = self.hover == Some(Hit::Profile(i));
            let cy = y + 14.0;
            c.fill(
                x,
                cy,
                cw,
                ch,
                8.0,
                rgb(if active || hov { t.raised } else { t.panel }),
            );
            c.stroke(
                x,
                cy,
                cw,
                ch,
                8.0,
                if active { 2.0 } else { 1.0 },
                rgb(if active { t.red } else { t.line }),
            );
            mini_deck(c, t, &profile, x + 12.0, cy + 19.0, 6.0);
            let label = c.fit(BOLD, &name, 15.5, cw - 82.0);
            c.text(BOLD, &label, x + 72.0, cy + 32.0, 15.5, rgb(t.ink));
            let (rule, col) = match &profile.rule {
                Some(r) => (r.clone(), t.blue),
                None => ("manual".to_owned(), t.ink3),
            };
            let rule = c.fit(MONO, &rule, 10.5, cw - 82.0);
            c.text(MONO, &rule, x + 72.0, cy + 52.0, 10.5, rgb(col));
            if profile.policy.is_some() {
                c.icon(
                    "shield-half",
                    x + cw - 18.0,
                    cy + 18.0,
                    14.0,
                    rgb(t.ink2),
                    2.0,
                );
            }
            if self.focus == Focus::Profiles && self.keyboard && active {
                c.stroke(x - 4.0, cy - 4.0, cw + 8.0, ch + 8.0, 11.0, 2.0, rgb(t.ink));
            }
            self.hits.push((Rect::new(x, cy, cw, ch), Hit::Profile(i)));
            x += cw + 12.0;
        }
        if total > shown {
            let hov = self.hover == Some(Hit::MoreProfiles);
            c.stroke(
                x,
                y + 14.0,
                76.0,
                ch,
                8.0,
                1.0,
                rgb(if hov { t.ink2 } else { t.line }),
            );
            c.icon("chevron-down", x + 38.0, y + 40.0, 18.0, rgb(t.ink2), 2.0);
            c.text_center(
                UI,
                &format!("{} more", total - shown),
                x + 38.0,
                y + 66.0,
                12.0,
                rgb(t.ink2),
            );
            self.hits
                .push((Rect::new(x, y + 14.0, 76.0, ch), Hit::MoreProfiles));
            x += 76.0 + 12.0;
        }
        let hov = self.hover == Some(Hit::NewProfile);
        c.stroke(
            x,
            y + 14.0,
            76.0,
            ch,
            8.0,
            1.0,
            rgb(if hov { t.ink2 } else { t.line }),
        );
        c.icon("plus", x + 38.0, y + 40.0, 18.0, rgb(t.ink2), 2.0);
        c.text_center(UI, "New", x + 38.0, y + 66.0, 12.0, rgb(t.ink2));
        self.hits
            .push((Rect::new(x, y + 14.0, 76.0, ch), Hit::NewProfile));
    }

    // ---- the deck mirror ----

    fn sheet(&mut self, c: &mut Canvas<'_>, t: &Th, sheet_w: f32) {
        let top = TOP + 104.0;
        let (sx, sy, sw, sh) = (0.0, top, sheet_w, self.h - top);
        let mut gy = sy + 8.0;
        while gy < sy + sh {
            let mut gx = sx + 8.0;
            while gx < sx + sw {
                c.fill(gx, gy, 1.5, 1.5, 0.75, rgb(t.dot));
                gx += 24.0;
            }
            gy += 24.0;
        }
        if !self.loaded || self.profile().is_none() {
            let msg = if self.online {
                "Waiting for the daemon's answer..."
            } else {
                "The daemon (sdd.exe) is not running and could not be started."
            };
            c.text_center(MED, msg, sx + sw / 2.0, sy + sh / 2.0, 16.0, rgb(t.ink2));
            return;
        }
        let ruler = 40.0;
        let avail_w = sw - ruler - 56.0;
        let avail_h = sh - ruler - 130.0;
        let k_w = avail_w / (5.0 + 4.0 * 0.11 + 0.9 + 0.84 + 0.4);
        let k_h = avail_h / (3.0 + 2.0 * 0.11 + 0.5);
        let k = k_w.min(k_h).clamp(48.0, 124.0);
        let g = k * 0.11;
        let pad = k * 0.34;
        let grid_w = 5.0 * k + 4.0 * g;
        let strip_k = k * 0.84;
        let body_w = pad + grid_w + g * 2.0 + k * 0.28 + strip_k + pad;
        let body_h = pad + 3.0 * k + 2.0 * g + pad + k * 0.28;
        let bx = sx + ruler + (sw - ruler - body_w) / 2.0;
        let by = sy + ruler + 18.0;
        let (ox, oy) = (bx + pad, by + pad);

        let focus_key = match self.hover {
            Some(Hit::Key(i)) => (i, false),
            _ => (self.selected, true),
        };
        let (hot_row, hot_col, choice) =
            MODEL_293SV3.cell(focus_key.0).map_or((9, 9, true), |cell| {
                (cell.position.row, cell.position.column, focus_key.1)
            });
        let ruler_col = |is_choice: bool| rgb(if is_choice { t.red } else { t.blue });
        for col in 0..=STRIP_COLUMN {
            let cx = if col < 5 {
                ox + col as f32 * (k + g) + k / 2.0
            } else {
                ox + grid_w + g * 2.0 + k * 0.28 + strip_k / 2.0
            };
            let label = if col < 5 {
                (col + 1).to_string()
            } else {
                "strip".to_owned()
            };
            let hot = col == hot_col;
            c.text_center(
                MONO,
                &label,
                cx,
                by - 14.0,
                11.0,
                if hot { ruler_col(choice) } else { rgb(t.ink3) },
            );
            c.fill(
                cx - 0.5,
                by - 10.0,
                1.0,
                6.0,
                0.0,
                if hot { ruler_col(choice) } else { rgb(t.line) },
            );
        }
        for row in 0..3 {
            let cy = oy + row as f32 * (k + g) + k / 2.0;
            let hot = row == hot_row;
            c.text_right(
                MONO,
                &(row + 1).to_string(),
                bx - 16.0,
                cy + 4.0,
                11.0,
                if hot { ruler_col(choice) } else { rgb(t.ink3) },
            );
            c.fill(
                bx - 12.0,
                cy - 0.5,
                6.0,
                1.0,
                0.0,
                if hot { ruler_col(choice) } else { rgb(t.line) },
            );
        }

        c.fill(bx, by + 6.0, body_w, body_h, k * 0.2, rgba(0x000000, 0.10));
        c.fill(bx, by, body_w, body_h, k * 0.2, rgb(t.body));
        if self.dark {
            c.stroke(bx, by, body_w, body_h, k * 0.2, 1.0, rgb(0x4A463B));
        }
        c.text(
            MONO,
            "293SV3",
            bx + pad,
            by + body_h - k * 0.09,
            11.0,
            rgb(0x8F8A7C),
        );
        c.fill(
            bx + pad + 56.0,
            by + body_h - k * 0.09 - 4.0,
            grid_w - 56.0,
            1.0,
            0.0,
            rgb(0x3A372F),
        );
        let strip_x = ox + grid_w + g * 2.0 + k * 0.28;
        let dx = ox + grid_w + g + k * 0.14;
        let mut dy = oy;
        while dy < oy + 3.0 * k + 2.0 * g {
            c.fill(dx - 0.5, dy, 1.0, 4.0, 0.0, rgb(t.blue));
            dy += 8.0;
        }
        for cell in MODEL_293SV3.cells() {
            let (col, row) = (cell.position.column as f32, cell.position.row as f32);
            let (x, y, size) = if cell.side {
                (strip_x, oy + row * (k + g) + (k - strip_k) / 2.0, strip_k)
            } else {
                (ox + col * (k + g), oy + row * (k + g), k)
            };
            self.key(c, t, cell.logical, x, y, size);
            self.hits
                .push((Rect::new(x, y, size, size), Hit::Key(cell.logical)));
        }

        let cy = by + body_h + 26.0;
        let blue = rgb(t.blue);
        for (x0, wd, label) in [(ox, k, "95 px"), (strip_x, strip_k, "80 px, display only")] {
            c.fill(x0, cy, wd, 1.0, 0.0, blue);
            c.fill(x0, cy - 4.0, 1.0, 9.0, 0.0, blue);
            c.fill(x0 + wd - 1.0, cy - 4.0, 1.0, 9.0, 0.0, blue);
            let mid = if label.starts_with("80") {
                x0 + wd / 2.0 - 20.0
            } else {
                x0 + wd / 2.0
            };
            c.text_center(MONO, label, mid, cy + 18.0, 11.0, blue);
        }
        let shown = match self.hover {
            Some(Hit::Key(i)) => i,
            _ => self.selected,
        };
        if let Some(cell) = MODEL_293SV3.cell(shown) {
            let input = (1u8..=18)
                .find(|id| MODEL_293SV3.logical_from_input(*id) == Some(cell.logical))
                .map_or("none".to_owned(), |v| v.to_string());
            let line = format!(
                "key {}   row {}  column {}   output id {}   input id {}   {} x {} px",
                cell.logical + 1,
                cell.position.row + 1,
                cell.position.column + 1,
                cell.output_id,
                input,
                cell.size.width,
                cell.size.height
            );
            c.text(MONO, &line, bx, cy + 54.0, 12.0, rgb(t.blue));
        }
        if self.focus == Focus::Deck && self.keyboard {
            c.text(
                UI,
                "Arrow keys move between keys. Tab changes zone.",
                bx,
                cy + 78.0,
                12.0,
                rgb(t.ink3),
            );
        }
    }

    /// What one key shows: its face, or the dark empty cell.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn paint_face(
        &mut self,
        c: &mut Canvas<'_>,
        face: Option<&Face>,
        label: &str,
        image: &str,
        x: f32,
        y: f32,
        size: f32,
        hint: bool,
        badge: bool,
    ) {
        let r = size * 0.07;
        match face {
            Some(Face::Icon { name, style, tone }) => {
                crate::faces::draw_icon_face(c, name, *style, tone_rgb(tone), label, x, y, size)
            }
            Some(f @ (Face::Image | Face::Motion { .. })) => {
                if self.thumb(image).is_some() {
                    if let Some(Some(pm)) = self.thumbs.get(image) {
                        c.blit(pm, x, y, size, r);
                    }
                } else {
                    c.fill(x, y, size, size, r, rgb(0x2C2A22));
                    c.icon(
                        "image",
                        x + size / 2.0,
                        y + size / 2.0,
                        size * 0.3,
                        rgb(0x8F8A7C),
                        1.8,
                    );
                }
                if badge && matches!(f, Face::Motion { .. }) {
                    let b = (size * 0.24).clamp(14.0, 22.0);
                    c.fill(x + 4.0, y + 4.0, b, b, b * 0.3, rgba(0x000000, 0.6));
                    c.icon(
                        "film",
                        x + 4.0 + b / 2.0,
                        y + 4.0 + b / 2.0,
                        b * 0.62,
                        rgb(0xFFFFFF),
                        2.0,
                    );
                }
            }
            Some(Face::Widget { widget, text }) => {
                c.fill(x, y, size, size, r, rgb(0x1B1A17));
                let (big, small) = match widget {
                    WidgetKind::Clock => ("clock".to_owned(), "Clock"),
                    WidgetKind::Date => ("date".to_owned(), "Date"),
                    WidgetKind::Text => (
                        if text.is_empty() {
                            "text".to_owned()
                        } else {
                            text.clone()
                        },
                        "Text",
                    ),
                };
                let fs = (size * 0.22).max(12.0);
                let big = c.fit(MONO, &big, fs, size - 8.0);
                c.text_center(
                    MONO,
                    &big,
                    x + size / 2.0,
                    y + size / 2.0 + fs * 0.12,
                    fs,
                    rgb(0xF2EEE3),
                );
                c.text_center(
                    UI,
                    small,
                    x + size / 2.0,
                    y + size - size * 0.12,
                    size * 0.115,
                    rgba(0xF2EEE3, 0.6),
                );
            }
            None => {
                c.fill(x, y, size, size, r, rgb(0x16150F));
                c.stroke(x, y, size, size, r, 1.0, rgb(0x2C2A22));
                if hint {
                    c.icon(
                        "plus",
                        x + size / 2.0,
                        y + size / 2.0,
                        size * 0.22,
                        rgb(0x6B6759),
                        2.0,
                    );
                }
            }
        }
    }

    fn key(&mut self, c: &mut Canvas<'_>, t: &Th, logical: usize, x: f32, y: f32, size: f32) {
        let hov = self.hover == Some(Hit::Key(logical));
        let chosen = self.selected == logical;
        let r = size * 0.07;
        let slot = self.slot_at(logical).cloned();
        match &slot {
            Some(s) => {
                let (face, label, image) = if chosen && self.alt_shown() {
                    s.alt
                        .as_ref()
                        .map_or((s.face.clone(), s.label.clone(), s.image.clone()), |a| {
                            (a.face.clone(), a.label.clone(), a.image.clone())
                        })
                } else {
                    (s.face.clone(), s.label.clone(), s.image.clone())
                };
                self.paint_face(
                    c,
                    Some(&face),
                    &label,
                    &image,
                    x,
                    y,
                    size,
                    hov || chosen,
                    true,
                );
            }
            None => self.paint_face(c, None, "", "", x, y, size, hov || chosen, false),
        }
        if self.pressed.contains(&logical) {
            c.stroke(
                x - 2.0,
                y - 2.0,
                size + 4.0,
                size + 4.0,
                r + 2.0,
                3.0,
                rgb(t.blue),
            );
        }
        if hov && !chosen {
            c.stroke(
                x - 3.0,
                y - 3.0,
                size + 6.0,
                size + 6.0,
                r + 3.0,
                1.5,
                rgb(t.blue),
            );
        }
        if chosen {
            let (m, l, wd) = (5.0, size * 0.2, 3.0);
            let red = rgb(t.red);
            for &(cx, cy, sx, sy) in &[
                (x - m, y - m, 1.0, 1.0),
                (x + size + m, y - m, -1.0, 1.0),
                (x - m, y + size + m, 1.0, -1.0),
                (x + size + m, y + size + m, -1.0, -1.0),
            ] {
                c.line(cx, cy, cx + sx * l, cy, wd, red);
                c.line(cx, cy, cx, cy + sy * l, wd, red);
            }
        }
    }

    // ---- the inspector ----

    fn inspector(&mut self, c: &mut Canvas<'_>, t: &Th, x: f32, y: f32, w: f32, h: f32) {
        c.fill(x, y, w, h, 0.0, rgb(t.panel));
        c.fill(x, y, 1.0, h, 0.0, rgb(t.line));
        if self.drawer {
            self.diagnostics(c, t, x, y, w, h);
            return;
        }
        if !self.loaded || self.profile().is_none() {
            return;
        }
        let px = x + 28.0;
        let inner = w - 56.0;
        let head = 120.0;
        let top = y + head;
        let mut cy = top - self.scroll;
        let slot = self.slot().cloned();
        let first_hit = self.hits.len();

        cy = self.face_section(c, t, px, inner, cy, slot.as_ref());
        if slot.is_some() {
            cy = self.states_section(c, t, px, inner, cy);
            cy = self.steps_section(c, t, px, inner, cy);
        }
        cy = self.profile_section(c, t, px, inner, cy);
        self.content_h = cy + self.scroll - top + 40.0;
        // Only what is visible between the header and the footer can be clicked.
        let (lo, hi) = (top, y + h - 38.0);
        let visible: Vec<_> = self
            .hits
            .split_off(first_hit)
            .into_iter()
            .filter(|(r, _)| r.y + r.h > lo && r.y < hi)
            .collect();
        self.hits.extend(visible);

        // Header and footer are drawn last so scrolled content slides under them.
        c.fill(x + 1.0, y, w - 1.0, head, 0.0, rgb(t.panel));
        c.fill(x + 1.0, y + head - 1.0, w - 1.0, 1.0, 0.0, rgb(t.line));
        self.hits.push((Rect::new(x, y, w, head), Hit::Inert));
        c.text(
            MONO,
            &format!("{:02}", self.selected + 1),
            px,
            y + 70.0,
            52.0,
            rgb(t.red),
        );
        if let Some(cell) = MODEL_293SV3.cell(self.selected) {
            let name = slot.as_ref().map_or("Empty", |s| {
                if s.label.is_empty() {
                    "Key"
                } else {
                    s.label.as_str()
                }
            });
            let name = c.fit(BOLD, name, 22.0, inner - 92.0 - 72.0);
            c.text(BOLD, &name, px + 92.0, y + 44.0, 22.0, rgb(t.ink));
            c.text(
                MONO,
                &format!(
                    "row {}  column {}",
                    cell.position.row + 1,
                    cell.position.column + 1
                ),
                px + 92.0,
                y + 64.0,
                11.5,
                rgb(t.blue),
            );
            c.text(
                MONO,
                &format!(
                    "out {}   {} x {} px",
                    cell.output_id, cell.size.width, cell.size.height
                ),
                px + 92.0,
                y + 82.0,
                11.5,
                rgb(t.blue),
            );
        }
        let preview = 64.0;
        match self.current() {
            Some((face, label, image)) => self.paint_face(
                c,
                Some(&face),
                &label,
                &image,
                px + inner - preview,
                y + 28.0,
                preview,
                false,
                true,
            ),
            None => self.paint_face(
                c,
                None,
                "",
                "",
                px + inner - preview,
                y + 28.0,
                preview,
                false,
                false,
            ),
        }
        c.fill(x + 1.0, y + h - 38.0, w - 1.0, 38.0, 0.0, rgb(t.panel));
        c.fill(x + 1.0, y + h - 38.0, w - 1.0, 1.0, 0.0, rgb(t.line));
        c.text(
            UI,
            "Every change is saved and sent to the deck.",
            px,
            y + h - 14.0,
            12.0,
            rgb(t.ink3),
        );
        let view = h - head - 38.0;
        if self.content_h > view {
            let th = (view * view / self.content_h).max(24.0);
            let ty = top + (view - th) * (self.scroll / (self.content_h - view).max(1.0));
            c.fill(x + w - 7.0, ty, 3.0, th, 1.5, rgb(t.line));
        }
    }

    fn face_section(
        &mut self,
        c: &mut Canvas<'_>,
        t: &Th,
        px: f32,
        inner: f32,
        mut cy: f32,
        slot: Option<&KeySlot>,
    ) -> f32 {
        c.text(BOLD, "Face", px, cy + 26.0, 15.0, rgb(t.ink));
        cy += 38.0;
        let kinds = [
            ("icon", "layout-grid"),
            ("image", "image"),
            ("motion", "film"),
            ("widget", "clock"),
        ];
        let seg_w = inner / 4.0;
        c.fill(px, cy, inner, 34.0, 8.0, rgb(t.paper));
        c.stroke(px, cy, inner, 34.0, 8.0, 1.0, rgb(t.line));
        for (i, (label, icon)) in kinds.iter().enumerate() {
            let sx = px + i as f32 * seg_w;
            let on = i == self.face_mode;
            let hov = self.hover == Some(Hit::FaceMode(i));
            if on {
                c.fill(sx + 3.0, cy + 3.0, seg_w - 6.0, 28.0, 6.0, rgb(t.ink));
            } else if hov {
                c.fill(sx + 3.0, cy + 3.0, seg_w - 6.0, 28.0, 6.0, rgb(t.raised));
            }
            let fg = rgb(if on { t.paper } else { t.ink });
            c.icon(icon, sx + 17.0, cy + 17.0, 14.0, fg, 2.0);
            c.text(MED, label, sx + 30.0, cy + 22.0, 12.0, fg);
            self.hits
                .push((Rect::new(sx, cy, seg_w, 34.0), Hit::FaceMode(i)));
        }
        cy += 34.0 + 14.0;
        let current = self.current();
        match self.face_mode {
            0 => {
                let mut bx = px;
                for (i, label) in ["Lucide", "Game icons"].iter().enumerate() {
                    bx += self.chip(c, t, bx, cy, label, i == self.pack, Hit::PickPack(i)) + 8.0;
                }
                cy += 36.0;
                c.text(UI, "Style", px, cy + 14.0, 12.0, rgb(t.ink3));
                let mut bx = px + 40.0;
                for (i, (label, st)) in [
                    ("Plain", IconStyle::Plain),
                    ("Arcane", IconStyle::Arcane),
                    ("Tactical", IconStyle::Tactical),
                ]
                .iter()
                .enumerate()
                {
                    bx +=
                        self.chip(c, t, bx, cy, label, self.style == *st, Hit::PickStyle(i)) + 6.0;
                }
                cy += 36.0;
                let list = icon_list(self.pack);
                let pages = list.len().div_ceil(ICONS_PER_PAGE).max(1);
                let cell = (inner - 5.0 * 8.0) / 6.0;
                let selected_icon = match &current {
                    Some((Face::Icon { name, .. }, _, _)) => Some(name.clone()),
                    _ => None,
                };
                for i in 0..ICONS_PER_PAGE {
                    let Some(name) = list.get(self.icon_page * ICONS_PER_PAGE + i) else {
                        break;
                    };
                    let (col, row) = ((i % 6) as f32, (i / 6) as f32);
                    let (ix, iy) = (px + col * (cell + 8.0), cy + row * (cell + 8.0));
                    let cur = selected_icon.as_deref() == Some(*name);
                    let hov = self.hover == Some(Hit::PickIcon(i));
                    c.fill(
                        ix,
                        iy,
                        cell,
                        cell,
                        8.0,
                        rgb(if hov || cur { t.raised } else { t.paper }),
                    );
                    c.stroke(
                        ix,
                        iy,
                        cell,
                        cell,
                        8.0,
                        if cur { 2.0 } else { 1.0 },
                        rgb(if cur { t.red } else { t.line }),
                    );
                    c.icon(
                        name,
                        ix + cell / 2.0,
                        iy + cell / 2.0,
                        cell * 0.56,
                        rgb(t.ink),
                        if self.pack == 0 { 1.9 } else { 1.0 },
                    );
                    self.hits
                        .push((Rect::new(ix, iy, cell, cell), Hit::PickIcon(i)));
                }
                cy += 3.0 * (cell + 8.0) + 2.0;
                let hov0 = self.hover == Some(Hit::IconPage(0));
                let hov1 = self.hover == Some(Hit::IconPage(1));
                c.icon(
                    "chevron-left",
                    px + 10.0,
                    cy + 12.0,
                    16.0,
                    rgb(if hov0 { t.red } else { t.ink2 }),
                    2.0,
                );
                self.hits
                    .push((Rect::new(px, cy, 24.0, 24.0), Hit::IconPage(0)));
                c.text_center(
                    UI,
                    &format!("{} / {}", self.icon_page + 1, pages),
                    px + inner / 2.0,
                    cy + 17.0,
                    12.0,
                    rgb(t.ink3),
                );
                c.icon(
                    "chevron-right",
                    px + inner - 10.0,
                    cy + 12.0,
                    16.0,
                    rgb(if hov1 { t.red } else { t.ink2 }),
                    2.0,
                );
                self.hits.push((
                    Rect::new(px + inner - 24.0, cy, 24.0, 24.0),
                    Hit::IconPage(1),
                ));
                cy += 34.0;
                if !self.mine.is_empty() {
                    c.text(UI, "Your images", px, cy + 12.0, 12.0, rgb(t.ink3));
                    cy += 20.0;
                    let mine = self.mine.clone();
                    let sz = 44.0;
                    for (i, path) in mine.iter().take(6).enumerate() {
                        let ix = px + i as f32 * (sz + 8.0);
                        let key = path.to_string_lossy().into_owned();
                        self.paint_face(c, Some(&Face::Image), "", &key, ix, cy, sz, false, false);
                        self.hits
                            .push((Rect::new(ix, cy, sz, sz), Hit::PickMine(i)));
                    }
                    cy += sz + 12.0;
                }
                c.text(UI, "Colour", px, cy + 14.0, 12.0, rgb(t.ink3));
                let tone = match &current {
                    Some((Face::Icon { tone, .. }, _, _)) => tone.clone(),
                    _ => String::new(),
                };
                for (i, hex) in TONES.iter().enumerate() {
                    let sx = px + 56.0 + i as f32 * 30.0;
                    let cur = tone.eq_ignore_ascii_case(hex);
                    c.circle(sx + 11.0, cy + 10.0, 11.0, rgb(tone_rgb(hex)));
                    c.stroke(
                        sx - 2.0,
                        cy - 3.0,
                        26.0,
                        26.0,
                        13.0,
                        if cur { 2.5 } else { 1.0 },
                        rgb(if cur { t.red } else { t.line }),
                    );
                    self.hits
                        .push((Rect::new(sx - 2.0, cy - 3.0, 26.0, 26.0), Hit::PickTone(i)));
                }
                cy += 36.0;
                let label = current.as_ref().map(|c| c.1.clone()).unwrap_or_default();
                c.text(UI, "Label", px, cy + 20.0, 12.0, rgb(t.ink3));
                self.input(
                    c,
                    t,
                    px + 48.0,
                    cy,
                    inner - 48.0,
                    Target::Label,
                    &label,
                    "shown under the icon",
                );
                cy += 44.0;
            }
            1 | 2 => {
                let motion = self.face_mode == 2;
                let hov = self.hover == Some(Hit::ChooseFile(usize::from(motion)));
                c.fill(
                    px,
                    cy,
                    inner,
                    96.0,
                    10.0,
                    rgb(if hov { t.raised } else { t.paper }),
                );
                let mut dx = px + 10.0;
                while dx < px + inner - 14.0 {
                    c.fill(dx, cy, 6.0, 1.5, 0.0, rgb(t.ink3));
                    c.fill(dx, cy + 94.5, 6.0, 1.5, 0.0, rgb(t.ink3));
                    dx += 11.0;
                }
                let mut dy = cy + 10.0;
                while dy < cy + 86.0 {
                    c.fill(px, dy, 1.5, 6.0, 0.0, rgb(t.ink3));
                    c.fill(px + inner - 1.5, dy, 1.5, 6.0, 0.0, rgb(t.ink3));
                    dy += 11.0;
                }
                c.icon(
                    if motion { "film" } else { "image" },
                    px + inner / 2.0,
                    cy + 30.0,
                    24.0,
                    rgb(t.ink2),
                    1.8,
                );
                c.text_center(
                    MED,
                    if motion {
                        "Choose a GIF, WebP, APNG or video"
                    } else {
                        "Choose a picture"
                    },
                    px + inner / 2.0,
                    cy + 60.0,
                    14.0,
                    rgb(t.ink),
                );
                c.text_center(
                    UI,
                    if motion {
                        "video is converted with ffmpeg"
                    } else {
                        "PNG, JPG, WebP, BMP, GIF"
                    },
                    px + inner / 2.0,
                    cy + 79.0,
                    12.0,
                    rgb(t.ink3),
                );
                self.hits.push((
                    Rect::new(px, cy, inner, 96.0),
                    Hit::ChooseFile(usize::from(motion)),
                ));
                cy += 96.0 + 14.0;
                let fit = match &current {
                    Some((Face::Motion { fit, .. }, _, _)) => *fit,
                    _ => self.fit,
                };
                c.text(UI, "Fit", px, cy + 18.0, 12.0, rgb(t.ink3));
                let mut bx = px + 34.0;
                for (i, (label, f)) in [
                    ("Cover", Fit::Cover),
                    ("Contain", Fit::Contain),
                    ("Stretch", Fit::Stretch),
                ]
                .iter()
                .enumerate()
                {
                    bx += self.chip(c, t, bx, cy, label, fit == *f, Hit::FitMode(i)) + 6.0;
                }
                cy += 36.0;
                if motion {
                    let fps = match &current {
                        Some((Face::Motion { fps, .. }, _, _)) => *fps,
                        _ => 10,
                    };
                    c.text(UI, "Speed", px, cy + 18.0, 12.0, rgb(t.ink3));
                    let mut bx = px + 46.0;
                    for (i, f) in [5u32, 10, 15, 30].iter().enumerate() {
                        bx += self.chip(c, t, bx, cy, &format!("{f} fps"), fps == *f, Hit::Fps(i))
                            + 6.0;
                    }
                    cy += 38.0;
                }
                for (i, line) in [
                    "Each frame is cut to 95 x 95 and kept under 10 240 bytes.",
                    "Up to 150 frames. A moving key needs the daemon running.",
                ]
                .iter()
                .enumerate()
                {
                    c.text(UI, line, px, cy + 12.0 + i as f32 * 16.0, 12.0, rgb(t.ink3));
                }
                cy += 44.0;
            }
            _ => {
                let (kind, text) = match &current {
                    Some((Face::Widget { widget, text }, _, _)) => (Some(*widget), text.clone()),
                    _ => (None, String::new()),
                };
                let mut bx = px;
                for (i, (label, k)) in [
                    ("Clock", WidgetKind::Clock),
                    ("Date", WidgetKind::Date),
                    ("Text", WidgetKind::Text),
                ]
                .iter()
                .enumerate()
                {
                    bx +=
                        self.chip(c, t, bx, cy, label, kind == Some(*k), Hit::WidgetKind(i)) + 8.0;
                }
                cy += 38.0;
                if kind == Some(WidgetKind::Text) {
                    c.text(UI, "Text", px, cy + 20.0, 12.0, rgb(t.ink3));
                    self.input(
                        c,
                        t,
                        px + 40.0,
                        cy,
                        inner - 40.0,
                        Target::Widget,
                        &text,
                        "what the key says",
                    );
                    cy += 44.0;
                } else {
                    c.text(
                        UI,
                        "Drawn by the daemon and redrawn when it changes.",
                        px,
                        cy + 12.0,
                        12.0,
                        rgb(t.ink3),
                    );
                    cy += 28.0;
                }
            }
        }
        let _ = slot;
        cy
    }

    fn states_section(
        &mut self,
        c: &mut Canvas<'_>,
        t: &Th,
        px: f32,
        inner: f32,
        mut cy: f32,
    ) -> f32 {
        c.fill(px, cy, inner, 1.0, 0.0, rgb(t.line));
        cy += 26.0;
        c.text(BOLD, "States", px, cy, 15.0, rgb(t.ink));
        let has_alt = self.slot().is_some_and(|s| s.alt.is_some());
        if has_alt {
            let on = self.hover == Some(Hit::RemoveState);
            c.text_right(
                MED,
                "Remove second state",
                px + inner,
                cy - 1.0,
                12.0,
                rgb(if on { t.red } else { t.ink2 }),
            );
            let tw = c.width(MED, "Remove second state", 12.0);
            self.hits.push((
                Rect::new(px + inner - tw, cy - 16.0, tw, 20.0),
                Hit::RemoveState,
            ));
            cy += 14.0;
            let mut bx = px;
            for (i, label) in ["First state", "Second state"].iter().enumerate() {
                bx += self.chip(c, t, bx, cy, label, self.state_idx == i, Hit::StateTab(i)) + 8.0;
            }
            cy += 36.0;
            c.text(
                UI,
                "Each press of the key switches between the two faces.",
                px,
                cy + 6.0,
                12.0,
                rgb(t.ink3),
            );
            cy += 24.0;
        } else {
            cy += 14.0;
            let bw = self.button(
                c,
                t,
                px,
                cy,
                "Add a second state",
                Some("plus"),
                Hit::AddState,
                false,
            );
            let _ = bw;
            cy += 40.0;
            c.text(
                UI,
                "For a key that toggles, like mute: a second face",
                px,
                cy + 4.0,
                12.0,
                rgb(t.ink3),
            );
            c.text(
                UI,
                "appears after each press.",
                px,
                cy + 20.0,
                12.0,
                rgb(t.ink3),
            );
            cy += 34.0;
        }
        cy
    }

    fn steps_section(
        &mut self,
        c: &mut Canvas<'_>,
        t: &Th,
        px: f32,
        inner: f32,
        mut cy: f32,
    ) -> f32 {
        cy += 6.0;
        c.fill(px, cy, inner, 1.0, 0.0, rgb(t.line));
        cy += 28.0;
        c.text(BOLD, "When", px, cy, 15.0, rgb(t.ink));
        let policy = self.policy();
        if policy.is_none() {
            let recording = self.capture == Some(Capture::Record);
            let label = if recording { "Stop" } else { "Record" };
            let rw = c.width(MED, label, 12.0) + 34.0;
            let on = self.hover == Some(Hit::RecordMacro);
            c.fill(
                px + inner - rw,
                cy - 17.0,
                rw,
                26.0,
                13.0,
                rgb(if on || recording { t.red } else { t.paper }),
            );
            c.stroke(
                px + inner - rw,
                cy - 17.0,
                rw,
                26.0,
                13.0,
                1.0,
                rgb(if on || recording { t.red } else { t.line }),
            );
            c.circle(
                px + inner - rw + 14.0,
                cy - 4.0,
                4.5,
                rgb(if on || recording { t.paper } else { t.red }),
            );
            c.text(
                MED,
                label,
                px + inner - rw + 25.0,
                cy,
                12.0,
                rgb(if on || recording { t.paper } else { t.ink }),
            );
            self.hits.push((
                Rect::new(px + inner - rw, cy - 17.0, rw, 26.0),
                Hit::RecordMacro,
            ));
        }
        cy += 16.0;
        let mut bx = px;
        for (i, label) in ["It is pressed", "It is released"].iter().enumerate() {
            bx += self.chip(c, t, bx, cy, label, self.chain == i, Hit::Chain(i)) + 8.0;
        }
        cy += 38.0;
        let steps = self.chain_actions();
        if steps.is_empty() {
            c.text(
                UI,
                "Nothing yet. Add a step below, or record.",
                px + 8.0,
                cy + 18.0,
                13.0,
                rgb(t.ink2),
            );
            cy += 40.0;
        }
        let trace_x = px + 12.0;
        let mut last_center = None;
        for (i, s) in steps.iter().enumerate() {
            let chosen = self.step == Some(i);
            let hov = self.hover == Some(Hit::Step(i));
            let ch = 52.0;
            let center = cy + ch / 2.0;
            if let Some(prev) = last_center {
                c.fill(trace_x - 1.0, prev, 2.0, center - prev, 0.0, rgb(t.ink));
            }
            last_center = Some(center);
            c.fill(
                px + 34.0,
                cy,
                inner - 34.0,
                ch,
                8.0,
                rgb(if chosen || hov { t.raised } else { t.paper }),
            );
            c.stroke(
                px + 34.0,
                cy,
                inner - 34.0,
                ch,
                8.0,
                if chosen { 2.0 } else { 1.0 },
                rgb(if chosen { t.red } else { t.line }),
            );
            c.circle(
                trace_x,
                center,
                8.0,
                rgb(if chosen { t.red } else { t.ink }),
            );
            c.text_center(
                MONO,
                &(i + 1).to_string(),
                trace_x,
                center + 3.5,
                10.0,
                rgb(t.paper),
            );
            c.icon(action_icon(s), px + 56.0, cy + 17.0, 13.0, rgb(t.ink3), 2.0);
            c.text(
                MONO,
                action_kind(s),
                px + 70.0,
                cy + 21.0,
                10.5,
                rgb(t.ink3),
            );
            let v = c.fit(UI, &action_value(s), 14.0, inner - 34.0 - 16.0 - 40.0);
            c.text(UI, &v, px + 50.0, cy + 41.0, 14.0, rgb(t.ink));
            let (dx, dy) = (px + inner - 30.0, cy + 14.0);
            let dhov = self.hover == Some(Hit::DeleteStep(i));
            c.icon(
                "x",
                dx + 10.0,
                dy + 10.0,
                14.0,
                rgb(if dhov { t.red } else { t.ink3 }),
                2.0,
            );
            self.hits
                .push((Rect::new(px + 34.0, cy, inner - 34.0, ch), Hit::Step(i)));
            self.hits
                .push((Rect::new(dx, dy, 20.0, 20.0), Hit::DeleteStep(i)));
            cy += ch + 10.0;
            if chosen {
                cy = self.step_editor(c, t, s, px, inner, cy);
            }
        }
        if self.capture.is_some() {
            c.fill(px, cy, inner, 40.0, 8.0, rgb(t.paper));
            c.stroke(px, cy, inner, 40.0, 8.0, 2.0, rgb(t.red));
            c.text_center(
                MED,
                "Press the combination now. Esc stops.",
                px + inner / 2.0,
                cy + 25.0,
                13.5,
                rgb(t.red),
            );
            cy += 50.0;
        }
        if let Some(Policy::OneInputPerPress) = policy {
            cy += 4.0;
            c.fill(px, cy, inner, 78.0, 8.0, rgb(t.paper));
            c.stroke(px, cy, inner, 78.0, 8.0, 1.0, rgb(t.line));
            c.icon("shield-half", px + 24.0, cy + 22.0, 16.0, rgb(t.ink), 2.0);
            c.text(
                BOLD,
                "One input per press",
                px + 44.0,
                cy + 27.0,
                13.5,
                rgb(t.ink),
            );
            c.text(
                UI,
                "This game limits automation: chains, waits",
                px + 16.0,
                cy + 47.0,
                12.0,
                rgb(t.ink2),
            );
            c.text(
                UI,
                "and repeats are blocked.",
                px + 16.0,
                cy + 63.0,
                12.0,
                rgb(t.ink2),
            );
            cy += 78.0;
        }
        cy += 6.0;
        c.text(UI, "Add a step", px, cy + 10.0, 12.0, rgb(t.ink3));
        cy += 22.0;
        let inputs = steps
            .iter()
            .filter(|a| !matches!(a, Action::KeyUp { .. }))
            .count();
        let (mut bx, mut by) = (px, cy);
        for (i, label) in [
            "Launch", "Hotkey", "Type", "Media", "URL", "Wait", "Hold", "Switch",
        ]
        .iter()
        .enumerate()
        {
            let allowed = match policy {
                Some(Policy::OneInputPerPress) => {
                    matches!(i, 1 | 6 | 2 | 3 | 4 | 0) && inputs == 0 && self.chain == 0
                        || (i == 6 && inputs == 0)
                }
                None => true,
            };
            let kw = c.width(MED, label, 13.0) + 24.0;
            if bx + kw > px + inner {
                bx = px;
                by += 38.0;
            }
            let hov = allowed && self.hover == Some(Hit::AddStep(i));
            c.fill(
                bx,
                by,
                kw,
                30.0,
                15.0,
                rgb(if hov { t.ink } else { t.paper }),
            );
            c.stroke(
                bx,
                by,
                kw,
                30.0,
                15.0,
                1.0,
                rgb(if hov { t.ink } else { t.line }),
            );
            c.text(
                MED,
                label,
                bx + 12.0,
                by + 20.0,
                13.0,
                rgb(if hov {
                    t.paper
                } else if allowed {
                    t.ink
                } else {
                    t.ink3
                }),
            );
            if allowed {
                self.hits
                    .push((Rect::new(bx, by, kw, 30.0), Hit::AddStep(i)));
            }
            bx += kw + 8.0;
        }
        by + 52.0
    }

    /// The controls for the value of the chosen step.
    fn step_editor(
        &mut self,
        c: &mut Canvas<'_>,
        t: &Th,
        step: &Action,
        px: f32,
        inner: f32,
        mut cy: f32,
    ) -> f32 {
        let x = px + 34.0;
        let w = inner - 34.0;
        match step {
            Action::Hotkey { .. } | Action::KeyDown { .. } | Action::KeyUp { .. } => {
                let capturing = self.capture == Some(Capture::Step);
                let hov = self.hover == Some(Hit::CaptureStep);
                c.fill(
                    x,
                    cy,
                    w,
                    34.0,
                    6.0,
                    rgb(if hov { t.raised } else { t.paper }),
                );
                c.stroke(
                    x,
                    cy,
                    w,
                    34.0,
                    6.0,
                    if capturing { 2.0 } else { 1.0 },
                    rgb(if capturing { t.red } else { t.line }),
                );
                let text = if capturing {
                    "Press the new combination..."
                } else {
                    "Click, then press the keys to change it"
                };
                c.text(
                    UI,
                    text,
                    x + 12.0,
                    cy + 22.0,
                    13.0,
                    rgb(if capturing { t.red } else { t.ink2 }),
                );
                self.hits
                    .push((Rect::new(x, cy, w, 34.0), Hit::CaptureStep));
                cy += 44.0;
            }
            Action::TypeText { text } => {
                let value = text.clone();
                self.input(c, t, x, cy, w, Target::Step, &value, "text to type");
                cy += 42.0;
            }
            Action::Url { url } => {
                let value = url.clone();
                self.input(c, t, x, cy, w, Target::Step, &value, "https://...");
                cy += 42.0;
            }
            Action::Launch { path, .. } => {
                let value = path.clone();
                self.input(
                    c,
                    t,
                    x,
                    cy,
                    w - 90.0,
                    Target::Step,
                    &value,
                    "program or file",
                );
                self.button(
                    c,
                    t,
                    x + w - 84.0,
                    cy + 1.0,
                    "Browse",
                    None,
                    Hit::Browse,
                    false,
                );
                cy += 42.0;
            }
            Action::Media { key } => {
                let (mut bx, mut by) = (x, cy);
                for (i, k) in [
                    MediaKey::PlayPause,
                    MediaKey::Next,
                    MediaKey::Previous,
                    MediaKey::Stop,
                    MediaKey::Mute,
                    MediaKey::VolumeUp,
                    MediaKey::VolumeDown,
                ]
                .iter()
                .enumerate()
                {
                    let cw = c.width(MED, media_name(*k), 12.0) + 22.0;
                    if bx + cw > x + w {
                        bx = x;
                        by += 32.0;
                    }
                    bx += self.chip(c, t, bx, by, media_name(*k), *key == *k, Hit::Media(i)) + 6.0;
                }
                cy = by + 38.0;
            }
            Action::Wait { millis } => {
                let mut bx = x;
                for (label, d) in [("-100", -100_i64), ("-10", -10), ("+10", 10), ("+100", 100)] {
                    bx += self.chip(c, t, bx, cy, label, false, Hit::WaitDelta(d)) + 6.0;
                }
                c.text(
                    MONO,
                    &format!("{millis} ms"),
                    bx + 8.0,
                    cy + 18.0,
                    12.0,
                    rgb(t.ink),
                );
                cy += 38.0;
            }
            Action::SwitchProfile { name } => {
                let names = self.names();
                let (mut bx, mut by) = (x, cy);
                for (i, n) in names.iter().enumerate() {
                    if *n == self.active {
                        continue;
                    }
                    let cw = c.width(MED, n, 12.0) + 22.0;
                    if bx + cw > x + w {
                        bx = x;
                        by += 32.0;
                    }
                    bx += self.chip(c, t, bx, by, n, n == name, Hit::SwitchTo(i)) + 6.0;
                }
                cy = by + 38.0;
            }
        }
        cy
    }

    fn profile_section(
        &mut self,
        c: &mut Canvas<'_>,
        t: &Th,
        px: f32,
        inner: f32,
        mut cy: f32,
    ) -> f32 {
        cy += 4.0;
        c.fill(px, cy, inner, 1.0, 0.0, rgb(t.line));
        cy += 28.0;
        c.text(BOLD, "Profile settings", px, cy, 15.0, rgb(t.ink));
        cy += 14.0;
        let Some(p) = self.profile().cloned() else {
            return cy;
        };
        c.text(UI, "Name", px, cy + 20.0, 12.0, rgb(t.ink3));
        self.input(
            c,
            t,
            px + 96.0,
            cy,
            inner - 96.0,
            Target::ProfileName,
            &p.name,
            "profile name",
        );
        cy += 42.0;
        c.text(UI, "Switch when", px, cy + 20.0, 12.0, rgb(t.ink3));
        self.input(
            c,
            t,
            px + 96.0,
            cy,
            inner - 96.0,
            Target::Rule,
            p.rule.as_deref().unwrap_or(""),
            "program, e.g. Wow.exe",
        );
        cy += 40.0;
        c.text(
            UI,
            "is the focused program. Empty: only you switch it.",
            px + 96.0,
            cy + 4.0,
            11.5,
            rgb(t.ink3),
        );
        cy += 26.0;
        c.text(UI, "Brightness", px, cy + 18.0, 12.0, rgb(t.ink3));
        let mut bx = px + 96.0;
        for b in [25u8, 50, 75, 100] {
            bx += self.chip(
                c,
                t,
                bx,
                cy,
                &format!("{b}%"),
                p.brightness == b,
                Hit::Brightness(b),
            ) + 6.0;
        }
        cy += 38.0;
        c.text(UI, "Game rule", px, cy + 18.0, 12.0, rgb(t.ink3));
        self.chip(
            c,
            t,
            px + 96.0,
            cy,
            "One input per press",
            p.policy.is_some(),
            Hit::ProfileOpt(0),
        );
        cy += 42.0;
        let on = self.hover == Some(Hit::DeleteProfile);
        c.stroke(
            px,
            cy,
            150.0,
            30.0,
            6.0,
            1.0,
            rgb(if on { t.red } else { t.line }),
        );
        c.icon("x", px + 20.0, cy + 15.0, 14.0, rgb(t.red), 2.0);
        c.text(
            MED,
            "Delete profile",
            px + 34.0,
            cy + 20.0,
            13.0,
            rgb(t.red),
        );
        self.hits
            .push((Rect::new(px, cy, 150.0, 30.0), Hit::DeleteProfile));
        cy + 50.0
    }

    // ---- diagnostics ----

    fn diagnostics(&mut self, c: &mut Canvas<'_>, t: &Th, x: f32, y: f32, w: f32, h: f32) {
        let px = x + 28.0;
        let inner = w - 56.0;
        let hov = self.hover == Some(Hit::Back);
        c.icon(
            "arrow-left",
            px + 7.0,
            y + 39.0,
            14.0,
            rgb(if hov { t.red } else { t.ink2 }),
            2.0,
        );
        c.text(
            MED,
            "Back to key",
            px + 22.0,
            y + 44.0,
            13.0,
            rgb(if hov { t.red } else { t.ink2 }),
        );
        self.hits
            .push((Rect::new(px, y + 26.0, 120.0, 26.0), Hit::Back));
        c.text(BOLD, "Diagnostics", px, y + 84.0, 22.0, rgb(t.ink));
        c.text(
            UI,
            "What the deck reports, as it reports it.",
            px,
            y + 106.0,
            13.0,
            rgb(t.ink2),
        );
        let connected = self.state.as_ref().is_some_and(|s| s.connected);
        let firmware = self
            .state
            .as_ref()
            .and_then(|s| s.firmware.clone())
            .unwrap_or_else(|| "unknown".to_owned());
        let version = self
            .state
            .as_ref()
            .map_or("none".to_owned(), |s| format!("sdd {}", s.version));
        let rows = [
            (
                "Deck",
                if connected {
                    "connected".to_owned()
                } else {
                    "not found".to_owned()
                },
            ),
            (
                "USB",
                format!(
                    "{:04x}:{:04x}",
                    streamdock_core::model::VENDOR_ID,
                    streamdock_core::model::PRODUCT_ID_293SV3
                ),
            ),
            (
                "Interface",
                format!("0, usage page 0x{:04X}", streamdock_core::model::USAGE_PAGE),
            ),
            ("Firmware", firmware),
            (
                "Heartbeat",
                format!("every {} s", streamdock_core::HEARTBEAT_INTERVAL.as_secs()),
            ),
            (
                "Frame limit",
                format!("{} bytes per key", streamdock_core::MAX_JPEG_BYTES),
            ),
            ("Daemon", version),
        ];
        let rowh = if h < 820.0 { 30.0 } else { 34.0 };
        let mut cy = y + 134.0;
        for (k, v) in rows {
            c.fill(px, cy, inner, 1.0, 0.0, rgb(t.line));
            c.text(UI, k, px, cy + rowh - 11.0, 13.0, rgb(t.ink3));
            c.text_right(MONO, &v, px + inner, cy + rowh - 11.0, 12.0, rgb(t.blue));
            cy += rowh;
        }
        c.fill(px, cy, inner, 1.0, 0.0, rgb(t.line));
        cy += 30.0;
        c.text(BOLD, "Key test", px, cy, 15.0, rgb(t.ink));
        c.text(
            UI,
            "Press any key on the deck: it lights here, live.",
            px,
            cy + 19.0,
            12.5,
            rgb(t.ink2),
        );
        cy += 32.0;
        let (k, g) = (22.0, 4.0);
        for cell in MODEL_293SV3.cells() {
            let lit = self.pressed.contains(&cell.logical);
            let seen = self.last_key.is_some_and(|(i, _)| i == cell.logical);
            let (col, row) = (cell.position.column as f32, cell.position.row as f32);
            let fill = if lit {
                t.blue
            } else if seen {
                t.ink3
            } else {
                t.line
            };
            c.fill(
                px + col * (k + g) + if cell.side { 8.0 } else { 0.0 },
                cy + row * (k + g),
                k,
                k,
                4.0,
                rgb(fill),
            );
        }
        let last = match self.last_key {
            Some((i, Some(ms))) => format!("last: key {}, held {ms} ms", i + 1),
            Some((i, None)) => format!("last: key {}", i + 1),
            None => "no key pressed yet".to_owned(),
        };
        c.text(
            MONO,
            &last,
            px + 6.0 * (k + g) + 30.0,
            cy + 40.0,
            11.0,
            rgb(t.ink3),
        );
        cy += 3.0 * (k + g) + 14.0;
        c.text(UI, "Brightness", px, cy + 18.0, 13.0, rgb(t.ink3));
        let mut bx = px + 90.0;
        for b in [25u8, 50, 75, 100] {
            bx += self.chip(c, t, bx, cy, &format!("{b}%"), false, Hit::Brightness(b)) + 6.0;
        }
        cy += 36.0;
        let bw = self.button(c, t, px, cy, "Wake", Some("sun"), Hit::Wake, false);
        self.button(
            c,
            t,
            px + bw + 8.0,
            cy,
            "Sleep",
            Some("moon"),
            Hit::Sleep,
            false,
        );
        cy += 46.0;
        let bh = 128.0;
        c.fill(px, cy, inner, bh, 8.0, rgb(t.paper));
        c.stroke(px, cy, inner, bh, 8.0, 2.0, rgb(t.red));
        c.icon("hand", px + 28.0, cy + 24.0, 16.0, rgb(t.red), 2.0);
        c.text(BOLD, "Boot logo", px + 44.0, cy + 29.0, 15.0, rgb(t.ink));
        c.text(
            UI,
            "Replaces the splash shown at power-on. The deck",
            px + 16.0,
            cy + 52.0,
            12.0,
            rgb(t.ink2),
        );
        c.text(
            UI,
            "cannot read it back; you can only replace it again.",
            px + 16.0,
            cy + 68.0,
            12.0,
            rgb(t.ink2),
        );
        self.button(
            c,
            t,
            px + 16.0,
            cy + 82.0,
            "Choose an image...",
            Some("image"),
            Hit::BootLogoChoose,
            false,
        );
    }

    // ---- library ----

    fn library(&mut self, c: &mut Canvas<'_>, t: &Th) {
        let (w, h) = (self.w, self.h);
        let rail = 220.0;
        c.fill(0.0, TOP, rail, h - TOP, 0.0, rgb(t.panel));
        c.fill(rail, TOP, 1.0, h - TOP, 0.0, rgb(t.line));
        let hov = self.hover == Some(Hit::BackToDeck);
        c.icon(
            "arrow-left",
            36.0,
            TOP + 34.0,
            14.0,
            rgb(if hov { t.red } else { t.ink2 }),
            2.0,
        );
        c.text(
            MED,
            "Back to the deck",
            52.0,
            TOP + 39.0,
            13.0,
            rgb(if hov { t.red } else { t.ink2 }),
        );
        self.hits
            .push((Rect::new(24.0, TOP + 18.0, 170.0, 28.0), Hit::BackToDeck));
        c.text(BOLD, "Library", 28.0, TOP + 86.0, 24.0, rgb(t.ink));
        let mut y = TOP + 112.0;
        for (i, name) in CATEGORIES.iter().enumerate() {
            let on = i == self.lib_cat;
            let hov = self.hover == Some(Hit::LibCategory(i));
            if on || hov {
                c.fill(
                    12.0,
                    y,
                    rail - 24.0,
                    36.0,
                    8.0,
                    rgb(if on { t.paper } else { t.raised }),
                );
            }
            if on {
                c.fill(12.0, y + 8.0, 3.0, 20.0, 1.5, rgb(t.red));
            }
            c.text(
                if on { BOLD } else { MED },
                name,
                30.0,
                y + 24.0,
                14.5,
                rgb(t.ink),
            );
            self.hits
                .push((Rect::new(12.0, y, rail - 24.0, 36.0), Hit::LibCategory(i)));
            y += 40.0;
        }
        let x0 = rail + 36.0;
        let mut tx = x0;
        for (i, label) in ["Presets", "Icons"].iter().enumerate() {
            let on = i == self.lib_tab;
            let hov = self.hover == Some(Hit::LibTab(i));
            let tw = c.width(BOLD, label, 16.0) + 4.0;
            c.text(
                BOLD,
                label,
                tx,
                TOP + 56.0,
                16.0,
                rgb(if on || hov { t.ink } else { t.ink3 }),
            );
            if on {
                c.fill(tx, TOP + 66.0, tw, 3.0, 1.5, rgb(t.red));
            }
            self.hits.push((
                Rect::new(tx - 6.0, TOP + 32.0, tw + 12.0, 44.0),
                Hit::LibTab(i),
            ));
            tx += tw + 32.0;
        }
        let blurb = if self.lib_tab == 0 {
            "Finished profiles. Adding one copies it into your profiles; change it freely."
        } else {
            "Faces for your keys: what ships with the app, the three styles, and your own pictures."
        };
        c.text(UI, blurb, x0, TOP + 100.0, 13.0, rgb(t.ink2));
        let area_w = w - x0 - 36.0;
        let cols = if area_w > 900.0 { 3 } else { 2 };
        let gap = 18.0;
        let cw = (area_w - gap * (cols as f32 - 1.0)) / cols as f32;
        let ch = 250.0;
        let top = TOP + 124.0;
        if self.lib_tab == 0 {
            let mut n = 0usize;
            for (i, preset) in crate::presets::all().into_iter().enumerate() {
                if self.lib_cat != 0 && preset.cat != self.lib_cat {
                    continue;
                }
                let (cx, cy) = (
                    x0 + (n % cols) as f32 * (cw + gap),
                    top + (n / cols) as f32 * (ch + gap),
                );
                self.preset_card(c, t, i, &preset, cx, cy, cw, ch);
                n += 1;
            }
            if n == 0 {
                c.text(
                    UI,
                    "Nothing in this category yet.",
                    x0,
                    top + 30.0,
                    14.0,
                    rgb(t.ink3),
                );
            }
        } else {
            self.icons_tab(c, t, x0, top, area_w);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn preset_card(
        &mut self,
        c: &mut Canvas<'_>,
        t: &Th,
        i: usize,
        preset: &crate::presets::Preset,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    ) {
        c.fill(x, y, w, h, 10.0, rgb(t.panel));
        c.stroke(x, y, w, h, 10.0, 1.0, rgb(t.line));
        let (tw, th) = (w - 24.0, 92.0);
        c.fill(x + 12.0, y + 12.0, tw, th, 8.0, rgb(t.body));
        let k = ((tw - 40.0) / 7.2).min((th - 20.0) / 3.75).max(6.0);
        let dw = 5.0 * k * 1.25 + 0.6 * k + k;
        mini_deck(
            c,
            t,
            &preset.profile,
            x + 12.0 + (tw - dw) / 2.0,
            y + 12.0 + (th - 3.75 * k) / 2.0,
            k,
        );
        c.text(BOLD, preset.name, x + 16.0, y + 140.0, 16.0, rgb(t.ink));
        let lines = wrap(c, preset.blurb, 12.0, w - 32.0);
        for (j, l) in lines.iter().take(2).enumerate() {
            c.text(
                UI,
                l,
                x + 16.0,
                y + 160.0 + j as f32 * 15.0,
                12.0,
                rgb(t.ink2),
            );
        }
        let mut px = x + 16.0;
        if let Some(rule) = &preset.profile.rule {
            let label = format!("switches for {rule}");
            let cw = c.width(UI, &label, 11.5) + 18.0;
            c.fill(px, y + 198.0, cw, 22.0, 11.0, rgb(t.paper));
            c.stroke(px, y + 198.0, cw, 22.0, 11.0, 1.0, rgb(t.line));
            c.text(UI, &label, px + 9.0, y + 213.5, 11.5, rgb(t.blue));
            px += cw + 6.0;
        }
        if preset.profile.policy.is_some() && px + 130.0 < x + w {
            c.icon("shield-half", px + 12.0, y + 209.0, 12.0, rgb(t.ink2), 2.0);
            c.text(UI, "game rule", px + 22.0, y + 213.5, 11.5, rgb(t.ink2));
        }
        let hov = self.hover == Some(Hit::LibAdd(i));
        c.fill(
            x + w - 86.0,
            y + h - 36.0,
            70.0,
            26.0,
            6.0,
            rgb(if hov { t.red } else { t.ink }),
        );
        c.text_center(MED, "Add", x + w - 51.0, y + h - 18.0, 13.0, rgb(t.paper));
        self.hits.push((
            Rect::new(x + w - 86.0, y + h - 36.0, 70.0, 26.0),
            Hit::LibAdd(i),
        ));
    }

    fn icons_tab(&mut self, c: &mut Canvas<'_>, t: &Th, x0: f32, top: f32, area_w: f32) {
        let cw = (area_w - 18.0) / 2.0;
        // Styles: the same icons dressed three ways.
        c.fill(x0, top, area_w, 190.0, 10.0, rgb(t.panel));
        c.stroke(x0, top, area_w, 190.0, 10.0, 1.0, rgb(t.line));
        c.text(
            BOLD,
            "Three styles",
            x0 + 16.0,
            top + 30.0,
            16.0,
            rgb(t.ink),
        );
        c.text(UI, "Any icon can be Plain (flat), Arcane (fantasy ability) or Tactical (military stencil). Pick one in the key's Face.", x0 + 16.0, top + 50.0, 12.5, rgb(t.ink2));
        let samples = [
            ("game/crossed-swords", "#e5391f"),
            ("game/health-potion", "#2f6b4f"),
            ("game/pocket-radio", "#e8a317"),
            ("game/grenade", "#e5391f"),
        ];
        let sz = 84.0;
        for (si, style) in [IconStyle::Plain, IconStyle::Arcane, IconStyle::Tactical]
            .iter()
            .enumerate()
        {
            let gx = x0 + 16.0 + si as f32 * ((area_w - 32.0) / 3.0);
            for (j, (name, tone)) in samples.iter().enumerate() {
                let fs = (area_w - 32.0) / 3.0 - 8.0;
                let s = (fs / 4.0 - 6.0).min(sz);
                crate::faces::draw_icon_face(
                    c,
                    name,
                    *style,
                    tone_rgb(tone),
                    "",
                    gx + j as f32 * (s + 6.0),
                    top + 70.0,
                    s,
                );
            }
            c.text(
                MED,
                ["Plain", "Arcane", "Tactical"][si],
                gx,
                top + 70.0 + sz + 22.0,
                13.0,
                rgb(t.ink2),
            );
        }
        let ty = top + 208.0;
        for (i, (title, detail, names)) in [
            ("Lucide", "General symbols: media, devices, files, voice. ISC license.", icon_list(0).len()),
            ("Game icons", "Swords, potions, radios, grenades and more by Lorc and Delapouite. CC BY 3.0: the credit is in the app's notice.", icon_list(1).len()),
        ]
        .into_iter()
        .enumerate()
        {
            let cx = x0 + i as f32 * (cw + 18.0);
            c.fill(cx, ty, cw, 120.0, 10.0, rgb(t.panel));
            c.stroke(cx, ty, cw, 120.0, 10.0, 1.0, rgb(t.line));
            c.text(BOLD, title, cx + 16.0, ty + 30.0, 16.0, rgb(t.ink));
            c.text_right(MONO, &format!("{names} icons"), cx + cw - 16.0, ty + 30.0, 11.0, rgb(t.blue));
            for (j, l) in wrap(c, detail, 12.5, cw - 32.0).iter().take(3).enumerate() {
                c.text(UI, l, cx + 16.0, ty + 54.0 + j as f32 * 16.0, 12.5, rgb(t.ink2));
            }
        }
        let my = ty + 138.0;
        c.fill(x0, my, area_w, 150.0, 10.0, rgb(t.panel));
        c.stroke(x0, my, area_w, 150.0, 10.0, 1.0, rgb(t.line));
        c.text(BOLD, "Your images", x0 + 16.0, my + 30.0, 16.0, rgb(t.ink));
        c.text(UI, "Any picture you have the right to use, such as game icons you own. They are stored with your profiles.", x0 + 16.0, my + 50.0, 12.5, rgb(t.ink2));
        let mine = self.mine.clone();
        let sz = 52.0;
        for (i, path) in mine.iter().take(12).enumerate() {
            let key = path.to_string_lossy().into_owned();
            self.paint_face(
                c,
                Some(&Face::Image),
                "",
                &key,
                x0 + 16.0 + i as f32 * (sz + 8.0),
                my + 66.0,
                sz,
                false,
                false,
            );
        }
        if mine.is_empty() {
            c.text(
                UI,
                "Nothing imported yet.",
                x0 + 16.0,
                my + 100.0,
                13.0,
                rgb(t.ink3),
            );
        }
        let bw = c.width(MED, "Import pictures...", 13.0) + 50.0;
        self.button(
            c,
            t,
            x0 + area_w - bw - 16.0,
            my + 150.0 - 44.0,
            "Import pictures...",
            Some("folder-up"),
            Hit::LibImport,
            true,
        );
    }

    // ---- sheets and modals ----

    fn new_profile_sheet(&mut self, c: &mut Canvas<'_>, t: &Th) {
        let (w, h) = (self.w, self.h);
        c.fill(0.0, 0.0, w, h, 0.0, rgba(0x000000, 0.42));
        self.hits.push((Rect::new(0.0, 0.0, w, h), Hit::SheetClose));
        let (sw, sh) = (860.0_f32.min(w - 48.0), 620.0_f32.min(h - 48.0));
        let (sx, sy) = ((w - sw) / 2.0, (h - sh) / 2.0);
        c.fill(sx, sy, sw, sh, 14.0, rgb(t.raised));
        c.stroke(sx, sy, sw, sh, 14.0, 1.0, rgb(t.line));
        self.hits.push((Rect::new(sx, sy, sw, sh), Hit::Inert));
        let Some(sheet) = self.sheet.as_ref() else {
            return;
        };
        let (option, name, goal, errors) = (
            sheet.option,
            sheet.name.clone(),
            sheet.goal.clone(),
            sheet.errors.clone(),
        );
        c.text(BOLD, "New profile", sx + 28.0, sy + 48.0, 22.0, rgb(t.ink));
        let hov = self.hover == Some(Hit::SheetClose);
        c.icon(
            "x",
            sx + sw - 36.0,
            sy + 36.0,
            18.0,
            rgb(if hov { t.red } else { t.ink2 }),
            2.0,
        );
        self.hits.push((
            Rect::new(sx + sw - 56.0, sy + 18.0, 40.0, 36.0),
            Hit::SheetClose,
        ));
        let opts = [
            ("Blank", "Empty deck, key by key", "layout-grid"),
            ("From a preset", "Start from the library", "library"),
            ("With an AI", "Describe it, paste the brief", "sparkles"),
        ];
        let ow = (sw - 56.0 - 24.0) / 3.0;
        for (i, (title, sub, icon)) in opts.iter().enumerate() {
            let ox = sx + 28.0 + i as f32 * (ow + 12.0);
            let on = i == option;
            let hov = self.hover == Some(Hit::SheetOption(i));
            c.fill(
                ox,
                sy + 72.0,
                ow,
                76.0,
                10.0,
                rgb(if on || hov { t.paper } else { t.raised }),
            );
            c.stroke(
                ox,
                sy + 72.0,
                ow,
                76.0,
                10.0,
                if on { 2.0 } else { 1.0 },
                rgb(if on { t.red } else { t.line }),
            );
            c.icon(
                icon,
                ox + 30.0,
                sy + 110.0,
                22.0,
                rgb(if on { t.red } else { t.ink }),
                1.9,
            );
            c.text(BOLD, title, ox + 56.0, sy + 106.0, 15.0, rgb(t.ink));
            c.text(UI, sub, ox + 56.0, sy + 126.0, 12.0, rgb(t.ink2));
            self.hits
                .push((Rect::new(ox, sy + 72.0, ow, 76.0), Hit::SheetOption(i)));
        }
        let by = sy + 172.0;
        match option {
            2 => {
                let lw = 340.0;
                c.text(
                    BOLD,
                    "What is it for?",
                    sx + 28.0,
                    by + 14.0,
                    15.0,
                    rgb(t.ink),
                );
                let editing = self
                    .field
                    .as_ref()
                    .is_some_and(|f| f.target == Target::Goal)
                    || self.field.is_none();
                c.fill(sx + 28.0, by + 26.0, lw, 112.0, 8.0, rgb(t.paper));
                c.stroke(
                    sx + 28.0,
                    by + 26.0,
                    lw,
                    112.0,
                    8.0,
                    2.0,
                    rgb(if editing { t.red } else { t.line }),
                );
                self.hits.push((
                    Rect::new(sx + 28.0, by + 26.0, lw, 112.0),
                    Hit::Field(Target::Goal),
                ));
                if goal.is_empty() {
                    c.text(
                        UI,
                        "e.g. raid healing keys for World of",
                        sx + 42.0,
                        by + 54.0,
                        14.0,
                        rgb(t.ink3),
                    );
                    c.text(
                        UI,
                        "Warcraft, with a cooldown macro",
                        sx + 42.0,
                        by + 74.0,
                        14.0,
                        rgb(t.ink3),
                    );
                } else {
                    let lines = wrap(c, &goal, 14.0, lw - 28.0);
                    for (i, l) in lines.iter().take(4).enumerate() {
                        c.text(
                            UI,
                            l,
                            sx + 42.0,
                            by + 54.0 + i as f32 * 20.0,
                            14.0,
                            rgb(t.ink),
                        );
                    }
                    if let Some(last) = lines.iter().take(4).next_back() {
                        let lw2 = c.width(UI, last, 14.0);
                        c.fill(
                            sx + 42.0 + lw2 + 2.0,
                            by + 54.0 + (lines.len().min(4) as f32 - 1.0) * 20.0 - 14.0,
                            2.0,
                            18.0,
                            0.0,
                            rgb(t.red),
                        );
                    }
                }
                let mut ey = by + 160.0;
                if errors.is_empty() {
                    for l in [
                        "The brief carries the device layout, the allowed steps",
                        "and icons, two examples and the output rules.",
                        "Paste it into any AI chat, then bring its answer back here:",
                        "it is checked line by line before anything is added.",
                    ] {
                        c.text(UI, l, sx + 28.0, ey, 12.5, rgb(t.ink2));
                        ey += 17.0;
                    }
                } else {
                    c.text(
                        BOLD,
                        "The answer needs fixing",
                        sx + 28.0,
                        ey,
                        14.0,
                        rgb(t.red),
                    );
                    ey += 20.0;
                    for e in errors.iter().take(6) {
                        for (j, l) in wrap(c, e, 11.5, lw).iter().take(2).enumerate() {
                            c.text(MONO, l, sx + 28.0, ey + j as f32 * 14.0, 11.5, rgb(t.ink));
                        }
                        ey += 32.0;
                    }
                    if errors.len() > 6 {
                        c.text(
                            UI,
                            &format!("and {} more", errors.len() - 6),
                            sx + 28.0,
                            ey,
                            12.0,
                            rgb(t.ink3),
                        );
                    }
                }
                let bx = sx + 28.0 + lw + 28.0;
                let bw = sw - (bx - sx) - 28.0;
                c.text(BOLD, "Brief for your AI", bx, by + 14.0, 15.0, rgb(t.ink));
                c.fill(bx, by + 26.0, bw, 262.0, 8.0, rgb(t.body));
                let text = crate::brief::brief(&goal);
                for (i, line) in text.lines().take(13).enumerate() {
                    let l = c.fit(MONO, line, 11.5, bw - 28.0);
                    c.text(
                        MONO,
                        &l,
                        bx + 14.0,
                        by + 50.0 + i as f32 * 17.0,
                        11.5,
                        rgb(if i == 1 { 0xF7B928 } else { 0xCFC9B8 }),
                    );
                }
                c.text(
                    MONO,
                    &format!("... {} lines in all", text.lines().count()),
                    bx + 14.0,
                    by + 50.0 + 14.0 * 17.0 + 6.0,
                    11.5,
                    rgb(0x8F8A7C),
                );
                let by2 = by + 302.0;
                let mut bx2 = bx;
                bx2 += self.button(
                    c,
                    t,
                    bx2,
                    by2,
                    "Copy brief",
                    Some("clipboard-copy"),
                    Hit::CopyBrief,
                    true,
                ) + 8.0;
                if !errors.is_empty() {
                    self.button(
                        c,
                        t,
                        bx2,
                        by2,
                        "Copy fix request",
                        Some("clipboard-copy"),
                        Hit::CopyRepair,
                        false,
                    );
                }
                let by3 = by2 + 40.0;
                let w1 = self.button(
                    c,
                    t,
                    bx,
                    by3,
                    "Paste the answer",
                    Some("download"),
                    Hit::PasteAnswer,
                    false,
                );
                self.button(
                    c,
                    t,
                    bx + w1 + 8.0,
                    by3,
                    "From a file...",
                    Some("folder-up"),
                    Hit::ImportAnswer,
                    false,
                );
            }
            1 => {
                c.text(
                    UI,
                    "Pick a finished profile from the library, then change it.",
                    sx + 28.0,
                    by + 20.0,
                    14.0,
                    rgb(t.ink2),
                );
                self.button(
                    c,
                    t,
                    sx + 28.0,
                    by + 44.0,
                    "Open library",
                    Some("library"),
                    Hit::SheetCreate,
                    true,
                );
            }
            _ => {
                c.text(
                    UI,
                    "An empty profile: 15 keys and 3 status cells with no face.",
                    sx + 28.0,
                    by + 20.0,
                    14.0,
                    rgb(t.ink2),
                );
                c.text(UI, "Name", sx + 28.0, by + 66.0, 12.0, rgb(t.ink3));
                self.input(
                    c,
                    t,
                    sx + 76.0,
                    by + 46.0,
                    320.0,
                    Target::NewName,
                    &name,
                    "New profile",
                );
                self.button(
                    c,
                    t,
                    sx + 28.0,
                    by + 96.0,
                    "Create blank profile",
                    Some("plus"),
                    Hit::SheetCreate,
                    true,
                );
            }
        }
    }

    fn modal_box(&mut self, c: &mut Canvas<'_>, t: &Th) {
        let (w, h) = (self.w, self.h);
        c.fill(0.0, 0.0, w, h, 0.0, rgba(0x000000, 0.5));
        self.hits.push((Rect::new(0.0, 0.0, w, h), Hit::Inert));
        let tall = match self.modal {
            Some(Modal::Settings) => 486.0,
            Some(Modal::Wow { .. }) => 420.0,
            _ => 340.0,
        };
        let (bw, bh) = (520.0_f32.min(w - 48.0), tall);
        let (bx, by) = ((w - bw) / 2.0, (h - bh) / 2.0);
        c.fill(bx, by, bw, bh, 14.0, rgb(t.raised));
        c.stroke(bx, by, bw, bh, 14.0, 2.0, rgb(t.red));
        self.hits.push((Rect::new(bx, by, bw, bh), Hit::Inert));
        match self.modal.take() {
            Some(Modal::BootLogo { path, typed }) => {
                c.icon("hand", bx + 36.0, by + 38.0, 20.0, rgb(t.red), 2.0);
                c.text(
                    BOLD,
                    "Replace the boot logo?",
                    bx + 56.0,
                    by + 46.0,
                    20.0,
                    rgb(t.ink),
                );
                let file = path.as_ref().map_or("(no file)".to_owned(), |p| {
                    p.file_name().map_or(p.display().to_string(), |n| {
                        n.to_string_lossy().into_owned()
                    })
                });
                let shown = c.fit(MONO, &file, 12.0, bw - 56.0);
                c.text(MONO, &shown, bx + 28.0, by + 78.0, 12.0, rgb(t.blue));
                for (i, l) in [
                    "This writes the picture into the deck's own memory and",
                    "changes what it shows every time it powers on.",
                    "The deck cannot read the current logo back. If the picture",
                    "is wrong you can only replace it again. Do not unplug it",
                    "while it is sending.",
                ]
                .iter()
                .enumerate()
                {
                    c.text(
                        UI,
                        l,
                        bx + 28.0,
                        by + 108.0 + i as f32 * 18.0,
                        13.0,
                        rgb(t.ink2),
                    );
                }
                c.text(
                    UI,
                    "Type REPLACE to confirm",
                    bx + 28.0,
                    by + 216.0,
                    13.0,
                    rgb(t.ink),
                );
                self.input(
                    c,
                    t,
                    bx + 28.0,
                    by + 226.0,
                    200.0,
                    Target::Typed,
                    &typed,
                    "REPLACE",
                );
                let ready = typed == "REPLACE" && path.is_some();
                let hov = self.hover == Some(Hit::ModalConfirm);
                c.fill(
                    bx + 28.0,
                    by + 280.0,
                    190.0,
                    34.0,
                    6.0,
                    rgb(if ready {
                        if hov {
                            t.ink
                        } else {
                            t.red
                        }
                    } else {
                        t.line
                    }),
                );
                c.text_center(
                    MED,
                    "Replace boot logo",
                    bx + 28.0 + 95.0,
                    by + 302.0,
                    14.0,
                    rgb(if ready { 0xFFFFFF } else { t.ink3 }),
                );
                if ready {
                    self.hits.push((
                        Rect::new(bx + 28.0, by + 280.0, 190.0, 34.0),
                        Hit::ModalConfirm,
                    ));
                }
                self.button(
                    c,
                    t,
                    bx + 232.0,
                    by + 282.0,
                    "Cancel",
                    None,
                    Hit::ModalCancel,
                    false,
                );
                self.modal = Some(Modal::BootLogo { path, typed });
            }
            Some(Modal::Settings) => {
                c.text(BOLD, "Settings", bx + 28.0, by + 50.0, 20.0, rgb(t.ink));
                let rows = [
                    (
                        "Start the deck service when I sign in",
                        "Your profiles are on the deck as soon as the PC is on.",
                        self.auto_service,
                        Hit::AutoService,
                    ),
                    (
                        "Keep it in the tray when I sign in",
                        "Starts hidden by the clock. Click its icon to open the editor.",
                        self.auto_window,
                        Hit::AutoWindow,
                    ),
                    (
                        "Closing the window keeps it running",
                        "The X hides it in the tray. Off: the X quits the editor.",
                        self.close_to_tray,
                        Hit::CloseBehaviour,
                    ),
                ];
                let wow_sub = match &self.wow_status {
                    Some(status) if status.filled > 0 => format!(
                        "{} slot(s) in the game, saved {}. Open.",
                        status.filled,
                        crate::ui::when(status.updated)
                    ),
                    Some(status) => match status.available {
                        crate::wow_sync::Available::NoGame => {
                            "WoW Forever not found. Open to pick the folder.".to_owned()
                        }
                        crate::wow_sync::Available::NoData => {
                            "Addon installed; waiting for the game to save. Open.".to_owned()
                        }
                        crate::wow_sync::Available::Ready => {
                            "Nothing in the addon yet. Open.".to_owned()
                        }
                    },
                    None => "Drag spells from the game onto the deck. Open.".to_owned(),
                };
                let wow_row = (
                    "WoW Forever bridge",
                    wow_sub.as_str(),
                    self.wow_on,
                    Hit::WowToggle,
                );
                for (i, (title, sub, on, hit)) in rows.into_iter().chain([wow_row]).enumerate() {
                    let ry = by + 76.0 + i as f32 * 66.0;
                    let hov = self.hover == Some(hit);
                    if hov {
                        c.fill(bx + 16.0, ry, bw - 32.0, 58.0, 8.0, rgb(t.paper));
                    }
                    c.text(MED, title, bx + 28.0, ry + 25.0, 14.0, rgb(t.ink));
                    c.text(UI, sub, bx + 28.0, ry + 45.0, 12.0, rgb(t.ink3));
                    let sx = bx + bw - 28.0 - 44.0;
                    c.fill(
                        sx,
                        ry + 17.0,
                        44.0,
                        24.0,
                        12.0,
                        rgb(if on { t.red } else { t.line }),
                    );
                    let kx = if on { sx + 22.0 } else { sx + 2.0 };
                    c.fill(kx, ry + 19.0, 20.0, 20.0, 10.0, rgb(0xFFFFFF));
                    self.hits
                        .push((Rect::new(bx + 16.0, ry, bw - 32.0, 58.0), hit));
                }
                c.text(
                    UI,
                    "Your profiles are saved in",
                    bx + 28.0,
                    by + 356.0,
                    12.0,
                    rgb(t.ink3),
                );
                let dir = crate::assets::config_dir().display().to_string();
                let shown = c.fit(MONO, &dir, 11.5, bw - 56.0);
                c.text(MONO, &shown, bx + 28.0, by + 375.0, 11.5, rgb(t.blue));
                self.button(
                    c,
                    t,
                    bx + 28.0,
                    by + 428.0,
                    "Open folder",
                    Some("folder-open"),
                    Hit::OpenConfig,
                    false,
                );
                self.button(
                    c,
                    t,
                    bx + bw - 28.0 - 90.0,
                    by + 428.0,
                    "Close",
                    None,
                    Hit::ModalCancel,
                    true,
                );
                self.modal = Some(Modal::Settings);
            }

            Some(Modal::Wow {
                status,
                error,
                busy,
            }) => {
                c.icon(
                    "game/spell-book",
                    bx + 42.0,
                    by + 54.0,
                    18.0,
                    rgb(t.red),
                    2.0,
                );
                c.text(
                    BOLD,
                    "WoW Forever bridge",
                    bx + 58.0,
                    by + 54.0,
                    20.0,
                    rgb(t.ink),
                );
                let (line1, line2) = match status.available {
                    crate::wow_sync::Available::NoGame => (
                        "WoW Forever was not found.",
                        "Pick the game folder, then install the addon.",
                    ),
                    crate::wow_sync::Available::NoData => (
                        "The addon is installed but has not saved yet.",
                        "Use it in game (drag a spell onto a slot), then /reload.",
                    ),
                    crate::wow_sync::Available::Ready if status.filled == 0 => (
                        "The addon has saved an empty bridge.",
                        "Drag spells, items or macros onto its slots, then /reload.",
                    ),
                    crate::wow_sync::Available::Ready => ("The addon has saved its slots.", ""),
                };
                c.text(UI, line1, bx + 28.0, by + 86.0, 13.0, rgb(t.ink2));
                if line2.is_empty() {
                    let line = format!(
                        "{} slot(s) in the game, last saved {}.",
                        status.filled,
                        crate::ui::when(status.updated)
                    );
                    c.text(UI, &line, bx + 28.0, by + 106.0, 13.0, rgb(t.ink2));
                } else {
                    c.text(UI, line2, bx + 28.0, by + 106.0, 13.0, rgb(t.ink2));
                }
                let account = status
                    .account
                    .clone()
                    .unwrap_or_else(|| "(no account folder yet)".to_owned());
                let shown = c.fit(MONO, &account, 11.0, bw - 56.0);
                c.text(MONO, &shown, bx + 28.0, by + 150.0, 11.0, rgb(t.ink3));
                if let Some(message) = &error {
                    let wrapped = wrap(c, message, 12.5, bw - 56.0);
                    for (i, l) in wrapped.iter().take(3).enumerate() {
                        c.text(
                            UI,
                            l,
                            bx + 28.0,
                            by + 176.0 + i as f32 * 17.0,
                            12.5,
                            rgb(t.red),
                        );
                    }
                }
                let keys = match self.wow_preview() {
                    Some(profile) => profile.keys.len(),
                    None => 0,
                };
                c.text(
                    UI,
                    &format!("The game writes its file only on /reload or logout; {keys} key(s) ready to import."),
                    bx + 28.0,
                    by + 236.0,
                    12.0,
                    rgb(t.ink3),
                );
                let y = by + 264.0;
                self.button(
                    c,
                    t,
                    bx + 28.0,
                    y,
                    "Sync to deck",
                    Some("download"),
                    Hit::WowSync,
                    true,
                );
                self.button(
                    c,
                    t,
                    bx + 172.0,
                    y,
                    "Get icons",
                    Some("image"),
                    Hit::WowIcons,
                    false,
                );
                self.button(
                    c,
                    t,
                    bx + 296.0,
                    y,
                    "Install addon",
                    Some("upload"),
                    Hit::WowInstall,
                    false,
                );
                if busy {
                    c.text(UI, "Working...", bx + 28.0, y + 52.0, 12.0, rgb(t.ink3));
                }
                self.button(
                    c,
                    t,
                    bx + 28.0,
                    by + 360.0,
                    "Pick the game folder",
                    Some("folder-open"),
                    Hit::WowPickFolder,
                    false,
                );
                self.button(
                    c,
                    t,
                    bx + bw - 28.0 - 90.0,
                    by + 360.0,
                    "Close",
                    None,
                    Hit::ModalCancel,
                    !matches!(self.modal, Some(Modal::Wow { .. })),
                );
                self.modal = Some(Modal::Wow {
                    status,
                    error,
                    busy,
                });
            }
            Some(Modal::DeleteProfile(name)) => {
                c.text(
                    BOLD,
                    &format!("Delete {name}?"),
                    bx + 28.0,
                    by + 50.0,
                    20.0,
                    rgb(t.ink),
                );
                c.text(
                    UI,
                    "Its keys, faces and macros are removed. The pictures it used stay on disk.",
                    bx + 28.0,
                    by + 84.0,
                    13.0,
                    rgb(t.ink2),
                );
                let hov = self.hover == Some(Hit::ModalConfirm);
                c.fill(
                    bx + 28.0,
                    by + 130.0,
                    150.0,
                    34.0,
                    6.0,
                    rgb(if hov { t.ink } else { t.red }),
                );
                c.text_center(
                    MED,
                    "Delete profile",
                    bx + 28.0 + 75.0,
                    by + 152.0,
                    14.0,
                    rgb(0xFFFFFF),
                );
                self.hits.push((
                    Rect::new(bx + 28.0, by + 130.0, 150.0, 34.0),
                    Hit::ModalConfirm,
                ));
                self.button(
                    c,
                    t,
                    bx + 192.0,
                    by + 132.0,
                    "Cancel",
                    None,
                    Hit::ModalCancel,
                    false,
                );
                self.modal = Some(Modal::DeleteProfile(name));
            }
            None => {}
        }
    }

    fn palette_overlay(&mut self, c: &mut Canvas<'_>, t: &Th) {
        let (w, h) = (self.w, self.h);
        c.fill(0.0, 0.0, w, h, 0.0, rgba(0x000000, 0.42));
        self.hits.push((Rect::new(0.0, 0.0, w, h), Hit::Scrim));
        let items = self.matches();
        let bw = 600.0;
        let bh = 64.0 + items.len().max(1) as f32 * 44.0 + 12.0;
        let bx = (w - bw) / 2.0;
        let by = 96.0;
        c.fill(bx, by, bw, bh, 12.0, rgb(t.raised));
        c.stroke(bx, by, bw, bh, 12.0, 1.0, rgb(t.line));
        self.hits.push((Rect::new(bx, by, bw, bh), Hit::Inert));
        let (query, cursor) = self
            .palette
            .as_ref()
            .map(|p| (p.query.clone(), p.cursor))
            .unwrap_or_default();
        c.icon("search", bx + 30.0, by + 33.0, 18.0, rgb(t.ink3), 2.0);
        if query.is_empty() {
            c.text(
                UI,
                "Type a command, a key number or a profile",
                bx + 50.0,
                by + 40.0,
                16.0,
                rgb(t.ink3),
            );
        } else {
            c.text(UI, &query, bx + 50.0, by + 40.0, 16.0, rgb(t.ink));
        }
        let qw = if query.is_empty() {
            0.0
        } else {
            c.width(UI, &query, 16.0)
        };
        c.fill(bx + 50.0 + qw + 2.0, by + 24.0, 2.0, 22.0, 0.0, rgb(t.red));
        c.fill(bx, by + 64.0, bw, 1.0, 0.0, rgb(t.line));
        if items.is_empty() {
            c.text(
                UI,
                "Nothing matches.",
                bx + 24.0,
                by + 98.0,
                14.0,
                rgb(t.ink3),
            );
        }
        for (i, (label, hint, _)) in items.iter().enumerate() {
            let iy = by + 70.0 + i as f32 * 44.0;
            let on = i == cursor || self.hover == Some(Hit::PaletteItem(i));
            if on {
                c.fill(bx + 8.0, iy, bw - 16.0, 40.0, 8.0, rgb(t.paper));
            }
            if i == cursor {
                c.fill(bx + 8.0, iy + 8.0, 3.0, 24.0, 1.5, rgb(t.red));
            }
            c.text(MED, label, bx + 26.0, iy + 26.0, 15.0, rgb(t.ink));
            let hint = c.fit(MONO, hint, 11.0, 240.0);
            c.text_right(MONO, &hint, bx + bw - 22.0, iy + 25.0, 11.0, rgb(t.ink3));
            self.hits.push((
                Rect::new(bx + 8.0, iy, bw - 16.0, 40.0),
                Hit::PaletteItem(i),
            ));
        }
    }
}

/// A 5 x 3 thumbnail plus the strip, one square per assigned key, drawn in the key's colour.
fn mini_deck(c: &mut Canvas<'_>, t: &Th, profile: &Profile, x: f32, y: f32, k: f32) {
    let g = k * 0.25;
    for cell in MODEL_293SV3.cells() {
        let (col, row) = (cell.position.column as f32, cell.position.row as f32);
        let px = x + col * (k + g) + if cell.side { k * 0.6 } else { 0.0 };
        let py = y + row * (k + g);
        let color = match profile.slot(cell.logical).map(|s| &s.face) {
            Some(Face::Icon { tone, .. }) => tone_rgb(tone),
            Some(Face::Image | Face::Motion { .. }) => 0x5E5A50,
            Some(Face::Widget { .. }) => 0x2C2A22,
            None => t.line,
        };
        c.fill(px, py, k, k, k * 0.22, rgb(color));
    }
}

/// Greedy word wrap to \`max\` logical units.
pub(crate) fn wrap(c: &mut Canvas<'_>, text: &str, size: f32, max: f32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split(' ') {
        let trial = if line.is_empty() {
            word.to_owned()
        } else {
            format!("{line} {word}")
        };
        if c.width(UI, &trial, size) > max && !line.is_empty() {
            lines.push(std::mem::take(&mut line));
            line = word.to_owned();
        } else {
            line = trial;
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

#[allow(dead_code)]
fn unused(_: &Field, _: &str) -> String {
    pretty_name("x")
}
