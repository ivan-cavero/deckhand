//! `sdd`: the Stream Dock daemon.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::io::ErrorKind;
use std::process::ExitCode;
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use streamdock_daemon::engine::Engine;
use streamdock_daemon::STARTED;
use streamdock_daemon::{server, supervisor};
use streamdock_model::{config, paths};

fn main() -> ExitCode {
    let _ = STARTED.set(Instant::now());
    // Owning the socket is the single-instance lock.
    let listener = match streamdock_ipc::listen() {
        Ok(listener) => listener,
        // A second daemon fails with AddrInUse or, on Windows, "access denied"
        // (the pipe name is taken). Either way, if someone answers, it is running.
        Err(error) if error.kind() == ErrorKind::AddrInUse || streamdock_ipc::connect().is_ok() => {
            eprintln!("sdd: already running");
            return ExitCode::SUCCESS;
        }
        Err(error) => {
            eprintln!("sdd: cannot open the socket: {error}");
            return ExitCode::FAILURE;
        }
    };
    let Some(dir) = paths::default_config_dir() else {
        eprintln!("sdd: no config directory on this platform");
        return ExitCode::FAILURE;
    };
    match paths::migrate_legacy(&dir) {
        Ok(true) => eprintln!("sdd: copied the previous config into {}", dir.display()),
        Ok(false) => {}
        Err(error) => eprintln!("sdd: could not migrate the previous config: {error}"),
    }
    let config = match config::load(&dir) {
        Ok(config) => config,
        Err(error) => {
            eprintln!("sdd: cannot read the config in {}: {error}", dir.display());
            return ExitCode::FAILURE;
        }
    };

    let (stop, stopped) = channel();
    let shared = Arc::new(Mutex::new(Engine::new(dir, config, stop)));
    {
        let shared = Arc::clone(&shared);
        thread::spawn(move || supervisor::run(&shared));
    }
    {
        let shared = Arc::clone(&shared);
        thread::spawn(move || server::run(&listener, &shared));
    }
    #[cfg(windows)]
    streamdock_daemon::autoswitch::spawn(Arc::clone(&shared));
    let _ = stopped.recv();
    // Let the reply to the shutdown request reach its client.
    thread::sleep(Duration::from_millis(100));
    ExitCode::SUCCESS
}
