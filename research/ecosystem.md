# Ecosystem research: profiles, plugins, animation, games, AI authoring

Date: 2026-12-03. Scope: design input for Stream Dock Studio (293SV3: 15 keys at 95x95 plus 3 output-only status cells at 80x80, one JPEG per key over one HID pipe, at most 10 240 bytes per frame; see \`docs/protocol.md\`).
Intended location was \`docs/research/ecosystem.md\`; the research agent may only write under \`research/\`, so it lives here.

Every claim is tagged with one of these:

* **VERIFIED**: read in a primary source (vendor docs, official site, crates.io API). URL given.
* **REPORTED**: from a secondary source (search summary, community wiki, forum, third-party library). URL given.
* **UNVERIFIED**: our own inference. Not checked anywhere.

Current repo state this builds on: \`Profile { name, keys: Vec<KeySlot>, brightness }\` with \`KeySlot { logical, image: <absolute path>, actions: Vec<Action> }\` (\`crates/streamdock-model/src/config.rs\`). Actions are \`Launch\`, \`Url\`, \`Hotkey{key,modifiers,repeat}\`, \`TypeText\`, \`Media\` and \`Wait\` (\`crates/streamdock-actions/src/windows_exec.rs\`). The config is one JSON document with \`format: 1\`.

---

## 1. How the incumbents structure profiles, multi-actions, plugins and sharing

### Elgato Stream Deck
* **Plugins**: a \`*.sdPlugin\` folder with \`manifest.json\`. The backend runs in **Node.js** and the property-inspector UI runs in **Chromium**. The manifest declares UUID, Name, Version, Author, Actions (UUID, Controllers, States/Image), CodePath, SDKVersion, Software.MinimumVersion, OS, Nodejs.Version, ApplicationsToMonitor and Profiles. VERIFIED: https://docs.elgato.com/sdk/plugins/architecture
* **Sandboxing**: the docs describe the runtimes but no sandbox or permission model. Plugins "run locally on the user's machine". VERIFIED (absence, on that page): https://docs.elgato.com/sdk/plugins/architecture
* **UUIDs**: reverse-DNS; action UUIDs are prefixed with the plugin UUID; never change a UUID after publishing (clone and hide the old action instead). VERIFIED: https://docs.elgato.com/guidelines/stream-deck/plugins
* **Profiles**: exported as \`.streamDeckProfile\` and distributed as a ZIP that may include "Installation files (such as .exe)". Profiles are **not auto-updated**, so a user's local edits survive. VERIFIED: https://docs.elgato.com/stream-deck/profiles/packaging . Listings must name the device type and any OS-specific shortcut keys. VERIFIED: https://docs.elgato.com/guidelines/stream-deck/profiles
* **Profile file internals**: a ZIP containing a \`<UUID>.sdProfile\` folder with \`manifest.json\` and per-page subfolders. REPORTED (community, not documented by Elgato): https://www.powershellgallery.com/packages/ScriptDeck/0.4.1/Content/New-StreamDeckProfile.ps1
* **Pages and folders**: up to 10 pages per profile. Folders can be nested and have an auto-exit timer. REPORTED: https://help.elgato.com/hc/en-us/articles/4410312027277-Elgato-Stream-Deck-Pages , https://marketplace.elgato.com/learn/inspiration/Profiles-Pages-Folders
* **Multi Action**: actions run "one by one separated by intervals. Or together". Delays are in milliseconds. "You cannot nest a Multi Action within another Multi Action". VERIFIED: https://help.elgato.com/hc/en-us/articles/360027960912-Elgato-Stream-Deck-Multi-Actions
* **Import safety**: an install confirmation, plus a list of the plugins the profile needs. REPORTED: https://help.elgato.com/hc/en-us/articles/360048424432 . I found no per-action permission warning (UNVERIFIED absence).

### OpenDeck
* Tauri app (GPL-3.0). It runs Stream Deck SDK plugins and plugins written against its own **OpenAction** API, and runs Windows-only plugins through Wine on Linux and macOS. "profile files are easily moveable between platforms". Has Multi and Toggle Actions. VERIFIED: https://github.com/nekename/OpenDeck
* OpenAction is a WebSocket API. The server starts each plugin process with connection arguments, and plugin folders end in \`.sdPlugin\` for compatibility. REPORTED: https://docs.rs/crate/openaction/1.1.4/source/README.md
* GPL-3.0: copy ideas, not code, into our MIT workspace (UNVERIFIED legal reading).

### Bitfocus Companion
* **Modules** (Node.js) declare runtime permissions in the manifest: \`worker-threads\`, \`child-process\`, \`native-addons\`, \`filesystem\`, \`insecure-algorithms\`. Companion likens this to "how your phone prompts you to accept a list of permissions". Child processes "will be reported to the user as dangerous, as the spawned process will bypass all of the restrictions". VERIFIED: https://companion.free/for-developers/module-development/connection-advanced/permissions
* **Sharing**: export and import of a \`.companionconfig\` (whole configuration or a single page), with "preserve unselected" or "full reset" import modes. REPORTED: https://companion.free/user-guide/v4.3/config/import-export
* **Buttons**: separate press and release action lists, plus "duration groups" for long presses that fire on release or while held. REPORTED: https://companion.free/user-guide/v4.1/config/buttons/actions

### Touch Portal
* Plugins are a \`.tpp\` (ZIP) holding an \`entry.tp\` description file (categories, actions, events, connectors, states, settings, start command) and an executable. VERIFIED (section list): https://www.touch-portal.com/api/index.php?section=description_file . Packaging REPORTED: https://github.com/oddbear/TouchPortalSDK/wiki/Create-a-.tpp-package
* **Trust dialog**: after import and restart the app shows "which action will be executed and what files will be executed"; nothing runs until the user accepts. VERIFIED: https://www.touch-portal.com/blog/post/tutorials/import-plugin-guide.php

### What to copy, and what to do differently
* **Copy**: stable reverse-DNS IDs; no auto-update of installed profiles; listing the plugins a profile requires at import (Elgato); a capability list in the manifest (Companion); a trust screen before first run (Touch Portal); press, release and hold as separate triggers (Companion).
* **Do differently**:
  1. **Profiles are data only.** No executables or scripts in a bundle; Elgato allows \`.exe\` (VERIFIED above), and we should not.
  2. **Compute capabilities from the content; don't trust declarations.** Every action kind maps to a capability (\`launch\`, \`url\`, \`keys\`, \`text\`, \`network\`, \`plugin:<id>\`). The importer derives the set itself, and a declared list that disagrees is an import error. (UNVERIFIED design; no incumbent found doing this.)
  3. **Show the risky values in full** before import: exact program path and arguments, URL host, and the text that will be typed.
  4. **An imported profile runs nothing until the user accepts it.** \`launch\` targets are approved per path and the approval is remembered.
  5. **Code plugins run out of process** with declared permissions (the Companion model), and come after data-only plugins (see 5).

## 2. Animated keys

### What the incumbents do
* Elgato: a GIF is allowed as a manifest state image, but GIFs "cannot be used when programmatically updating actions". Their guidance: "keys are not intended for rendering high frame rate videos; limit programmatic calls to a maximum of 10 per second". VERIFIED: https://docs.elgato.com/guidelines/stream-deck/plugins
* Elgato's help centre lists GIF and animated WebP as supported key images. REPORTED (search summary only).
* python-elgato-streamdeck animates keys by pre-rendering frames and pushing them from a loop. REPORTED: https://python-elgato-streamdeck.readthedocs.io/en/0.9.3/examples/animated.html

### Decoders (all permissive, pure Rust)
| Crate | Version | Licence | Use |
|---|---|---|---|
| \`gif\` | 0.14.2 | MIT OR Apache-2.0 | GIF |
| \`png\` | 0.18.1 | MIT OR Apache-2.0 | PNG and APNG |
| \`image-webp\` | 0.2.5 | MIT OR Apache-2.0 | WebP, including animated |
| \`image\` | 0.25.10 | MIT OR Apache-2.0 | already a workspace dep (\`jpeg\` feature only, \`Cargo.toml\`) |

Versions and licences: VERIFIED via the crates.io API (\`https://crates.io/api/v1/crates/<name>\`) on 2026-12-03. In \`image\` 0.25.10, \`AnimationDecoder\` (\`into_frames()\`, \`loop_count()\`) is implemented by \`GifDecoder\` (feature \`gif\`), \`ApngDecoder\` (feature \`png\`) and \`WebPDecoder\` (feature \`webp\`). VERIFIED: https://docs.rs/image/latest/image/trait.AnimationDecoder.html . Cheapest path: enable those three features on the existing dep. Whether frame composition and disposal match browsers is UNVERIFIED; test with fixtures.

### Scheduling model for the daemon (UNVERIFIED design, based on our measurements)
Measured: about 30 fps of repaint on **one** key, and about 1 ms per static key paint (\`docs/architecture.md\`). How that budget splits across N keys is unknown. Proposed model:
1. **Pre-bake at profile load.** Decode, resize, apply the panel transform and JPEG-encode every frame once. Cache \`Vec<(bytes, delay)>\` by content hash and dedupe identical consecutive frames. Lower JPEG quality until each frame is at most 10 240 bytes.
2. **One writer thread owns the HID handle.** All producers send \`Paint{cell, frame}\` to a mailbox that keeps only the latest frame per cell, so stale frames are dropped, never queued.
3. **Deadline scheduler**: a min-heap of \`(next_due, cell)\`. The frame index comes from wall-clock time (\`elapsed % loop_duration\`), so a slow pipe skips frames and the animation never drifts.
4. **Budgets**: a per-key fps cap (default 10, matching Elgato's guidance; max 15) and a global frames-per-second or bytes-per-second budget set by a spike. Priority: press feedback, then state change, then animation tick.
5. **Pause** while the panel sleeps, the profile or page is inactive, or the device is disconnected. Static keys cost nothing after their first paint.
6. Floor very short GIF delays (for example below 20 ms becomes 100 ms). UNVERIFIED that this matches browser behaviour.

## 3. World of Warcraft and game integrations

### Blizzard policy (quoted)
* EULA, "Cheating", prohibits "**bots**; i.e. any code and/or software, not expressly authorized by Blizzard, that allows the automated control of a Game ... and/or any code and/or software, not expressly authorized by Blizzard, that can be used in connection with the Platform and/or any component or feature thereof which changes and/or facilitates the gameplay or other functionality". VERIFIED: https://www.blizzard.com/en-us/legal/fba4d00f-c7e4-4883-b8b9-1b4500a402ea/blizzard-end-user-license-agreement
* "input broadcasting software, which allows a single keystroke or action to be automatically mirrored to multiple game clients ... will soon be considered an actionable offense ... account actions, which can include suspension and, if necessary, permanent closure". VERIFIED: https://news.blizzard.com/en-us/article/23558957/policy-update-for-input-broadcasting-software
* May 2021 expansion: "prohibit the use of all software and hardware mechanisms to mirror commands to multiple World of Warcraft accounts at the same time, or to automate or streamline multi-boxing in any way". REPORTED (forum reposts; I could not open the original): https://us.forums.blizzard.com/en/wow/t/blizzard-banning-all-software-that-emulates-a-key-input/956893?page=2
* "One key press = one action" is **community consensus, not Blizzard text**; I found no official statement of it. REPORTED: https://us.forums.blizzard.com/en/wow/t/question-regarding-eula/29994

### What a WoW plugin must NOT do by default (our rule, derived from the quotes above)
* Send more than one game input per physical press to the game window. No chains, \`wait\`, \`repeat > 1\`, timers, or auto-repeat while held.
* Broadcast to, or cycle focus between, multiple clients.
* Fire input from a game-state trigger (log line, file change, pixel). Game state may change a key's **face**, never press keys.
* Read or write game memory, inject code, or read the screen to decide inputs.
* Enforcement: a profile-level \`gamePolicy: "oneInputPerPress"\` that the validator enforces (UNVERIFIED design). It is also applied automatically when a game plugin is used. WoW executable names are UNVERIFIED; check the install folder.

### Legitimate paths
* **Keybinds**: a key sends one binding with modifiers, equivalent to a keyboard key. Multi-step logic belongs in WoW's own \`/macro\`. REPORTED consensus (above).
* **SavedVariables**: an addon declares \`## SavedVariables\` in its \`.toc\`; the file is \`WTF/Account/<ACCOUNT>/SavedVariables/<Addon>.lua\` and is written only on logout or \`/reload\`, so it is not real time. REPORTED: https://warcraft.wiki.gg/wiki/SavedVariables
* **Combat log**: \`/combatlog\` writes \`Logs/WoWCombatLog.txt\` (Advanced Combat Logging adds detail), which a plugin can tail for display only. REPORTED: https://www.archon.gg/wow/articles/help/getting-started
* Addons have no other channel out. Pixel-strip libraries exist (for example LibSerpix) but are one-way and unofficial. REPORTED: https://github.com/alex-berliner/LibSerpix . Recommendation: do not ship one.

### Other games
* **Valve Game State Integration** (CS:GO/CS2, Dota 2): \`cfg/gamestate_integration_*.cfg\` makes the game HTTP-POST JSON to a declared \`uri\`, with \`throttle\`, \`heartbeat\` and an \`auth\` token. REPORTED (the Valve wiki was behind a bot wall): https://developer.valvesoftware.com/wiki/Counter-Strike:_Global_Offensive_Game_State_Integration , https://docs.rs/crate/cs2-gsi/0.1.0/source/src/cfg.rs
* **League of Legends Live Client Data API**: \`https://127.0.0.1:2999/liveclientdata/allgamedata\`. REPORTED: https://developer.riotgames.com/league-client-apis.html
* Pattern for us: a game plugin is a local **state source** (a 127.0.0.1 listener with a token, or a file tail) that drives faces. Input remains one press, one binding.

## 4. AI-assisted authoring ("copy this prompt into your AI")
* Constrained decoding guarantees schema shape, but schema-valid output can still be semantically wrong, so validate after generation. REPORTED: https://json-schema.org/blog/posts/dottxt-case-study , https://towardsdatascience.com/your-llm-can-return-perfect-json-and-still-be-wrong/
* Anthropic offers JSON outputs and \`strict: true\` tool use. REPORTED: https://docs.aws.amazon.com/bedrock/latest/userguide/claude-messages-structured-outputs.md . A pasted chat prompt cannot use them, so our validator plus error feedback is the real guarantee (UNVERIFIED reasoning).
* Prior art: \`/llms.txt\`, a concise markdown brief for agents, now at v2.1. VERIFIED: https://llmstxt.org/ . Informal "paste this prompt, get import-ready JSON" prompts exist (for example for n8n). REPORTED: https://docsbot.ai/prompts/programming/config-file-generator . I found no product with a built-in validate-and-repair round trip (UNVERIFIED absence).

**What makes a format LLM-friendly (UNVERIFIED guidance):** a single JSON file with no binary data; closed enums for \`kind\`, key names and icon names; no absolute paths (faces use \`icon\`, \`text\`, \`color\`); integer cells \`0..14\` explained by a diagram; one spelling per field with no aliases; a \`format\` marker; defaults so most fields can be omitted; IDs in \`[a-z0-9.-]\`.

**Brief structure (Markdown, generated from the live schema and catalogue):**
1. Goal: one sentence plus the user's own wish, quoted.
2. Output rules: exactly one \`json\` code block, \`"format": "sds.profile/1"\`, no comments, no unknown keys.
3. Device: a 5x3 grid diagram with cell numbers; status cells 15-17 are display only; pixel sizes.
4. The JSON Schema, verbatim.
5. Vocabulary: action kinds, key and media names, built-in icon names, installed plugin actions with their param schemas.
6. Constraints: max chain length and max \`wait\`; one input per press in game profiles; no \`launch\`/\`text\` unless the user asked for it.
7. Two complete example profiles: one productivity, one game that follows the game rule.
8. A self-check list the AI runs before answering.
9. Repair loop: the app validates the pasted answer, then builds a follow-up prompt listing each error as JSON Pointer, expected value and value found (for example \`/pages/0/cells/3/on/press/0/key: "ctl" not in [...]\`).

## 5. Proposed manifest outline (small, versioned)

**Profile (\`*.sdsprofile.json\`), data only:**
\`\`\`
{ "format": "sds.profile/1", "id": "com.example.wow-heal", "name": "...", "version": "1.0.0",
  "device": "293SV3", "author": "...", "gamePolicy": "oneInputPerPress" | null,
  "requires": { "plugins": { "com.example.wow": "^1" } },
  "pages": [ { "id": "main", "cells": [
     { "cell": 0,
       "face": { "icon": "heal" /* or "image": "assets/x.webp" */, "text": "Heal", "color": "#1b1b1b", "fps": 10 },
       "on": { "press": [ACTION], "release": [ACTION], "hold": { "ms": 500, "do": [ACTION] } } } ] } ],
  "capabilities": ["keys"]   // optional; must equal the computed set, otherwise import fails
}
ACTION = {"kind":"hotkey","key":"f5","mods":["ctrl"]} | {"kind":"text","text":"..."} | {"kind":"wait","ms":100}
       | {"kind":"launch","path":"...","args":[]} | {"kind":"url","url":"https://..."} | {"kind":"media","key":"playPause"}
       | {"kind":"page","to":"main"} | {"kind":"profile","to":"..."} | {"kind":"plugin","action":"com.example.wow.cast","params":{}}
\`\`\`
Bundle for sharing: a ZIP holding this JSON plus \`assets/\` (images only, extension allow-list, size caps). The AI flow emits bare JSON with icon names only.

**Plugin (\`plugin.json\`):** \`format: "sds.plugin/1"\`, \`id\`, \`name\`, \`version\`, \`author\`, \`minApp\`, \`actions[]\` (\`id\`, \`name\`, \`params\` as a JSON Schema, \`gameSafe\`), \`icons\`, \`presets[]\` (profiles and macros), and \`kind\`:
* \`"data"\`: macros, presets and icons only; always safe to load.
* \`"process"\`: adds \`entry\` and \`permissions\`: [\`"keys"\`, \`"text"\`, \`"launch"\`, \`"network:127.0.0.1"\`, \`"fileRead:<glob>"\`]. It talks to \`sdd\` over the existing JSON-lines IPC, and the daemon performs its \`keys\`/\`text\` requests only when those permissions were granted.

## Recommendations
1. Separate data (profiles, presets, macro and icon packs) from code (process plugins). Ship data plugins first.
2. Profiles are JSON with no executables. The importer computes capabilities, shows exact values, and requires acceptance before the first run.
3. Add pages, \`page\`/\`profile\` navigation actions and press/release/hold triggers. Keep chains flat (no nesting, as in Elgato's Multi Action).
4. Animation: pre-baked JPEG frames, a single HID writer, a deadline heap, wall-clock frame selection, 10 fps per key by default, and a global budget measured by a spike.
5. Decode with the \`image\` crate's \`gif\`/\`png\`/\`webp\` features; all are MIT OR Apache-2.0.
6. A game policy flag enforces one input per press for WoW-like games. Game state drives faces only.
7. Generate the AI brief from the live schema and catalogue, with an error-to-prompt repair loop.

## Unknowns and the smallest experiment for each
* Aggregate throughput across N animated keys: animate all 15 keys with pre-encoded 4-6 KB frames and log the achieved fps per key and \`WriteFile\` latency.
* Whether several \`BAT\` uploads can share one \`STP\`: upload to 3 keys, send one \`STP\`, watch the panel.
* APNG and WebP disposal correctness in \`image\`: decode 3 fixtures and compare against a browser.
* WoW process names to protect: inspect the install folder.
* Elgato's profile ZIP internals: export one profile and unzip it (only needed if we want an importer).

## Sources
- https://docs.elgato.com/sdk/plugins/architecture
- https://docs.elgato.com/guidelines/stream-deck/plugins
- https://docs.elgato.com/stream-deck/profiles/packaging
- https://docs.elgato.com/guidelines/stream-deck/profiles
- https://help.elgato.com/hc/en-us/articles/360027960912-Elgato-Stream-Deck-Multi-Actions
- https://help.elgato.com/hc/en-us/articles/4410312027277-Elgato-Stream-Deck-Pages
- https://marketplace.elgato.com/learn/inspiration/Profiles-Pages-Folders
- https://help.elgato.com/hc/en-us/articles/360048424432
- https://www.powershellgallery.com/packages/ScriptDeck/0.4.1/Content/New-StreamDeckProfile.ps1
- https://github.com/nekename/OpenDeck
- https://docs.rs/crate/openaction/1.1.4/source/README.md
- https://companion.free/for-developers/module-development/connection-advanced/permissions
- https://companion.free/user-guide/v4.3/config/import-export
- https://companion.free/user-guide/v4.1/config/buttons/actions
- https://www.touch-portal.com/api/index.php?section=description_file
- https://www.touch-portal.com/blog/post/tutorials/import-plugin-guide.php
- https://github.com/oddbear/TouchPortalSDK/wiki/Create-a-.tpp-package
- https://python-elgato-streamdeck.readthedocs.io/en/0.9.3/examples/animated.html
- https://crates.io/api/v1/crates/gif , https://crates.io/api/v1/crates/png , https://crates.io/api/v1/crates/image-webp , https://crates.io/api/v1/crates/image
- https://docs.rs/image/latest/image/trait.AnimationDecoder.html
- https://www.blizzard.com/en-us/legal/fba4d00f-c7e4-4883-b8b9-1b4500a402ea/blizzard-end-user-license-agreement
- https://news.blizzard.com/en-us/article/23558957/policy-update-for-input-broadcasting-software
- https://us.forums.blizzard.com/en/wow/t/blizzard-banning-all-software-that-emulates-a-key-input/956893?page=2
- https://us.forums.blizzard.com/en/wow/t/question-regarding-eula/29994
- https://warcraft.wiki.gg/wiki/SavedVariables
- https://www.archon.gg/wow/articles/help/getting-started
- https://github.com/alex-berliner/LibSerpix
- https://developer.valvesoftware.com/wiki/Counter-Strike:_Global_Offensive_Game_State_Integration
- https://docs.rs/crate/cs2-gsi/0.1.0/source/src/cfg.rs
- https://developer.riotgames.com/league-client-apis.html
- https://json-schema.org/blog/posts/dottxt-case-study
- https://towardsdatascience.com/your-llm-can-return-perfect-json-and-still-be-wrong/
- https://docs.aws.amazon.com/bedrock/latest/userguide/claude-messages-structured-outputs.md
- https://llmstxt.org/
- https://docsbot.ai/prompts/programming/config-file-generator
