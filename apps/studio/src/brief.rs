//! The brief handed to an AI, and the strict reading of what comes back.
//!
//! A profile is plain JSON. The brief tells an AI exactly what that JSON may contain; the
//! parser here refuses anything else with a message precise enough to paste back as a repair request.

use streamdock_core::MODEL_293SV3;
use streamdock_model::{Face, Profile};

const EXAMPLE_PLAIN: &str = r##"{
  "name": "Calls",
  "brightness": 70,
  "keys": [
    { "logical": 0, "label": "Mute",
      "face": { "kind": "icon", "name": "mic", "style": "plain", "tone": "#f2eee3" },
      "alt":  { "label": "Muted", "face": { "kind": "icon", "name": "mic-off", "style": "plain", "tone": "#e5391f" } },
      "press": [ { "kind": "hotkey", "key": "m", "modifiers": ["control", "shift"], "repeat": 1 } ] },
    { "logical": 1, "label": "Talk",
      "face": { "kind": "icon", "name": "radio", "style": "plain", "tone": "#1f4fd8" },
      "press":   [ { "kind": "keyDown", "key": "t", "modifiers": ["control", "alt"] } ],
      "release": [ { "kind": "keyUp",   "key": "t", "modifiers": ["control", "alt"] } ] },
    { "logical": 15, "label": "Clock", "face": { "kind": "widget", "widget": "clock" } }
  ]
}"##;

const EXAMPLE_GAME: &str = r##"{
  "name": "Raid",
  "brightness": 70,
  "rule": "Wow.exe",
  "policy": "oneInputPerPress",
  "keys": [
    { "logical": 0, "label": "Pull",
      "face": { "kind": "icon", "name": "game/crossed-swords", "style": "arcane", "tone": "#e5391f" },
      "press": [ { "kind": "hotkey", "key": "f1", "modifiers": [], "repeat": 1 } ] },
    { "logical": 1, "label": "Potion",
      "face": { "kind": "icon", "name": "game/health-potion", "style": "arcane", "tone": "#2f6b4f" },
      "press": [ { "kind": "hotkey", "key": "f2", "modifiers": [], "repeat": 1 } ] }
  ]
}"##;

/// Three backticks, spelled so this file stays easy to quote.
const FENCE: &str = "\u{60}\u{60}\u{60}";

/// The text the user pastes into an AI chat.
pub fn brief(goal: &str) -> String {
    let goal = if goal.trim().is_empty() {
        "(describe what the profile is for)"
    } else {
        goal.trim()
    };
    let count = MODEL_293SV3.key_count();
    let icons = crate::icons::NAMES.join(", ");
    let main = streamdock_core::model::MAIN_KEY_COUNT;
    let last = count - 1;
    format!(
        "# Write a Stream Dock Studio profile\n\n\
## 1. Goal\n{goal}\n\n\
## 2. Output rules\n\
- Answer with exactly one JSON object in one json code block and nothing else.\n\
- No comments, no trailing commas, no keys that are not listed below.\n\
- Do not invent icon names, key names or step kinds: use only the lists in section 5.\n\n\
## 3. The device\n\
Stream Dock 293SV3. {main} keys in a 5 x 3 grid, numbered by \"logical\" from 0, row by row:\n\
    0  1  2  3  4\n    5  6  7  8  9\n   10 11 12 13 14\n\
and 3 status cells, logical 15, 16, 17, that only display (no press). Key faces are 95 x 95 pixels.\n\n\
## 4. Shape of the JSON\n\
Profile: {{ name (text), brightness (0-100), rule (optional: program name such as Wow.exe, makes the profile active while that program is focused), policy (optional: \"oneInputPerPress\" for games that limit automation), keys: [Key] }}\n\
Key: {{ logical (0-{last}), label (max 10 characters), face, alt (optional: second state for a toggle, {{ label, face }}), press: [Step], release: [Step] }}\n\
face: {{ \"kind\": \"icon\", \"name\": <icon>, \"style\": \"plain\"|\"arcane\"|\"tactical\", \"tone\": \"#rrggbb\" }} or {{ \"kind\": \"widget\", \"widget\": \"clock\"|\"date\"|\"text\", \"text\": \"...\" }}\n\
Use only these face kinds (images and animations are added by the user later).\n\
Step: {{ \"kind\": \"hotkey\", \"key\": <key>, \"modifiers\": [<modifier>], \"repeat\": 1 }} | {{ \"kind\": \"keyDown\" or \"keyUp\", \"key\": <key>, \"modifiers\": [...] }} (hold while pressed) | {{ \"kind\": \"typeText\", \"text\": \"...\" }} | {{ \"kind\": \"launch\", \"path\": \"...\", \"arguments\": [] }} | {{ \"kind\": \"url\", \"url\": \"https://...\" }} | {{ \"kind\": \"media\", \"key\": <media> }} | {{ \"kind\": \"wait\", \"millis\": 100 }} | {{ \"kind\": \"switchProfile\", \"name\": \"...\" }}\n\n\
## 5. Vocabulary\n\
- modifier: control, shift, alt, meta\n\
- key: a single letter or digit (lowercase), enter, tab, escape, space, backspace, delete, insert, home, end, pageup, pagedown, up, down, left, right, f1 .. f12\n\
- media: playPause, next, previous, stop, mute, volumeUp, volumeDown\n\
- style: plain (flat tile), arcane (fantasy ability icon), tactical (military stencil)\n\
- icon names (Lucide names plain, game icons start with game/): {icons}\n\n\
## 6. Constraints\n\
- Choose the icon and style that suit the purpose; vary the colours; keep labels short.\n\
- One clear action per key. Use launch and typeText only if the goal asks for them.\n\
- For a game profile set \"policy\": \"oneInputPerPress\": then every key has ONE press step (a keyDown with a matching keyUp in release counts as one), and no wait, no switchProfile, no chains.\n\
- A toggle (mute, camera) has an alt face and the same hotkey the program uses.\n\n\
## 7. Examples\n{FENCE}json\n{EXAMPLE_PLAIN}\n{FENCE}\n{FENCE}json\n{EXAMPLE_GAME}\n{FENCE}\n\n\
## 8. Check before answering\n\
Every logical is unique and below {count}; every icon name is in the list; every tone is #rrggbb; every key name is allowed; the JSON parses.\n\n\
## 9. If the app reports errors\n\
It will give each error as a path and a reason. Answer again with the whole corrected JSON.\n"
    )
}

/// The follow-up message when an answer did not pass.
pub fn repair(errors: &[String]) -> String {
    let list = errors
        .iter()
        .map(|e| format!("- {e}"))
        .collect::<Vec<_>>()
        .join("\n");
    format!("The app could not use your profile. Fix exactly these problems and answer again with the complete corrected JSON in one json code block:\n\n{list}\n")
}

/// The first JSON object in the text, with any markdown fence around it left out.
fn extract(text: &str) -> Option<&str> {
    let start = text.find('{')?;
    let end = text.rfind('}')?;
    (end > start).then(|| &text[start..=end])
}

/// Read a profile from an AI's answer or a file. Every problem found is returned, not just the first.
pub fn parse(text: &str) -> Result<Profile, Vec<String>> {
    let Some(json) = extract(text) else {
        return Err(vec!["no JSON object found in the answer".to_owned()]);
    };
    let profile: Profile = serde_json::from_str(json)
        .map_err(|e| vec![format!("line {} column {}: {e}", e.line(), e.column())])?;
    let mut errors = Vec::new();
    if profile.name.trim().is_empty() {
        errors.push("/name: must not be empty".to_owned());
    }
    if profile.brightness > 100 {
        errors.push(format!("/brightness: {} is above 100", profile.brightness));
    }
    let count = MODEL_293SV3.key_count();
    let mut seen = std::collections::BTreeSet::new();
    for (i, slot) in profile.keys.iter().enumerate() {
        let at = format!("/keys/{i}");
        if slot.logical >= count {
            errors.push(format!(
                "{at}/logical: {} does not exist; use 0 to {}",
                slot.logical,
                count - 1
            ));
        } else if !seen.insert(slot.logical) {
            errors.push(format!("{at}/logical: {} is used twice", slot.logical));
        }
        if slot.label.chars().count() > 10 {
            errors.push(format!(
                "{at}/label: {:?} is longer than 10 characters",
                slot.label
            ));
        }
        check_face(&slot.face, &format!("{at}/face"), &mut errors);
        if let Some(alt) = &slot.alt {
            check_face(&alt.face, &format!("{at}/alt/face"), &mut errors);
        }
        for (chain, steps) in [("press", &slot.press), ("release", &slot.release)] {
            for (j, step) in steps.iter().enumerate() {
                if let Err(e) = streamdock_actions::validate(step) {
                    errors.push(format!("{at}/{chain}/{j}: {e}"));
                }
            }
        }
    }
    if errors.is_empty() {
        Ok(profile)
    } else {
        Err(errors)
    }
}

fn check_face(face: &Face, at: &str, errors: &mut Vec<String>) {
    match face {
        Face::Icon { name, tone, .. } => {
            if crate::icons::svg(name).is_none() {
                errors.push(format!("{at}/name: {name:?} is not an icon in the list"));
            }
            let hex = tone.strip_prefix('#').unwrap_or("");
            if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
                errors.push(format!("{at}/tone: {tone:?} is not #rrggbb"));
            }
        }
        Face::Image | Face::Motion { .. } => errors.push(format!(
            "{at}/kind: only icon and widget faces can come from an AI"
        )),
        Face::Widget { .. } => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_examples_in_the_brief_are_themselves_valid() {
        for example in [EXAMPLE_PLAIN, EXAMPLE_GAME] {
            parse(example).unwrap_or_else(|e| panic!("{e:?}"));
        }
    }

    #[test]
    fn an_answer_wrapped_in_chatter_and_a_fence_is_accepted() {
        let answer =
            format!("Sure, here you go:\n{FENCE}json\n{EXAMPLE_PLAIN}\n{FENCE}\nHope that helps!");
        assert!(parse(&answer).is_ok());
    }

    #[test]
    fn every_problem_is_reported_with_a_path() {
        let bad = r##"{ "name": "x", "brightness": 70, "keys": [
            { "logical": 99, "label": "much too long a label",
              "face": { "kind": "icon", "name": "no-such-icon", "style": "plain", "tone": "red" },
              "press": [ { "kind": "hotkey", "key": "banana", "modifiers": [], "repeat": 1 } ] } ] }"##;
        let errors = parse(bad).expect_err("invalid");
        let all = errors.join("\n");
        for needle in [
            "/keys/0/logical",
            "/keys/0/label",
            "/keys/0/face/name",
            "/keys/0/face/tone",
            "/keys/0/press/0",
        ] {
            assert!(all.contains(needle), "missing {needle} in:\n{all}");
        }
        assert!(repair(&errors).contains("/keys/0/logical"));
    }

    #[test]
    fn the_brief_carries_the_goal_the_icons_and_the_limits() {
        let text = brief("raid keys for a healer");
        assert!(text.contains("raid keys for a healer"));
        assert!(text.contains("game/crossed-swords"));
        assert!(text.contains("oneInputPerPress"));
        assert!(text.contains("(0-17)"));
    }

    #[test]
    fn text_that_is_not_json_is_refused() {
        assert!(parse("no braces here").is_err());
        assert!(parse("{ not json }").is_err());
    }
}
