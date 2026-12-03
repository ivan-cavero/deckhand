//! The link to the daemon (`sdd`).
//!
//! A background thread connects to the local socket, starting the daemon if nobody
//! owns it, reads every message and hands it to the window through an event-loop
//! proxy. Requests are written from the UI thread; they are a few hundred bytes.

use std::io::BufReader;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use streamdock_ipc::{
    read_message, write_message, ClientMessage, DaemonState, Event, Request, Response,
    ServerMessage, Stream,
};
use streamdock_model::Config;
use winit::event_loop::EventLoopProxy;

use crate::UserEvent;

/// What the network thread tells the window.
#[derive(Debug)]
pub enum NetMsg {
    /// Connected; the daemon's first answer will follow.
    Online,
    /// The link dropped; the thread keeps trying.
    Offline,
    State(DaemonState),
    Config(Box<Config>),
    Event(Event),
    /// A request failed; the text is meant for a person.
    Failed {
        request: u64,
        message: String,
    },
    /// A request succeeded and has nothing to carry.
    Done {
        request: u64,
    },
}

/// Handle used by the UI thread to send requests.
#[derive(Clone)]
pub struct Net {
    stream: Arc<Mutex<Option<Arc<Stream>>>>,
    next: Arc<AtomicU64>,
}

impl Net {
    /// Send a request; returns its id, or `None` if there is no link right now.
    pub fn send(&self, request: Request) -> Option<u64> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let stream = self.stream.lock().ok()?.clone()?;
        write_message(&mut &*stream, &ClientMessage { id, request }).ok()?;
        Some(id)
    }
}

/// Start the thread. The returned handle stays valid across reconnects.
pub fn start(proxy: EventLoopProxy<UserEvent>) -> Net {
    let net = Net {
        stream: Arc::new(Mutex::new(None)),
        next: Arc::new(AtomicU64::new(1)),
    };
    let shared = net.clone();
    std::thread::Builder::new()
        .name("studio-net".into())
        .spawn(move || run(&shared, &proxy))
        .ok();
    net
}

fn tell(proxy: &EventLoopProxy<UserEvent>, message: NetMsg) {
    let _ = proxy.send_event(UserEvent::Net(message));
}

fn run(net: &Net, proxy: &EventLoopProxy<UserEvent>) {
    let mut started_daemon = false;
    loop {
        match streamdock_ipc::connect() {
            Ok(stream) => {
                started_daemon = false;
                serve(net, proxy, stream);
            }
            Err(_) => {
                if !started_daemon {
                    started_daemon = true;
                    start_daemon();
                }
                std::thread::sleep(Duration::from_millis(300));
            }
        }
    }
}

fn serve(net: &Net, proxy: &EventLoopProxy<UserEvent>, stream: Stream) {
    let stream = Arc::new(stream);
    if let Ok(mut slot) = net.stream.lock() {
        *slot = Some(Arc::clone(&stream));
    }
    tell(proxy, NetMsg::Online);
    net.send(Request::GetState);
    net.send(Request::GetConfig);
    let mut reader = BufReader::new(&*stream);
    while let Ok(Some(message)) = read_message::<ServerMessage>(&mut reader) {
        let out = match message {
            ServerMessage::Reply { id, response } => match response {
                Response::State(state) => NetMsg::State(state),
                Response::Config(config) => NetMsg::Config(config),
                Response::Ok => NetMsg::Done { request: id },
            },
            ServerMessage::Failure { id, message } => NetMsg::Failed {
                request: id,
                message,
            },
            ServerMessage::Event(event) => NetMsg::Event(event),
        };
        tell(proxy, out);
    }
    if let Ok(mut slot) = net.stream.lock() {
        *slot = None;
    }
    tell(proxy, NetMsg::Offline);
}

/// Start `sdd` next to this executable (or from PATH), detached and without a console window.
fn start_daemon() {
    use std::os::windows::process::CommandExt;
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let beside = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join("sdd.exe")));
    let program = beside
        .filter(|path| path.is_file())
        .unwrap_or_else(|| "sdd.exe".into());
    let _ = std::process::Command::new(program)
        .creation_flags(DETACHED_PROCESS | CREATE_NO_WINDOW)
        .spawn();
}
