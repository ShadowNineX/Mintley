use super::*;
use std::cell::Cell;

struct Clock(Cell<u64>);
impl MonotonicClock for Clock {
    fn now_ms(&self) -> u64 {
        self.0.get()
    }
}

#[test]
fn setup_expires_is_rate_limited_and_is_consumed_once() {
    let mut enrollment = Enrollment::new(Clock(Cell::new(0)));
    let input = code([37; 16]);
    assert!(!enrollment.attempt(input.as_bytes()));
    enrollment.begin(digest(input.as_bytes()));
    assert!(!enrollment.attempt(&[0; 16]));
    assert!(!enrollment.attempt(input.as_bytes()));
    enrollment.clock.0.set(2000);
    assert!(enrollment.attempt(input.as_bytes()));
    assert!(!enrollment.attempt(input.as_bytes()));
    enrollment.begin(digest(input.as_bytes()));
    enrollment.clock.0.set(SETUP_MS + 2000);
    assert!(!enrollment.pending());
    assert!(!enrollment.attempt(input.as_bytes()));
}

#[test]
fn five_failed_attempts_and_manual_stop_both_invalidate_the_code() {
    let mut e = Enrollment::new(Clock(Cell::new(0)));
    e.begin([0; 32]);
    for i in 0..5 {
        e.clock.0.set(i * 2000);
        assert!(!e.attempt(&[0; 16]));
    }
    assert!(!e.pending());
    e.begin([0; 32]);
    e.clear();
    assert!(!e.pending());
}

#[test]
fn records_validate_password_and_format_without_storing_plaintext() {
    let input = Zeroizing::new([b'X'; 25]);
    for bad in [&input[..14], &[b'X'; 97], &[0; 25]] {
        assert!(Verifier::new(bad, [0; 16]).is_none());
    }
    let mut bytes = Zeroizing::new(Vec::new());
    Verifier::new(input.as_slice(), [1; 16])
        .unwrap()
        .encode(&mut bytes);
    assert_eq!(bytes.len(), Verifier::MAX_BYTES);
    assert!(!bytes.windows(input.len()).any(|s| s == input.as_slice()));
    let record = Verifier::decode(&bytes).unwrap();
    assert!(record.verify(input.as_slice()));
    assert!(!record.verify(&input[..24]));
    bytes[0] = 0;
    assert!(Verifier::decode(&bytes).is_none());
}
