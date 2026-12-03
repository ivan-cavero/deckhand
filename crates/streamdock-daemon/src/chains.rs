//! Running action chains, and making sure a key this daemon pressed never stays pressed.

use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use streamdock_actions::{Action, Executor, Modifier};

/// What performs actions. `Send + Sync` because chains run on worker threads.
pub type SharedExecutor = Arc<dyn Executor + Send + Sync>;

/// How a chain asks the daemon to switch profile.
pub type SwitchFn = Arc<dyn Fn(&str) -> Result<(), String> + Send + Sync>;

/// A key held down by a `KeyDown`: the key and the modifiers pressed with it.
pub type HeldKey = (String, Vec<Modifier>);

/// The executor for this platform.
#[cfg(windows)]
#[must_use]
pub fn default_executor() -> SharedExecutor {
    Arc::new(streamdock_actions::WindowsExecutor)
}

/// Where there is no executor, a chain fails with a clear message.
#[cfg(not(windows))]
#[must_use]
pub fn default_executor() -> SharedExecutor {
    use streamdock_actions::ActionError;
    struct Unsupported;
    impl Executor for Unsupported {
        fn perform(&self, _action: &Action) -> Result<(), ActionError> {
            Err(ActionError::Platform(
                "actions are only implemented on Windows".to_owned(),
            ))
        }
    }
    Arc::new(Unsupported)
}

/// Runs chains and remembers which keys a `KeyDown` left pressed.
pub struct Runner {
    executor: SharedExecutor,
    held: Mutex<Vec<HeldKey>>,
}

/// Same key, whatever the case, and the same modifiers in any order.
fn same_key(a: &HeldKey, key: &str, modifiers: &[Modifier]) -> bool {
    a.0.eq_ignore_ascii_case(key)
        && a.1.len() == modifiers.len()
        && a.1.iter().all(|modifier| modifiers.contains(modifier))
}

impl Runner {
    /// A runner over `executor`.
    #[must_use]
    pub fn new(executor: SharedExecutor) -> Arc<Self> {
        Arc::new(Self {
            executor,
            held: Mutex::new(Vec::new()),
        })
    }

    fn held_lock(&self) -> std::sync::MutexGuard<'_, Vec<HeldKey>> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The keys currently pressed by this daemon.
    #[must_use]
    pub fn held(&self) -> Vec<HeldKey> {
        self.held_lock().clone()
    }

    /// Run `chain` in order on this thread, stopping at the first failure.
    ///
    /// `SwitchProfile` never reaches the executor: `switch` handles it.
    ///
    /// # Errors
    ///
    /// `(index, message)` of the step that failed.
    pub fn run(
        &self,
        chain: &[Action],
        switch: &dyn Fn(&str) -> Result<(), String>,
    ) -> Result<(), (usize, String)> {
        for (index, action) in chain.iter().enumerate() {
            streamdock_actions::validate(action).map_err(|error| (index, error.to_string()))?;
            match action {
                Action::SwitchProfile { name } => {
                    switch(name).map_err(|error| (index, error))?;
                }
                Action::KeyDown { key, modifiers } => {
                    self.executor
                        .perform(action)
                        .map_err(|error| (index, error.to_string()))?;
                    let mut held = self.held_lock();
                    if !held.iter().any(|entry| same_key(entry, key, modifiers)) {
                        held.push((key.clone(), modifiers.clone()));
                    }
                }
                Action::KeyUp { key, modifiers } => {
                    let result = self.executor.perform(action);
                    // Forget it even when the release failed: retrying at shutdown would
                    // fail the same way, and the key is no longer ours to track.
                    self.held_lock()
                        .retain(|entry| !same_key(entry, key, modifiers));
                    result.map_err(|error| (index, error.to_string()))?;
                }
                other => self
                    .executor
                    .perform(other)
                    .map_err(|error| (index, error.to_string()))?,
            }
        }
        Ok(())
    }

    /// Run `chain` on its own thread: it can wait or launch programs for seconds.
    pub fn spawn(self: &Arc<Self>, chain: Vec<Action>, switch: SwitchFn) {
        let runner = Arc::clone(self);
        let spawned = thread::Builder::new()
            .name("sdd-chain".into())
            .spawn(move || {
                if let Err((index, message)) = runner.run(&chain, &*switch) {
                    eprintln!("sdd: action step {} failed: {message}", index + 1);
                }
            });
        if let Err(error) = spawned {
            eprintln!("sdd: cannot start an action thread: {error}");
        }
    }

    /// Release every key this daemon left pressed. Returns how many it released.
    ///
    /// Called on a profile switch, when the panel is lost and on shutdown, so a
    /// `KeyDown` whose `KeyUp` never came cannot leave a key stuck.
    pub fn release_all(&self) -> usize {
        let held = std::mem::take(&mut *self.held_lock());
        for (key, modifiers) in &held {
            let release = Action::KeyUp {
                key: key.clone(),
                modifiers: modifiers.clone(),
            };
            if let Err(error) = self.executor.perform(&release) {
                eprintln!("sdd: could not release {key}: {error}");
            }
        }
        held.len()
    }
}

#[cfg(test)]
pub mod tests {
    use streamdock_actions::ActionError;

    use super::*;

    /// Records what would be performed.
    #[derive(Default)]
    pub struct Recorder {
        pub seen: Mutex<Vec<Action>>,
    }

    impl Recorder {
        pub fn log(&self) -> Vec<Action> {
            self.seen
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone()
        }
    }

    impl Executor for Recorder {
        fn perform(&self, action: &Action) -> Result<(), ActionError> {
            self.seen
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(action.clone());
            Ok(())
        }
    }

    fn down(key: &str) -> Action {
        Action::KeyDown {
            key: key.into(),
            modifiers: vec![Modifier::Control],
        }
    }

    fn up(key: &str) -> Action {
        Action::KeyUp {
            key: key.into(),
            modifiers: vec![Modifier::Control],
        }
    }

    fn no_switch(_: &str) -> Result<(), String> {
        Err("no switching in this test".to_owned())
    }

    #[test]
    fn a_key_down_without_an_up_is_released_by_release_all_once() {
        let recorder = Arc::new(Recorder::default());
        let runner = Runner::new(Arc::clone(&recorder) as SharedExecutor);
        runner.run(&[down("v")], &no_switch).expect("press");
        assert_eq!(runner.held().len(), 1);
        assert_eq!(runner.release_all(), 1);
        assert!(runner.held().is_empty());
        assert_eq!(recorder.log(), vec![down("v"), up("v")]);
        assert_eq!(runner.release_all(), 0, "nothing left to release");
        assert_eq!(recorder.log().len(), 2, "no second KeyUp");
    }

    #[test]
    fn a_matching_key_up_clears_the_held_set() {
        let recorder = Arc::new(Recorder::default());
        let runner = Runner::new(Arc::clone(&recorder) as SharedExecutor);
        runner.run(&[down("V")], &no_switch).expect("press");
        runner.run(&[up("v")], &no_switch).expect("release");
        assert!(runner.held().is_empty(), "case does not matter");
        assert_eq!(runner.release_all(), 0);
    }

    #[test]
    fn pressing_twice_holds_it_once() {
        let recorder = Arc::new(Recorder::default());
        let runner = Runner::new(Arc::clone(&recorder) as SharedExecutor);
        runner
            .run(&[down("v"), down("v"), down("b")], &no_switch)
            .expect("press");
        assert_eq!(runner.held().len(), 2);
    }

    #[test]
    fn a_profile_switch_never_reaches_the_executor() {
        let recorder = Arc::new(Recorder::default());
        let runner = Runner::new(Arc::clone(&recorder) as SharedExecutor);
        let asked = Mutex::new(Vec::new());
        let switch = |name: &str| {
            asked
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(name.to_owned());
            Ok(())
        };
        runner
            .run(
                &[Action::SwitchProfile { name: "Wow".into() }, down("a")],
                &switch,
            )
            .expect("chain");
        assert_eq!(*asked.lock().expect("lock"), vec!["Wow".to_owned()]);
        assert_eq!(recorder.log(), vec![down("a")]);
    }

    #[test]
    fn a_failing_step_stops_the_chain_and_names_the_step() {
        let recorder = Arc::new(Recorder::default());
        let runner = Runner::new(Arc::clone(&recorder) as SharedExecutor);
        let error = runner
            .run(&[down("a"), down("nonsense-key"), down("b")], &no_switch)
            .expect_err("bad key");
        assert_eq!(error.0, 1);
        assert_eq!(runner.held().len(), 1, "the first step did happen");
    }
}
