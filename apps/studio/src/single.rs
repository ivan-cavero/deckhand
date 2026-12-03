//! One window at a time. The first instance owns a local UDP port; a second launch sends it a
//! "show" datagram and quits, so opening the program again brings the hidden window back.

use std::net::UdpSocket;

use winit::event_loop::EventLoopProxy;

use crate::{Tray, UserEvent};

const ADDRESS: &str = "127.0.0.1:49731";
const SHOW: &[u8] = b"streamdock-studio:show";

/// True when this is the first instance (and now listens); false when another one was told to show itself.
pub fn claim(proxy: EventLoopProxy<UserEvent>) -> bool {
    match UdpSocket::bind(ADDRESS) {
        Ok(socket) => {
            std::thread::spawn(move || {
                let mut buffer = [0_u8; 64];
                while let Ok((n, _)) = socket.recv_from(&mut buffer) {
                    if &buffer[..n] == SHOW
                        && proxy.send_event(UserEvent::Tray(Tray::Open)).is_err()
                    {
                        break;
                    }
                }
            });
            true
        }
        Err(_) => {
            if let Ok(socket) = UdpSocket::bind("127.0.0.1:0") {
                let _ = socket.send_to(SHOW, ADDRESS);
            }
            false
        }
    }
}
