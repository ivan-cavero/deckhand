//! A panel that records what is written to it. Tests only: no hardware is involved.

use std::sync::{Arc, Mutex, PoisonError};

use streamdock_core::{DeviceInfo, StreamDockDevice, Transport, MODEL_293SV3};

use crate::link::{Deck, DeckLink};

/// Everything written to the fake panel, one entry per 1025-byte report.
#[derive(Debug, Default, Clone)]
pub struct Recorded(Arc<Mutex<Vec<Vec<u8>>>>);

impl Recorded {
    /// Every report written so far.
    pub fn writes(&self) -> Vec<Vec<u8>> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// How many command reports (those with the `CRT` header) carry `opcode`.
    pub fn count(&self, opcode: &[u8]) -> usize {
        self.writes()
            .iter()
            .filter(|report| {
                report.get(1..4) == Some(b"CRT") && report.get(6..6 + opcode.len()) == Some(opcode)
            })
            .count()
    }

    /// Forget what was written.
    pub fn reset(&self) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }
}

#[derive(Debug)]
struct Wire(Recorded);

impl Transport for Wire {
    fn write(&self, data: &[u8]) -> std::io::Result<usize> {
        (self.0)
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(data.to_vec());
        Ok(data.len())
    }

    fn read_timeout(&self, _buffer: &mut [u8], _timeout_ms: i32) -> std::io::Result<usize> {
        Ok(0)
    }

    fn get_feature_report(&self, _buffer: &mut [u8]) -> std::io::Result<usize> {
        Err(std::io::Error::other("no feature reports"))
    }

    fn get_input_report(&self, _buffer: &mut [u8]) -> std::io::Result<usize> {
        Err(std::io::Error::other("no input report"))
    }
}

/// A deck over the recording transport.
pub struct MockDeck {
    device: Mutex<StreamDockDevice>,
}

impl MockDeck {
    /// The deck and the record of what is written to it.
    pub fn pair() -> (Deck, Recorded) {
        let log = Recorded::default();
        let device = StreamDockDevice::from_transport(
            Box::new(Wire(log.clone())),
            DeviceInfo::for_model("mock", MODEL_293SV3),
        );
        let deck: Deck = Arc::new(Self {
            device: Mutex::new(device),
        });
        (deck, log)
    }
}

impl DeckLink for MockDeck {
    fn run(
        &self,
        job: &mut dyn FnMut(&StreamDockDevice) -> streamdock_core::Result<()>,
    ) -> streamdock_core::Result<()> {
        let device = self.device.lock().unwrap_or_else(PoisonError::into_inner);
        job(&device)
    }

    fn is_connected(&self) -> bool {
        true
    }

    fn firmware(&self) -> Option<String> {
        Some("mock".to_owned())
    }
}
