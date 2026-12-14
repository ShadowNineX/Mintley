//! Password records and short-lived, single-use enrollment for the system SSH listener.
use mintley_core::preferences::Record;
use mintley_hal::MonotonicClock;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use zeroize::Zeroize;
pub use zeroize::Zeroizing;

const ROUNDS: u32 = 600_000;
pub const MAX_PASSWORD: usize = 96;
pub const CODE_LEN: usize = 16;
pub const SETUP_MS: u64 = 300_000;

pub struct Verifier {
    salt: [u8; 16],
    derived: [u8; 32],
}

fn valid(input: &[u8]) -> bool {
    (15..=MAX_PASSWORD).contains(&input.len()) && input.iter().all(|b| matches!(*b, b' '..=b'~'))
}

impl Verifier {
    pub fn new(password: &[u8], salt: [u8; 16]) -> Option<Self> {
        if !valid(password) {
            return None;
        }
        let mut derived = [0; 32];
        pbkdf2::pbkdf2_hmac::<Sha256>(password, &salt, ROUNDS, &mut derived);
        Some(Self { salt, derived })
    }
    pub fn verify(&self, password: &[u8]) -> bool {
        Self::new(password, self.salt)
            .is_some_and(|other| bool::from(self.derived.ct_eq(&other.derived)))
    }
}

impl Drop for Verifier {
    fn drop(&mut self) {
        self.derived.zeroize();
    }
}

impl Record for Verifier {
    const MAX_BYTES: usize = 53;
    fn encode(&self, out: &mut Vec<u8>) {
        out.push(1);
        out.extend_from_slice(&ROUNDS.to_le_bytes());
        out.extend_from_slice(&self.salt);
        out.extend_from_slice(&self.derived);
    }
    fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() != Self::MAX_BYTES || bytes[0] != 1 || bytes[1..5] != ROUNDS.to_le_bytes() {
            return None;
        }
        Some(Self {
            salt: bytes[5..21].try_into().ok()?,
            derived: bytes[21..].try_into().ok()?,
        })
    }
}

/// 80 random bits encoded without ambiguous characters, for display only.
pub fn code(mut random: [u8; CODE_LEN]) -> Zeroizing<String> {
    const ALPHABET: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    for byte in &mut random {
        *byte = ALPHABET[usize::from(*byte & 31)];
    }
    let text = Zeroizing::new(String::from_utf8(random.to_vec()).expect("ASCII alphabet"));
    random.zeroize();
    text
}

pub fn digest(code: &[u8]) -> [u8; 32] {
    Sha256::digest(code).into()
}

struct Setup {
    verifier: [u8; 32],
    expires: u64,
    remaining: u8,
}

pub struct Enrollment<C> {
    clock: C,
    setup: Option<Setup>,
    retry_at: u64,
}

impl<C: MonotonicClock> Enrollment<C> {
    pub const fn new(clock: C) -> Self {
        Self {
            clock,
            setup: None,
            retry_at: 0,
        }
    }
    pub fn begin(&mut self, verifier: [u8; 32]) {
        self.setup = Some(Setup {
            verifier,
            expires: self.clock.now_ms().saturating_add(SETUP_MS),
            remaining: 5,
        });
    }
    pub fn clear(&mut self) {
        self.setup = None;
    }
    pub fn pending(&self) -> bool {
        self.setup
            .as_ref()
            .is_some_and(|setup| self.clock.now_ms() < setup.expires)
    }
    pub fn attempt(&mut self, input: &[u8]) -> bool {
        let now = self.clock.now_ms();
        if !self.pending() {
            self.clear();
            return false;
        }
        if now < self.retry_at {
            return false;
        }
        let Some(setup) = self.setup.as_mut() else {
            return false;
        };
        let allowed = input.len() == CODE_LEN && bool::from(setup.verifier.ct_eq(&digest(input)));
        setup.remaining -= 1;
        if allowed || setup.remaining == 0 {
            self.clear();
        }
        if !allowed {
            self.retry_at = now.saturating_add(2000);
        }
        allowed
    }
}

#[cfg(test)]
#[path = "../../tests/services/password.rs"]
mod tests;
