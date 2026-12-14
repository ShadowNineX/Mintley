//! Deliver player results to the board UI or to the emulator's serial client.
#[cfg(feature = "trmnl-x")]
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

use mintley::apps::trmnl::{Frame, PlayerUpdate};

#[cfg(feature = "trmnl-x")]
const MAX_PENDING: usize = 128;

#[derive(Clone, Default)]
pub(super) struct Updates {
    #[cfg(feature = "trmnl-x")]
    pending: Arc<Mutex<VecDeque<PlayerUpdate>>>,
}

impl Updates {
    #[cfg(feature = "trmnl-x")]
    pub(super) fn take(&self) -> VecDeque<PlayerUpdate> {
        std::mem::take(&mut *self.pending.lock().unwrap())
    }

    #[cfg(feature = "trmnl-x")]
    pub(super) fn send(&self, update: PlayerUpdate) {
        let mut pending = self.pending.lock().unwrap();
        if matches!(&update, PlayerUpdate::Frame(_))
            && let Some(previous) = pending
                .iter()
                .position(|entry| matches!(entry, PlayerUpdate::Frame(_)))
        {
            pending.remove(previous);
        }
        if pending.len() == MAX_PENDING {
            // Keep the latest frame and discard the oldest other result under load.
            if matches!(pending.front(), Some(PlayerUpdate::Frame(_))) {
                pending.remove(1);
            } else {
                pending.pop_front();
            }
        }
        pending.push_back(update);
    }

    #[cfg(not(feature = "trmnl-x"))]
    pub(super) fn send(&self, update: PlayerUpdate) {
        match update {
            PlayerUpdate::State(status) => println!("MINTLEY TRMNL STATE {}", status.code()),
            PlayerUpdate::Frame(_) => unreachable!("serial frames require the encoded image"),
            PlayerUpdate::Background(enabled) => {
                println!("MINTLEY TRMNL BACKGROUND {}", u8::from(enabled));
            }
            PlayerUpdate::ImageRotation(rotation) => {
                println!("MINTLEY TRMNL IMAGE-ROTATION {}", rotation.degrees());
            }
            PlayerUpdate::Pairing {
                state,
                mac,
                friendly_id,
            } => println!(
                "MINTLEY TRMNL PAIRING {} {} {}",
                state.code(),
                mac.as_deref().unwrap_or("-"),
                friendly_id.as_deref().unwrap_or("-")
            ),
            PlayerUpdate::Account(status) => println!("MINTLEY TRMNL ACCOUNT {}", status.code()),
            PlayerUpdate::Device(device) => println!("MINTLEY TRMNL DEVICE {}", device.to_report()),
            PlayerUpdate::Preferences {
                source,
                seconds,
                fullscreen,
            } => println!(
                "MINTLEY TRMNL PREFERENCES {} {} {}",
                source.code(),
                seconds,
                u8::from(fullscreen)
            ),
        }
    }

    #[cfg(feature = "trmnl-x")]
    pub(super) fn image(&self, _bytes: &[u8], frame: Frame) {
        self.send(PlayerUpdate::Frame(frame));
    }

    #[cfg(not(feature = "trmnl-x"))]
    pub(super) fn image(&self, bytes: &[u8], _frame: Frame) {
        use mintley::apps::trmnl::wire::CHUNK_BYTES;
        use std::fmt::Write;

        println!("MINTLEY TRMNL IMAGE {}", bytes.len());
        let mut line = String::with_capacity(CHUNK_BYTES * 2);
        for chunk in bytes.chunks(CHUNK_BYTES) {
            line.clear();
            for byte in chunk {
                write!(line, "{byte:02x}").unwrap();
            }
            println!("MINTLEY TRMNL DATA {line}");
        }
        println!("MINTLEY TRMNL END");
    }
}

#[cfg(all(test, feature = "trmnl-x"))]
mod tests {
    use super::*;
    use mintley::apps::trmnl::wire::{Source, Status};

    fn frame(white: bool) -> Frame {
        let mut bmp = [0; 66];
        bmp[..2].copy_from_slice(b"BM");
        bmp[2..6].copy_from_slice(&66u32.to_le_bytes());
        bmp[10..14].copy_from_slice(&62u32.to_le_bytes());
        bmp[14..18].copy_from_slice(&40u32.to_le_bytes());
        bmp[18..22].copy_from_slice(&2u32.to_le_bytes());
        bmp[22..26].copy_from_slice(&1u32.to_le_bytes());
        bmp[26..30].copy_from_slice(&[1, 0, 1, 0]);
        bmp[34..38].copy_from_slice(&4u32.to_le_bytes());
        bmp[58..61].fill(0xff);
        bmp[62] = if white { 0x80 } else { 0 };
        Frame::decode(&bmp).unwrap()
    }

    #[test]
    fn replacement_frame_keeps_its_emission_order() {
        let updates = Updates::default();
        let worker = updates.clone();
        worker.image(&[], frame(false));
        worker.send(PlayerUpdate::State(Status::Syncing));
        worker.image(&[], frame(true));
        worker.send(PlayerUpdate::State(Status::Current));

        let mut pending = updates.take();
        assert!(matches!(
            pending.pop_front(),
            Some(PlayerUpdate::State(Status::Syncing))
        ));
        let Some(PlayerUpdate::Frame(frame)) = pending.pop_front() else {
            panic!("expected one replacement frame");
        };
        assert_eq!(frame.bitmap().gray(0, 0), 15);
        assert!(matches!(
            pending.pop_front(),
            Some(PlayerUpdate::State(Status::Current))
        ));
        assert!(pending.is_empty());
        assert!(updates.take().is_empty());
    }

    #[test]
    fn overflow_keeps_the_frame_and_orders_remaining_results() {
        let updates = Updates::default();
        updates.send(PlayerUpdate::Frame(frame(false)));
        for seconds in 0..MAX_PENDING as u32 {
            updates.send(PlayerUpdate::Preferences {
                source: Source::Local,
                seconds,
                fullscreen: false,
            });
        }

        let mut pending = updates.take();
        assert_eq!(pending.len(), MAX_PENDING);
        assert!(matches!(pending.pop_front(), Some(PlayerUpdate::Frame(_))));
        for seconds in 1..MAX_PENDING as u32 {
            assert!(matches!(
                pending.pop_front(),
                Some(PlayerUpdate::Preferences { seconds: actual, .. }) if actual == seconds
            ));
        }
        assert!(pending.is_empty());
    }
}
