//! A tiny command-line client for the daemon, for development and scripting.
//!
//! `ctl state`, `ctl config`, `ctl apply NAME`, `ctl wake`, `ctl sleep`,
//! `ctl brightness 60`, `ctl watch` (print events), `ctl shutdown`.

use std::io::BufReader;
use std::process::ExitCode;

use streamdock_ipc::{read_message, write_message, ClientMessage, Request, ServerMessage};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let request = match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["state"] => Request::GetState,
        ["config"] => Request::GetConfig,
        ["apply", name] => Request::ApplyProfile {
            name: (*name).to_owned(),
        },
        ["wake"] => Request::Wake,
        ["sleep"] => Request::Sleep,
        ["shutdown"] => Request::Shutdown,
        ["brightness", percent] => match percent.parse() {
            Ok(percent) => Request::SetBrightness { percent },
            Err(_) => return usage(),
        },
        ["key", profile, logical, image] => match logical.parse() {
            Ok(logical) => Request::SetKeyImage {
                profile: (*profile).to_owned(),
                logical,
                image: Some((*image).to_owned()),
            },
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
                println!(
                    "{}",
                    serde_json::to_string_pretty(&message).unwrap_or_default()
                );
                return ExitCode::SUCCESS;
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
        "usage: ctl state | config | apply NAME | wake | sleep | brightness N | key PROFILE N IMAGE | watch | shutdown"
    );
    ExitCode::FAILURE
}
