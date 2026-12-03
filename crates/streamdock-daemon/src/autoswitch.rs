//! Follow the foreground application: the profile whose rule names it becomes active.

use std::collections::BTreeMap;

use streamdock_model::Profile;

/// The first profile (in name order) whose rule is `exe`, ignoring case.
///
/// A rule is an executable file name such as `Wow.exe`.
#[must_use]
pub fn profile_for(profiles: &BTreeMap<String, Profile>, exe: &str) -> Option<String> {
    profiles
        .values()
        .find(|profile| {
            profile
                .rule
                .as_deref()
                .is_some_and(|rule| rule.trim().eq_ignore_ascii_case(exe.trim()))
        })
        .map(|profile| profile.name.clone())
}

/// Reports only a *change* of the foreground executable.
///
/// Reacting to the state instead of the change would fight the user: they pick
/// another profile by hand while the game stays in front, and a poll every half
/// second would flip it straight back.
#[derive(Debug, Default)]
pub struct Tracker {
    last: Option<String>,
}

impl Tracker {
    /// Feed what is in front now. Returns the executable when it differs from the
    /// previous one, `None` otherwise. A window that cannot be inspected (`None`) is
    /// ignored: it neither triggers anything nor forgets the last known program.
    pub fn changed(&mut self, now: Option<&str>) -> Option<String> {
        let now = now?;
        if self
            .last
            .as_deref()
            .is_some_and(|last| last.eq_ignore_ascii_case(now))
        {
            return None;
        }
        self.last = Some(now.to_owned());
        Some(now.to_owned())
    }
}

/// How often the foreground window is looked at.
#[cfg(windows)]
const POLL: std::time::Duration = std::time::Duration::from_millis(500);

/// Poll the foreground window on its own thread and apply matching profiles.
#[cfg(windows)]
pub fn spawn(shared: crate::engine::Shared) {
    let started = std::thread::Builder::new()
        .name("sdd-autoswitch".into())
        .spawn(move || {
            let mut tracker = Tracker::default();
            // The process lookup is cached by pid: the window changes far more
            // rarely than a 500 ms poll.
            let mut cached: Option<(u32, Option<String>)> = None;
            loop {
                std::thread::sleep(POLL);
                let Some(pid) = crate::sys::foreground_pid() else {
                    continue;
                };
                let exe = match &cached {
                    Some((known, exe)) if *known == pid => exe.clone(),
                    _ => {
                        let exe = crate::sys::exe_of_pid(pid);
                        cached = Some((pid, exe.clone()));
                        exe
                    }
                };
                let Some(exe) = tracker.changed(exe.as_deref()) else {
                    continue;
                };
                match crate::engine::lock(&shared).auto_switch(&exe) {
                    Ok(Some(name)) => eprintln!("sdd: {exe} is in front, switched to {name:?}"),
                    Ok(None) => {}
                    Err(message) => eprintln!("sdd: auto switch for {exe}: {message}"),
                }
            }
        });
    if let Err(error) = started {
        eprintln!("sdd: cannot start the auto switch thread: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profiles() -> BTreeMap<String, Profile> {
        let mut map = BTreeMap::new();
        for (name, rule) in [
            ("Default", None),
            ("Wow", Some("Wow.exe")),
            ("Edit", Some("  premiere pro.exe ")),
            ("Wow second", Some("wow.exe")),
        ] {
            let mut profile = Profile::empty(name);
            profile.rule = rule.map(str::to_owned);
            map.insert(name.to_owned(), profile);
        }
        map
    }

    #[test]
    fn a_rule_matches_ignoring_case_and_padding() {
        let map = profiles();
        assert_eq!(profile_for(&map, "WOW.EXE").as_deref(), Some("Wow"));
        assert_eq!(
            profile_for(&map, "Premiere Pro.exe").as_deref(),
            Some("Edit")
        );
        assert_eq!(profile_for(&map, "notepad.exe"), None);
    }

    #[test]
    fn the_first_profile_in_name_order_wins_a_tie() {
        let map = profiles();
        // "Wow" sorts before "Wow second".
        assert_eq!(profile_for(&map, "wow.exe").as_deref(), Some("Wow"));
    }

    #[test]
    fn a_profile_without_a_rule_never_matches() {
        let mut map = BTreeMap::new();
        map.insert("Default".to_owned(), Profile::empty("Default"));
        assert_eq!(profile_for(&map, ""), None);
        assert_eq!(profile_for(&map, "Default"), None);
    }

    #[test]
    fn only_a_change_of_program_is_reported() {
        let mut tracker = Tracker::default();
        assert_eq!(tracker.changed(Some("Wow.exe")).as_deref(), Some("Wow.exe"));
        assert_eq!(tracker.changed(Some("wow.exe")), None, "still in front");
        assert_eq!(tracker.changed(Some("WOW.EXE")), None);
        assert_eq!(tracker.changed(None), None, "unreadable window is ignored");
        assert_eq!(
            tracker.changed(Some("Wow.exe")),
            None,
            "an unreadable window in between is not a change"
        );
        assert_eq!(
            tracker.changed(Some("explorer.exe")).as_deref(),
            Some("explorer.exe")
        );
        assert_eq!(tracker.changed(Some("Wow.exe")).as_deref(), Some("Wow.exe"));
    }
}
