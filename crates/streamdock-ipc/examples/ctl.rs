//! A tiny command-line client for the daemon, for development and scripting.
//!
//! `ctl state`, `ctl config`, `ctl apply NAME`, `ctl create NAME`, `ctl delete NAME`,
//! `ctl put-profile FILE.json [PREVIOUS]` (a `Profile` as JSON; PREVIOUS is the name it had
//! before a rename), `ctl boot-logo PATH [--confirm]`, `ctl wake`, `ctl sleep`,
//! `ctl brightness 60`, `ctl watch` (print events), `ctl shutdown`.
//!
//! `boot-logo` without `--confirm` is refused by the daemon: it overwrites the splash
//! stored in the panel.

use std::io::BufReader;
use std::process::ExitCode;

use streamdock_ipc::{read_message, write_message, ClientMessage, Request, ServerMessage};
use streamdock_model::Profile;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let request = match args.as_slice() {
        ["state"] => Request::GetState,
        ["config"] => Request::GetConfig,
        ["apply", name] => Request::ApplyProfile {
            name: (*name).to_owned(),
        },
        ["create", name] => Request::CreateProfile {
            name: (*name).to_owned(),
        },
        ["delete", name] => Request::DeleteProfile {
            name: (*name).to_owned(),
        },
        ["put-profile", file, rest @ ..] if rest.len() <= 1 => {
            let profile = match std::fs::read_to_string(file)
                .map_err(|error| error.to_string())
                .and_then(|text| {
                    serde_json::from_str::<Profile>(&text).map_err(|error| error.to_string())
                }) {
                Ok(profile) => profile,
                Err(error) => {
                    eprintln!("{file}: {error}");
                    return ExitCode::FAILURE;
                }
            };
            Request::PutProfile {
                profile: Box::new(profile),
                previous: rest.first().map(|name| (*name).to_owned()),
            }
        }
        ["boot-logo", path, rest @ ..] if rest.iter().all(|flag| *flag == "--confirm") => {
            Request::SetBootLogo {
                path: (*path).to_owned(),
                confirm: !rest.is_empty(),
            }
        }
        ["wake"] => Request::Wake,
        ["sleep"] => Request::Sleep,
        ["shutdown"] => Request::Shutdown,
        ["brightness", percent] => match percent.parse() {
            Ok(percent) => Request::SetBrightness { percent },
            Err(_) => return usage(),
        },
        ["watch"] => return watch(),
        _ => return usage(),
    };
    let Ok(stream) = streamdock_ipc::connect() else {
        eprintln!("no daemon is running (start sdd)");
        return ExitCode::FAILURE;
    };
    if write_message(&mut &stream, &ClientMessage { id: 1, request }).is_err() {
        return ExitCode::FAILURE;
    }
    let mut reader = BufReader::new(&stream);
    loop {
        match read_message::<ServerMessage>(&mut reader) {
            Ok(Some(ServerMessage::Event(_))) => {}
            Ok(Some(message)) => {
                let failed = matches!(message, ServerMessage::Failure { .. });
                println!(
                    "{}",
                    serde_json::to_string_pretty(&message).unwrap_or_default()
                );
                return if failed {
                    ExitCode::FAILURE
                } else {
                    ExitCode::SUCCESS
                };
            }
            _ => return ExitCode::FAILURE,
        }
    }
}

fn watch() -> ExitCode {
    let Ok(stream) = streamdock_ipc::connect() else {
        eprintln!("no daemon is running (start sdd)");
        return ExitCode::FAILURE;
    };
    let mut reader = BufReader::new(&stream);
    while let Ok(Some(message)) = read_message::<ServerMessage>(&mut reader) {
        println!("{}", serde_json::to_string(&message).unwrap_or_default());
    }
    ExitCode::SUCCESS
}

fn usage() -> ExitCode {
    eprintln!(
        "usage: ctl state | config | apply NAME | create NAME | delete NAME | put-profile FILE.json [PREVIOUS] \
         | boot-logo PATH [--confirm] | wake | sleep | brightness N | watch | shutdown"
    );
    ExitCode::FAILURE
}
