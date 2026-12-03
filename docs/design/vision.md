# Studio: design and direction

What the native prototype (`apps/studio`, run `cargo run --release -p streamdock-ui`) shows,
what is mock, and where the product goes. Research behind it: `research/ecosystem.md`.

## Identity: a technical sheet

Warm paper, ink, drafting rulers and dimension lines. Two colours carry meaning:

* **vermilion = what you chose** (selected key, active step, active profile, record);
* **cobalt = what the hardware reports** (ids, pixel sizes, connection, firmware).

Everything else is ink on paper. Paper and Night themes share the rule. The deck body is
always dark: it is the hardware.

Assets (all free to embed, see `apps/studio/assets/NOTICE.md`): Barlow (UI) and JetBrains
Mono (ids), both SIL OFL 1.1; Lucide icons, ISC, rendered from SVG and tinted per theme.

## What the prototype shows

| Piece | Status |
|---|---|
| Own title bar: drag, double-click maximize, minimize/maximize/close, 6 px resize border, no OS frame | built; drag and resize rely on winit calls, **not verified by me on every Windows edge case** (see gaps) |
| Deck mirror at scale with row/column rulers, key readout (ids from the real model) | built, mock content |
| Profiles as mini-deck thumbnails, auto-switch rule shown | built, mock |
| Inspector: face kind (icon / image / motion / widget), step chain, hold | built, mock |
| Face editor: icon picker (two packs, colours), image / motion drop zone, fit and speed | built, mock (the pipeline behind it is real, see below) |
| Two-state keys (Discord mute), release actions (push to talk), scrolling inspector | built, mock |
| Library: presets and plugins with the permissions printed on each card | built, mock |
| New profile: Blank / From a preset / **With an AI** (brief preview, copy, import) | built, mock |
| Game policy: a profile can carry a rule (WoW: one input per press) that blocks chains | built, mock |
| Command palette (Ctrl K), diagnostics drawer, keyboard navigation | built |

Mock means: no daemon, no files, nothing copied to the clipboard, nothing imported.

## Profiles, pages, steps

A profile is **data only** (JSON, `sds.profile/1`): pages of cells, each with a face and
triggers (`press`, `release`, `hold`). A step chain is flat (no nesting). Step kinds
today: launch, hotkey, typeText, media, url, wait; the prototype adds repeat and
switchProfile; pages add `page` navigation. Proposed manifest and field list:
`research/ecosystem.md` section 5.

Recording a macro captures keystrokes as steps. Presets are profiles in the library;
"combining" means a profile can `require` a plugin and a preset can be forked and edited.

## Custom faces: pictures, animations, video

A face can be: an **icon** (from a pack, with a colour), an **image**, a **motion** file or a
**widget**. `crates/streamdock-media` is the real, tested pipeline behind the last three:

* sources: PNG, JPEG, WebP, BMP, **animated GIF, animated WebP, APNG** (the `image` crate; MIT/Apache-2.0)
  and **video** through an external `ffmpeg` (not bundled; not tested here, ffmpeg is not installed);
* every frame is cut to the key (95 x 95) with *Cover*, *Contain* or *Stretch*, then JPEG-encoded
  under the 10 240-byte limit by lowering quality;
* decoding is bounded (64 MB file, 8192 px side, 256 MB allocation, 150 frames): a shared profile
  is untrusted input. A test feeds it a PNG header that declares 20 000 x 20 000 and it is refused;
* the PC sends the frames: the deck has no player. Each key picks its frame from the wall clock, so
  a slow pipe drops frames instead of slowing the animation. Without the daemon the key holds its last frame.

### Measured on the real 293SV3 (`probe anim`, release build)

A 36-frame GIF, 4 645 bytes per frame on average (4 763 at most), every frame different:

| keys animated at once | asked | delivered | one commit took |
|---|---|---|---|
| 1 | 30 fps | 33.4 | 1.0 ms |
| 5 | 30 fps | 33.4 | 4.3 ms |
| 15 | 30 fps | 33.4 | 12.9 ms |
| 15 | 60 fps | 62.5 | 12.8 ms |

* Several key uploads **can share one commit** (`queue_key_jpeg` per key, one `refresh`): this
  answers the open question in the research file. A commit costs about 0.86 ms per key at this frame size.
* So the link can sustain roughly 75 commits per second with all 15 keys changing: well above the
  10 per second Elgato recommends. These are **host-side write times**. I could not see the panel, so
  whether it *displays* every frame smoothly is not verified.
* A pulsing-dot GIF (flat colour, 2 052 bytes per frame) cost 7.9 ms per commit on 15 keys.

## Examples in the prototype

* **Discord**: mute, deafen, talk (hold), camera, share, leave, and a "Quiet" macro that mutes
  Discord and OBS. Discord has its own global keybinds (Settings > Keybinds), so pressing needs no
  link; the keys send those shortcuts. Mute, deafen and camera are two-state keys with two faces.
  The state comes either from the key itself (flips on each press, can drift) or from the app:
  Discord's RPC publishes `VOICE_SETTINGS_UPDATE`, but whether an ordinary app may use it is
  **not verified** (the docs mention scopes and approval).
* **World of Warcraft**: 15 keys with game-style icons, each sending one keybind; the macros live
  in the game. Game policy: one input per press.
* **WARDOGS** (Bulkhead's 100-player tactical FPS, Steam app 1867240): squad talk (hold J), nearby talk
  (hold K), voice (U), interact (F), melee (V), chat (Enter), tip (F1). These default binds come from
  community guides (keymap.io, wardogsfield.com, keyboardcontrols.com), **not** from the developer, and
  can be rebound in game. The game's own rules on third-party input are **not checked**; the profile
  carries the conservative one-input-per-press policy.

## Icons and what we do not ship

* built in: **Lucide** (ISC) and **game-icons.net** by Lorc and Delapouite (**CC BY 3.0**: the
  credit is required; it is in `apps/studio/assets/NOTICE.md` and the app must show it);
* **not shipped**: icons and art from World of Warcraft or any other game. They belong to their owners.
  Elgato's marketplace has community WoW icon packs (one lists 11 480 icons) but I could not establish
  their rights, so we neither bundle nor link them. The app imports a folder or zip of PNG/SVG/WebP/GIF
  that the person already has; what they import is their responsibility.

## The AI brief

"New profile > With an AI" asks what the profile is for and produces a Markdown **brief**
to paste into any AI chat; the AI answers with one JSON object; the app validates it and
shows exactly what it can do before anything is added. Brief sections (from the research):

1. goal (one sentence plus the user's words, quoted);
2. output rules (one JSON block, `"format": "sds.profile/1"`, no comments, no unknown keys);
3. the device: 5 x 3 grid diagram with cell numbers, status cells display-only;
4. the JSON Schema, verbatim, generated from the Rust types;
5. vocabulary: step kinds, key names, icon names (the Lucide set we embed), installed plugin actions;
6. constraints: chain length and wait limits; no `launch`/`typeText` unless asked; game rules;
7. two complete example profiles;
8. a self-check list;
9. repair loop: validation errors become a follow-up prompt (JSON Pointer, expected, found).

The first lines the prototype shows are a draft, not the final text.

## Plugins and trust

* **data plugins** (presets, macros, icon packs): always safe to load; ship these first;
* **process plugins** (their own program, talking to `sdd` over the existing IPC) declare
  permissions: sends keys, types text, launches programs, network, reads files;
* the importer computes what a profile can do from its content, prints it on the card and
  asks before the first run. A shared profile can launch programs: that is the main risk.

### Games

For World of Warcraft the research found Blizzard bans software that automates control of
the game ("bots") and that one-action-per-press is the community line, not Blizzard's own
wording. So a game profile carries a **game policy**: one input per press, no chains,
waits or repeats, no sending to several windows, and game state may change key *faces* but
never trigger presses. Legitimate state sources: SavedVariables (written on logout/reload)
and the combat log. This is a design stance, **not legal advice**; read the current
Blizzard terms before shipping a WoW plugin.

## Known gaps in the prototype

* Windows 11 snap layouts on the maximize button need a native hit-test the winit window
  does not provide; Win+arrows and edge snapping were not tested.
* The window is a CPU-rendered softbuffer surface: no GPU, no window shadow or rounded corners.
* Idle: measured 0 ms CPU over 8 s with nothing animating. The blinking-key case was
  measured while someone was moving the mouse over the window, so it proves nothing; the
  loop now redraws only when the blink phase changes.
* A full frame costs about 11-14 ms in the first frames; glyph bitmaps are cloned per draw
  and can be cached better.
* The brief, presets and plugins are invented examples; nothing here is a commitment to
  ship those names.

## Order of work

1. Wire `streamdock-media` into the daemon: bake on profile load, one writer thread, deadline scheduling (the throughput question is answered above).
2. `sds.profile/1` in `streamdock-model`: types, JSON Schema, validator with JSON-Pointer errors, brief generator (all testable without hardware).
3. Connect the UI to `sdd` over the socket; delete the Tauri app.
4. Pages, press/release/hold triggers and toggle state in the daemon; recording.
5. Data plugins and the library; process plugins last.
