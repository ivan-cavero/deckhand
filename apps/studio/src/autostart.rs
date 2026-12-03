//! Start-up at sign-in, through the per-user Run key (no admin rights, no service install).
//!
//! `reg.exe` does the registry work so this stays free of `unsafe`.

use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;

const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// What can be started at sign-in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Entry {
    /// `sdd`: owns the deck, no window.
    Service,
    /// `studio`: the editor window.
    Window,
}

impl Entry {
    fn value_name(self) -> &'static str {
        match self {
            Self::Service => "StreamDockStudioService",
            Self::Window => "StreamDockStudioWindow",
        }
    }

    /// The program next to this executable that the entry launches.
    /// Arguments the entry passes: the window starts hidden in the tray.
    fn args(self) -> &'static str {
        match self {
            Self::Service => "",
            Self::Window => " --background",
        }
    }

    fn program(self) -> Option<PathBuf> {
        let dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
        let name = match self {
            Self::Service => "sdd.exe",
            Self::Window => "studio.exe",
        };
        let path = dir.join(name);
        path.is_file().then_some(path)
    }
}

fn reg(args: &[&str]) -> std::io::Result<std::process::Output> {
    Command::new("reg")
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
}

/// Whether the entry is registered.
pub fn enabled(entry: Entry) -> bool {
    exists(entry.value_name())
}

/// Register or remove the entry. The error text is meant for the user.
pub fn set(entry: Entry, on: bool) -> Result<(), String> {
    if on {
        let program = entry
            .program()
            .ok_or_else(|| "The program to start was not found next to this one.".to_owned())?;
        add(entry.value_name(), &program, entry.args())
    } else {
        remove(entry.value_name())
    }
}

fn add(name: &str, program: &std::path::Path, args: &str) -> Result<(), String> {
    // Quoted: the folder may have spaces ("Stream Dock Studio").
    let command = format!("\"{}\"{args}", program.display());
    finish(reg(&[
        "add", RUN_KEY, "/v", name, "/t", "REG_SZ", "/d", &command, "/f",
    ]))
}

fn remove(name: &str) -> Result<(), String> {
    if !exists(name) {
        return Ok(());
    }
    finish(reg(&["delete", RUN_KEY, "/v", name, "/f"]))
}

fn exists(name: &str) -> bool {
    reg(&["query", RUN_KEY, "/v", name]).is_ok_and(|out| out.status.success())
}

fn finish(out: std::io::Result<std::process::Output>) -> Result<(), String> {
    let out = out.map_err(|e| format!("Could not change start-up: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!(
            "Windows refused the change: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Uses a throwaway value name and removes it, so the user's real entries are never touched.
    #[test]
    fn an_entry_can_be_added_read_back_with_its_quoted_path_and_removed() {
        let name = "StreamDockStudioTest";
        let program = std::path::Path::new(r"C:\Program Files\Some Folder\sdd.exe");
        add(name, program, " --background").expect("added");
        assert!(exists(name));
        let out = reg(&["query", RUN_KEY, "/v", name]).expect("query");
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        assert!(
            text.contains(r#""C:\Program Files\Some Folder\sdd.exe" --background"#),
            "the path is stored with its quotes: {text}"
        );
        remove(name).expect("removed");
        assert!(!exists(name));
        remove(name).expect("removing twice is fine");
    }
}
