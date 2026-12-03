//! The local socket: one thread per client, one outbox per client.

use std::io::BufReader;
use std::sync::mpsc::channel;
use std::sync::Arc;
use std::thread;

use streamdock_ipc::{read_message, write_message, ClientMessage, Listener, ServerMessage, Stream};

use crate::engine::{lock, Shared};

/// Accept clients until the process ends.
pub fn run(listener: &Listener, shared: &Shared) {
    use streamdock_ipc::ListenerExt;
    for connection in listener.incoming() {
        let Ok(stream) = connection else { continue };
        let shared = Shared::clone(shared);
        thread::spawn(move || serve(&shared, stream));
    }
}

fn serve(shared: &Shared, stream: Stream) {
    let stream = Arc::new(stream);
    let (outbox, inbox) = channel::<ServerMessage>();
    let id = lock(shared).subscribe(outbox.clone());

    // One writer per client, so a reply and an event never interleave on a line.
    let writer_stream = Arc::clone(&stream);
    thread::spawn(move || {
        for message in inbox {
            if write_message(&mut &*writer_stream, &message).is_err() {
                break;
            }
        }
    });

    let mut reader = BufReader::new(&*stream);
    while let Ok(Some(ClientMessage {
        id: request_id,
        request,
    })) = read_message(&mut reader)
    {
        let result = lock(shared).handle(request);
        let reply = match result {
            Ok(response) => ServerMessage::Reply {
                id: request_id,
                response,
            },
            Err(message) => ServerMessage::Failure {
                id: request_id,
                message,
            },
        };
        if outbox.send(reply).is_err() {
            break;
        }
    }
    lock(shared).unsubscribe(id);
}
