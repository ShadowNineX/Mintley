use mintley::drivers::iqs323::SNAPSHOT_LEN;

const TIMESTAMP_LEN: usize = size_of::<u32>();
const RECORD_LEN: usize = TIMESTAMP_LEN + SNAPSHOT_LEN;

/// Replay IQS323 snapshots over UART using their capture timestamps. Each
/// record starts with '&', then the LE timestamp and six registers in hex.
#[derive(Default)]
pub struct TouchInput {
    frame: [u8; RECORD_LEN * 2],
    len: Option<usize>,
}

pub struct Sample {
    pub timestamp_ms: u64,
    pub registers: [u8; SNAPSHOT_LEN],
}

impl TouchInput {
    pub fn start_frame(&mut self) {
        self.len = Some(0);
    }

    pub fn receive(&mut self, byte: u8) -> Option<Option<Sample>> {
        let len = self.len?;
        if byte == b'\n' {
            self.len = None;
            if len == self.frame.len()
                && let Some(record) = self.decode()
            {
                let (timestamp, snapshot) = record.split_at(TIMESTAMP_LEN);
                let now_ms = u32::from_le_bytes(timestamp.try_into().unwrap());
                return Some(Some(Sample {
                    timestamp_ms: u64::from(now_ms),
                    registers: snapshot.try_into().unwrap(),
                }));
            }
        } else if byte != b'\r' {
            if let Some(slot) = self.frame.get_mut(len) {
                *slot = byte;
            }
            self.len = Some((len + 1).min(self.frame.len() + 1));
        }
        Some(None)
    }

    fn decode(&self) -> Option<[u8; RECORD_LEN]> {
        let mut bytes = [0; RECORD_LEN];
        for (pair, byte) in self.frame.chunks_exact(2).zip(&mut bytes) {
            let high = char::from(pair[0]).to_digit(16)? as u8;
            let low = char::from(pair[1]).to_digit(16)? as u8;
            *byte = (high << 4) | low;
        }
        Some(bytes)
    }
}
