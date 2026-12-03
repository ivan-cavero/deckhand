//! The wire between the daemon (`sdd`) and anything that controls it.
//!
//! One local socket (a named pipe on Windows), one JSON document per line.
//! The client sends [`ClientMessage`]s with an id; the daemon answers each with
//! a [`ServerMessage::Reply`] or [`ServerMessage::Failure`] carrying the same
//! id, and pushes [`ServerMessage::Event`]s whenever something happens on the
//! deck, whether or not anyone asked.
//!
//! Images never travel over the socket: the daemon reads them from the paths in
//! the config, so a message stays a few hundred bytes.

use std::io::{self, BufRead, Read, Write};

pub use interprocess::local_socket::traits::ListenerExt;
use interprocess::local_socket::{prelude::*, GenericNamespaced, ListenerOptions};
pub use interprocess::local_socket::{Listener, Stream};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use streamdock_model::Config;

/// Name of the local socket. On Windows this is `\\.\pipe\streamdock-studio`.
pub const SOCKET_NAME: &str = "streamdock-studio";
/// Longest line either side accepts. A config with many chains is far below
/// this; anything larger is a bug or an attack, not a message.
pub const MAX_LINE: u64 = 1 << 20;

/// What a client can ask the daemon to do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Request {
    /// Connection, firmware and active profile.
    GetState,
    /// The whole persisted document.
    GetConfig,
    /// Add an empty profile.
    CreateProfile { name: String },
    /// Remove a profile.
    DeleteProfile { name: String },
    /// Paint a profile on the deck and make it the active one.
    ApplyProfile { name: String },
    /// Create or replace a profile with the one given. `previous` is the name it had when the
    /// editor loaded it, so a rename replaces instead of duplicating. Everything is validated first.
    PutProfile {
        profile: Box<streamdock_model::Profile>,
        previous: Option<String>,
    },
    /// Replace the splash the deck shows at power-on. **Irreversible without the factory image**:
    /// the daemon refuses unless `confirm` is true.
    SetBootLogo { path: String, confirm: bool },
    /// Backlight, 0..=100.
    SetBrightness { percent: u8 },
    /// Wake the panel.
    Wake,
    /// Put the panel to sleep.
    Sleep,
    /// Stop the daemon.
    Shutdown,
}

/// The daemon's answer to a request that succeeded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Response {
    /// Done; nothing to report.
    Ok,
    /// Answer to [`Request::GetState`].
    State(DaemonState),
    /// Answer to [`Request::GetConfig`].
    Config(Box<Config>),
}

/// What is true about the daemon right now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DaemonState {
    /// Whether the panel is open and answering.
    pub connected: bool,
    /// Firmware string, when the panel has been read.
    pub firmware: Option<String>,
    /// Profile currently on the panel.
    pub active: Option<String>,
    /// Daemon version, so a UI can notice it is talking to an old one.
    pub version: String,
}

/// Something that happened, pushed to every connected client.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Event {
    /// A key went down or up.
    Key {
        /// Id the panel reported.
        key_id: u8,
        /// Logical control, when the model knows the id.
        logical: Option<usize>,
        /// `true` for a press.
        pressed: bool,
        /// Milliseconds the key was held, on a release.
        held_ms: Option<u64>,
    },
    /// The panel appeared or went away.
    Connection { connected: bool },
    /// The persisted document changed.
    ConfigChanged,
}

/// A request with the id its answer will carry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClientMessage {
    pub id: u64,
    pub request: Request,
}

/// Everything the daemon writes to a client.
///
/// Tagged `kind`, not `type`: an event carries its own `type` field and two
/// fields with one name would collide.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ServerMessage {
    /// The request with this id succeeded.
    Reply { id: u64, response: Response },
    /// The request with this id failed, with a message for a person.
    Failure { id: u64, message: String },
    /// Unsolicited.
    Event(Event),
}

/// Write one message as a line.
///
/// # Errors
///
/// Returns the IO error from the writer, or `InvalidData` if encoding fails.
pub fn write_message<T: Serialize>(writer: &mut impl Write, message: &T) -> io::Result<()> {
    let mut line = serde_json::to_vec(message)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    line.push(b'\n');
    writer.write_all(&line)?;
    writer.flush()
}

/// Read one message. `None` means the peer closed the connection.
///
/// # Errors
///
/// `InvalidData` for a line that is not a valid message or is longer than
/// [`MAX_LINE`]; otherwise the reader's IO error.
pub fn read_message<T: DeserializeOwned>(reader: &mut impl BufRead) -> io::Result<Option<T>> {
    let mut line = Vec::new();
    let read = reader
        .by_ref()
        .take(MAX_LINE + 1)
        .read_until(b'\n', &mut line)?;
    if read == 0 {
        return Ok(None);
    }
    if line.last() != Some(&b'\n') && read as u64 > MAX_LINE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "message too long",
        ));
    }
    serde_json::from_slice(&line)
        .map(Some)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

fn socket_name() -> io::Result<interprocess::local_socket::Name<'static>> {
    use interprocess::local_socket::ToNsName;
    SOCKET_NAME.to_ns_name::<GenericNamespaced>()
}

/// Listen for clients. Fails if another daemon already owns the socket.
///
/// # Errors
///
/// Returns the IO error from the platform; `AddrInUse` means a daemon is running.
pub fn listen() -> io::Result<interprocess::local_socket::Listener> {
    ListenerOptions::new().name(socket_name()?).create_sync()
}

/// Connect to a running daemon.
///
/// # Errors
///
/// Returns the IO error; `NotFound` or a refused connection means no daemon.
pub fn connect() -> io::Result<Stream> {
    Stream::connect(socket_name()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_round_trips_through_a_line() {
        let message = ClientMessage {
            id: 7,
            request: Request::PutProfile {
                profile: Box::new(streamdock_model::Profile::empty("Work")),
                previous: Some("Old".into()),
            },
        };
        let mut wire = Vec::new();
        write_message(&mut wire, &message).expect("write");
        assert_eq!(wire.last(), Some(&b'\n'));
        let back: ClientMessage = read_message(&mut wire.as_slice())
            .expect("read")
            .expect("one");
        assert_eq!(back, message);
    }

    #[test]
    fn the_boot_logo_request_carries_its_confirmation() {
        let line = serde_json::to_string(&Request::SetBootLogo {
            path: "a.png".into(),
            confirm: false,
        })
        .expect("json");
        assert_eq!(
            line,
            r#"{"type":"setBootLogo","path":"a.png","confirm":false}"#
        );
    }

    #[test]
    fn end_of_stream_is_none_not_an_error() {
        let empty: &[u8] = &[];
        let result: Option<ClientMessage> = read_message(&mut &*empty).expect("eof");
        assert!(result.is_none());
    }

    #[test]
    fn garbage_is_invalid_data() {
        let mut input: &[u8] = b"not json\n";
        let error = read_message::<ClientMessage>(&mut input).expect_err("garbage");
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn an_oversized_line_is_refused_before_it_is_parsed() {
        let huge = vec![b'a'; usize::try_from(MAX_LINE).unwrap_or(0) + 10];
        let error = read_message::<ClientMessage>(&mut huge.as_slice()).expect_err("too long");
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn events_use_a_stable_tag() {
        let line =
            serde_json::to_string(&ServerMessage::Event(Event::ConfigChanged)).expect("json");
        assert_eq!(line, r#"{"kind":"event","type":"configChanged"}"#);
    }
}
