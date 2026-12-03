//! The library (presets and plugins) and the "new profile" sheet.
//!
//! Mock content throughout. What it shows is the shape of the idea: a shared
//! profile or a plugin can launch programs and type text, so what it is allowed
//! to do is printed on the card before anything is added.

use crate::gfx::{rgb, rgba, Canvas};
use crate::ui::{Hit, Icon, Rect, Th, Ui, BOLD, MED, MONO, TOP, UI};

const CATEGORIES: [&str; 7] = [
    "All",
    "Streaming",
    "Games",
    "Dev",
    "Editing",
    "Desktop",
    "Audio",
];

/// What a preset or plugin may do to the PC.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Perm {
    Keys,
    Launches,
    Network,
    Reads,
}

impl Perm {
    fn label(self) -> &'static str {
        match self {
            Self::Keys => "sends keys",
            Self::Launches => "launches programs",
            Self::Network => "network",
            Self::Reads => "reads game files",
        }
    }
    fn icon(self) -> Icon {
        match self {
            Self::Keys => "keyboard",
            Self::Launches => "play",
            Self::Network => "globe",
            Self::Reads => "scroll-text",
        }
    }
}

struct Preset {
    name: &'static str,
    by: &'static str,
    cat: usize,
    profile: usize,
    tags: &'static str,
    perms: &'static [Perm],
}
struct PluginCard {
    name: &'static str,
    blurb: &'static str,
    what: &'static str,
    icon: Icon,
    cat: usize,
    perms: &'static [Perm],
    installed: bool,
    note: Option<&'static str>,
}

const PRESETS: [Preset; 7] = [
    Preset {
        name: "Streaming starter",
        by: "built in",
        cat: 1,
        profile: 0,
        tags: "scenes, mute, clip",
        perms: &[Perm::Keys],
    },
    Preset {
        name: "Raid night",
        by: "built in",
        cat: 2,
        profile: 1,
        tags: "wow, 15 keys, game icons",
        perms: &[Perm::Keys],
    },
    Preset {
        name: "WARDOGS squad",
        by: "built in",
        cat: 2,
        profile: 2,
        tags: "talk keys, interact, melee",
        perms: &[Perm::Keys],
    },
    Preset {
        name: "Discord voice",
        by: "built in",
        cat: 6,
        profile: 3,
        tags: "mute, deafen, talk, camera",
        perms: &[Perm::Keys],
    },
    Preset {
        name: "Daily dev",
        by: "built in",
        cat: 3,
        profile: 4,
        tags: "git, debug, build",
        perms: &[Perm::Launches],
    },
    Preset {
        name: "Timeline editor",
        by: "community",
        cat: 4,
        profile: 5,
        tags: "cut, ripple, export",
        perms: &[Perm::Keys],
    },
    Preset {
        name: "Desk launcher",
        by: "built in",
        cat: 5,
        profile: 6,
        tags: "apps, media, volume",
        perms: &[Perm::Launches],
    },
];

const PLUGINS: [PluginCard; 6] = [
    PluginCard {
        name: "World of Warcraft",
        blurb: "Keybind sets for your class; the macros stay in the game",
        what: "9 actions, 2 widgets",
        icon: "swords",
        cat: 2,
        perms: &[Perm::Keys, Perm::Reads],
        installed: false,
        note: Some("One input per press (game rule)"),
    },
    PluginCard {
        name: "Discord",
        blurb: "Mute, deafen, talk and camera; live state with the link",
        what: "8 actions, 2 widgets",
        icon: "headphones",
        cat: 6,
        perms: &[Perm::Keys, Perm::Network],
        installed: false,
        note: None,
    },
    PluginCard {
        name: "OBS Studio",
        blurb: "Scenes, recording and mute state on the keys",
        what: "14 actions, 3 widgets",
        icon: "video",
        cat: 1,
        perms: &[Perm::Network],
        installed: true,
        note: None,
    },
    PluginCard {
        name: "Git",
        blurb: "Branch, status and pull from a key",
        what: "6 actions, 1 widget",
        icon: "git-branch",
        cat: 3,
        perms: &[Perm::Launches],
        installed: false,
        note: None,
    },
    PluginCard {
        name: "System audio",
        blurb: "Volume, mute and output device",
        what: "5 actions, 1 widget",
        icon: "volume-2",
        cat: 6,
        perms: &[],
        installed: true,
        note: None,
    },
    PluginCard {
        name: "Clock and date",
        blurb: "Faces that redraw themselves",
        what: "3 widgets",
        icon: "clock",
        cat: 5,
        perms: &[],
        installed: true,
        note: None,
    },
];

struct IconPack {
    name: &'static str,
    detail: &'static str,
    licence: &'static str,
    samples: [Icon; 8],
    action: &'static str,
}

const PACKS: [IconPack; 3] = [
    IconPack {
        name: "Lucide",
        detail: "General symbols: media, devices, files, voice.",
        licence: "Built in. ISC license.",
        samples: ["play", "mic", "video", "layers", "scissors", "globe", "clock", "headphones"],
        action: "Built in",
    },
    IconPack {
        name: "Game icons",
        detail: "Swords, potions, radios, grenades and more, by Lorc and Delapouite.",
        licence: "Built in. CC BY 3.0: the credit travels with the app.",
        samples: ["game/crossed-swords", "game/health-potion", "game/healing-shield", "game/pocket-radio", "game/grenade", "game/horse-head", "game/hunting-horn", "game/binoculars"],
        action: "Built in",
    },
    IconPack {
        name: "Your own icons",
        detail: "A folder or .zip of PNG, SVG, WebP or GIF. World of Warcraft art belongs to Blizzard, so it is not shipped: import what you have the right to use.",
        licence: "Yours. The app only stores a copy next to your profile.",
        samples: ["folder-up", "image", "film", "clapperboard", "plus", "plus", "plus", "plus"],
        action: "Import",
    },
];

/// The brief the app would hand you. This is a draft of its first lines; the real
/// one carries the full schema, the icon list and two example profiles.
const BRIEF: [&str; 12] = [
    "You write a Stream Dock Studio profile.",
    "Device: Stream Dock 293SV3. 15 keys in a",
    "5 x 3 grid (key 1 is top left) and 3 status",
    "cells that only display. Key faces are 95 x 95 px.",
    "Answer with one JSON object and nothing else.",
    "Use only these steps: launch, hotkey, typeText,",
    "media, url, wait, repeat, switchProfile.",
    "Labels: 10 characters at most. Icons: only names",
    "from the attached list.",
    "Never invent a key that is not in the schema.",
    "",
    "Goal:",
];

/// Greedy word wrap to `max` logical units.
fn wrap(c: &mut Canvas<'_>, text: &str, size: f32, max: f32) -> Vec<String> {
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

fn chip(
    c: &mut Canvas<'_>,
    t: &Th,
    x: f32,
    y: f32,
    label: &str,
    icon: Option<Icon>,
    strong: bool,
) -> f32 {
    let iw = if icon.is_some() { 16.0 } else { 0.0 };
    let w = c.width(UI, label, 11.5) + 18.0 + iw;
    c.fill(
        x,
        y,
        w,
        22.0,
        11.0,
        if strong { rgb(t.ink) } else { rgb(t.paper) },
    );
    if !strong {
        c.stroke(x, y, w, 22.0, 11.0, 1.0, rgb(t.line));
    }
    let fg = rgb(if strong { t.paper } else { t.ink2 });
    if let Some(i) = icon {
        c.icon(i, x + 13.0, y + 11.0, 12.0, fg, 2.0);
    }
    c.text(UI, label, x + 9.0 + iw, y + 15.5, 11.5, fg);
    w
}

impl Ui {
    pub(crate) fn library(&mut self, c: &mut Canvas<'_>, t: &Th) {
        let (w, h) = (self.w, self.h);
        let rail = 220.0;
        c.fill(0.0, TOP, rail, h - TOP, 0.0, rgb(t.panel));
        c.fill(rail, TOP, 1.0, h - TOP, 0.0, rgb(t.line));
        // Back to the deck.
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
        c.text(
            UI,
            "Everything here is mock content.",
            28.0,
            h - 24.0,
            12.0,
            rgb(t.ink3),
        );

        // Tabs.
        let x0 = rail + 36.0;
        let mut tx = x0;
        for (i, label) in ["Presets", "Plugins", "Icons"].iter().enumerate() {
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
        let blurb = match self.lib_tab {
            0 => "Start from a finished profile, then change what you like.",
            1 => "Plugins add actions and widgets. What each one may do is on its card.",
            _ => "Faces for your keys. What ships with the app, and what you bring.",
        };
        c.text(UI, blurb, x0, TOP + 100.0, 13.0, rgb(t.ink2));

        // Cards.
        let area_w = w - x0 - 36.0;
        let cols = if area_w > 900.0 { 3 } else { 2 };
        let gap = 18.0;
        let cw = (area_w - gap * (cols as f32 - 1.0)) / cols as f32;
        let ch = 232.0;
        let top = TOP + 124.0;
        let mut n = 0usize;
        if self.lib_tab == 0 {
            for (i, p) in PRESETS.iter().enumerate() {
                if self.lib_cat != 0 && p.cat != self.lib_cat && !(self.lib_cat == 2 && p.cat == 2)
                {
                    continue;
                }
                let (cx, cy) = (
                    x0 + (n % cols) as f32 * (cw + gap),
                    top + (n / cols) as f32 * (ch + gap),
                );
                self.preset_card(c, t, i, cx, cy, cw, ch);
                n += 1;
            }
        } else if self.lib_tab == 1 {
            for (i, p) in PLUGINS.iter().enumerate() {
                if self.lib_cat != 0 && p.cat != self.lib_cat {
                    continue;
                }
                let (cx, cy) = (
                    x0 + (n % cols) as f32 * (cw + gap),
                    top + (n / cols) as f32 * (ch + gap),
                );
                self.plugin_card(c, t, i, cx, cy, cw, ch);
                n += 1;
            }
        } else {
            for i in 0..PACKS.len() {
                if self.lib_cat != 0 {
                    continue;
                }
                let (cx, cy) = (
                    x0 + (n % cols) as f32 * (cw + gap),
                    top + (n / cols) as f32 * (ch + gap),
                );
                self.pack_card(c, t, i, cx, cy, cw, ch);
                n += 1;
            }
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
    }

    #[allow(clippy::too_many_arguments)]
    fn pack_card(&mut self, c: &mut Canvas<'_>, t: &Th, i: usize, x: f32, y: f32, w: f32, h: f32) {
        let p = &PACKS[i];
        c.fill(x, y, w, h, 10.0, rgb(t.panel));
        c.stroke(x, y, w, h, 10.0, 1.0, rgb(t.line));
        c.text(BOLD, p.name, x + 16.0, y + 34.0, 17.0, rgb(t.ink));
        let mut ly = y + 56.0;
        for line in wrap(c, p.detail, 12.5, w - 32.0).iter().take(4) {
            c.text(UI, line, x + 16.0, ly, 12.5, rgb(t.ink2));
            ly += 16.0;
        }
        // Samples, on the deck's dark body so they read like faces.
        let sy = y + 128.0;
        c.fill(x + 16.0, sy, w - 32.0, 44.0, 8.0, rgb(t.body));
        let step = (w - 32.0) / 8.0;
        for (k, name) in p.samples.iter().enumerate() {
            let stroke = if name.starts_with("game/") { 1.0 } else { 1.8 };
            c.icon(
                name,
                x + 16.0 + step * (k as f32 + 0.5),
                sy + 22.0,
                24.0,
                rgb(0xE8E4D8),
                stroke,
            );
        }
        c.text(UI, p.licence, x + 16.0, y + 190.0, 11.5, rgb(t.ink3));
        if p.action == "Import" {
            let hov = self.hover == Some(Hit::LibAdd(200 + i));
            c.fill(
                x + w - 96.0,
                y + h - 32.0,
                80.0,
                26.0,
                6.0,
                rgb(if hov { t.red } else { t.ink }),
            );
            c.text_center(
                MED,
                "Import",
                x + w - 56.0,
                y + h - 14.0,
                13.0,
                rgb(t.paper),
            );
            self.hits.push((
                Rect::new(x + w - 96.0, y + h - 32.0, 80.0, 26.0),
                Hit::LibAdd(200 + i),
            ));
        } else {
            c.icon("check", x + w - 92.0, y + h - 24.0, 14.0, rgb(t.blue), 2.2);
            c.text(
                MED,
                "Built in",
                x + w - 78.0,
                y + h - 19.0,
                13.0,
                rgb(t.blue),
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn preset_card(
        &mut self,
        c: &mut Canvas<'_>,
        t: &Th,
        i: usize,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    ) {
        let p = &PRESETS[i];
        c.fill(x, y, w, h, 10.0, rgb(t.panel));
        c.stroke(x, y, w, h, 10.0, 1.0, rgb(t.line));
        // A tiny deck, on the device's dark body.
        let (tw, th) = (w - 24.0, 92.0);
        c.fill(x + 12.0, y + 12.0, tw, th, 8.0, rgb(t.body));
        let k = ((tw - 40.0) / 7.2).min((th - 20.0) / 3.75).max(6.0);
        let dw = 5.0 * k * 1.25 + 0.6 * k + k;
        self.mini_deck(
            c,
            t,
            p.profile,
            x + 12.0 + (tw - dw) / 2.0,
            y + 12.0 + (th - 3.75 * k) / 2.0,
            k,
        );
        c.text(BOLD, p.name, x + 16.0, y + 140.0, 16.0, rgb(t.ink));
        c.text(
            MONO,
            &format!("{}  ·  {}", p.by, p.tags),
            x + 16.0,
            y + 158.0,
            10.5,
            rgb(t.ink3),
        );
        let mut px = x + 16.0;
        if p.perms.is_empty() {
            chip(
                c,
                t,
                px,
                y + 172.0,
                "needs nothing special",
                Some("check"),
                false,
            );
        }
        for perm in p.perms {
            px += chip(c, t, px, y + 172.0, perm.label(), Some(perm.icon()), true) + 6.0;
        }
        let hov = self.hover == Some(Hit::LibAdd(i));
        c.fill(
            x + w - 86.0,
            y + h - 40.0,
            70.0,
            28.0,
            6.0,
            rgb(if hov { t.red } else { t.ink }),
        );
        c.text_center(MED, "Add", x + w - 51.0, y + h - 21.0, 13.0, rgb(t.paper));
        self.hits.push((
            Rect::new(x + w - 86.0, y + h - 40.0, 70.0, 28.0),
            Hit::LibAdd(i),
        ));
    }

    fn plugin_card(
        &mut self,
        c: &mut Canvas<'_>,
        t: &Th,
        i: usize,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    ) {
        let p = &PLUGINS[i];
        c.fill(x, y, w, h, 10.0, rgb(t.panel));
        c.stroke(x, y, w, h, 10.0, 1.0, rgb(t.line));
        c.fill(x + 16.0, y + 16.0, 52.0, 52.0, 10.0, rgb(t.ink));
        c.icon(p.icon, x + 42.0, y + 42.0, 28.0, rgb(t.paper), 1.8);
        c.text(BOLD, p.name, x + 82.0, y + 40.0, 16.0, rgb(t.ink));
        c.text(MONO, p.what, x + 82.0, y + 60.0, 10.5, rgb(t.ink3));
        let blurb = c.fit(UI, p.blurb, 13.0, w - 32.0);
        c.text(UI, &blurb, x + 16.0, y + 98.0, 13.0, rgb(t.ink2));
        c.text(UI, "It may:", x + 16.0, y + 134.0, 12.0, rgb(t.ink3));
        let mut px = x + 16.0;
        let mut py = y + 142.0;
        if p.perms.is_empty() {
            chip(
                c,
                t,
                px,
                py,
                "nothing beyond key faces",
                Some("check"),
                false,
            );
        }
        for perm in p.perms {
            let need = c.width(UI, perm.label(), 11.5) + 40.0;
            if px + need > x + w - 12.0 {
                px = x + 16.0;
                py += 28.0;
            }
            px += chip(c, t, px, py, perm.label(), Some(perm.icon()), true) + 6.0;
        }
        if let Some(note) = p.note {
            c.icon("shield-half", x + 26.0, y + h - 26.0, 14.0, rgb(t.ink), 2.0);
            c.text(MED, note, x + 40.0, y + h - 21.0, 12.0, rgb(t.ink));
        }
        if p.installed {
            c.icon("check", x + w - 92.0, y + h - 26.0, 14.0, rgb(t.blue), 2.2);
            c.text(
                MED,
                "Installed",
                x + w - 78.0,
                y + h - 21.0,
                13.0,
                rgb(t.blue),
            );
        } else {
            let hov = self.hover == Some(Hit::LibAdd(100 + i));
            c.fill(
                x + w - 96.0,
                y + h - 40.0,
                80.0,
                28.0,
                6.0,
                rgb(if hov { t.red } else { t.ink }),
            );
            c.text_center(
                MED,
                "Install",
                x + w - 56.0,
                y + h - 21.0,
                13.0,
                rgb(t.paper),
            );
            self.hits.push((
                Rect::new(x + w - 96.0, y + h - 40.0, 80.0, 28.0),
                Hit::LibAdd(100 + i),
            ));
        }
    }

    pub(crate) fn new_profile_sheet(&mut self, c: &mut Canvas<'_>, t: &Th) {
        let (w, h) = (self.w, self.h);
        c.fill(0.0, 0.0, w, h, 0.0, rgba(0x000000, 0.42));
        self.hits.push((Rect::new(0.0, 0.0, w, h), Hit::SheetClose));
        let (sw, sh) = (860.0_f32.min(w - 48.0), 580.0_f32.min(h - 48.0));
        let (sx, sy) = ((w - sw) / 2.0, (h - sh) / 2.0);
        c.fill(sx, sy, sw, sh, 14.0, rgb(t.raised));
        c.stroke(sx, sy, sw, sh, 14.0, 1.0, rgb(t.line));
        self.hits.push((Rect::new(sx, sy, sw, sh), Hit::Inert));
        let (option, goal) = self
            .sheet
            .as_ref()
            .map(|s| (s.option, s.goal.clone()))
            .unwrap_or((2, String::new()));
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

        // Three ways in.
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
                c.fill(sx + 28.0, by + 26.0, lw, 124.0, 8.0, rgb(t.paper));
                c.stroke(sx + 28.0, by + 26.0, lw, 124.0, 8.0, 2.0, rgb(t.red));
                self.hits
                    .push((Rect::new(sx + 28.0, by + 26.0, lw, 124.0), Hit::GoalField));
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
                    let mut line = String::new();
                    let mut ly = by + 54.0;
                    for word in goal.split(' ') {
                        let trial = if line.is_empty() {
                            word.to_owned()
                        } else {
                            format!("{line} {word}")
                        };
                        if c.width(UI, &trial, 14.0) > lw - 28.0 {
                            c.text(UI, &line, sx + 42.0, ly, 14.0, rgb(t.ink));
                            ly += 20.0;
                            line = word.to_owned();
                        } else {
                            line = trial;
                        }
                    }
                    c.text(UI, &line, sx + 42.0, ly, 14.0, rgb(t.ink));
                    let lw2 = c.width(UI, &line, 14.0);
                    c.fill(sx + 42.0 + lw2 + 2.0, ly - 14.0, 2.0, 18.0, 0.0, rgb(t.red));
                }
                c.text(
                    UI,
                    "The brief carries the device layout, the allowed",
                    sx + 28.0,
                    by + 178.0,
                    12.5,
                    rgb(t.ink2),
                );
                c.text(
                    UI,
                    "steps and icons, two example profiles and the",
                    sx + 28.0,
                    by + 195.0,
                    12.5,
                    rgb(t.ink2),
                );
                c.text(
                    UI,
                    "output rules, so the AI has the context.",
                    sx + 28.0,
                    by + 212.0,
                    12.5,
                    rgb(t.ink2),
                );
                c.text(
                    UI,
                    "Then paste its answer back: it is checked",
                    sx + 28.0,
                    by + 238.0,
                    12.5,
                    rgb(t.ink2),
                );
                c.text(
                    UI,
                    "against the schema before anything is added.",
                    sx + 28.0,
                    by + 255.0,
                    12.5,
                    rgb(t.ink2),
                );

                // The brief, as a code block.
                let bx = sx + 28.0 + lw + 28.0;
                let bw = sw - (bx - sx) - 28.0;
                c.text(BOLD, "Brief for your AI", bx, by + 14.0, 15.0, rgb(t.ink));
                c.fill(bx, by + 26.0, bw, 262.0, 8.0, rgb(t.body));
                let mut ly = by + 50.0;
                for line in BRIEF.iter() {
                    let l = c.fit(MONO, line, 11.5, bw - 28.0);
                    c.text(MONO, &l, bx + 14.0, ly, 11.5, rgb(0xCFC9B8));
                    ly += 17.0;
                }
                let g = if goal.is_empty() {
                    "(what you type on the left)".to_owned()
                } else {
                    goal.clone()
                };
                let g = c.fit(MONO, &g, 11.5, bw - 28.0);
                c.text(
                    MONO,
                    &g,
                    bx + 14.0,
                    ly,
                    11.5,
                    rgb(if goal.is_empty() { 0x8F8A7C } else { 0xF7B928 }),
                );
                c.text(
                    MONO,
                    "+ schema, icon list, 2 examples",
                    bx + 14.0,
                    ly + 24.0,
                    11.5,
                    rgb(0x8F8A7C),
                );
                let by2 = by + 304.0;
                let bw1 = self.button(
                    c,
                    t,
                    bx,
                    by2,
                    "Copy brief",
                    Some("clipboard-copy"),
                    Hit::CopyBrief,
                    true,
                );
                self.button(
                    c,
                    t,
                    bx + bw1 + 10.0,
                    by2,
                    "Import the answer",
                    Some("download"),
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
                self.button(
                    c,
                    t,
                    sx + 28.0,
                    by + 44.0,
                    "Create blank profile",
                    Some("plus"),
                    Hit::SheetCreate,
                    true,
                );
            }
        }
    }
}
