//! The single SSH listener serializes handshakes. Enrollment is ephemeral;
//! NVS receives only a versioned salted verifier.
use crate::os::Preferences;
use crate::reports::{self, Event};
use mintley::{
    drivers::MonotonicClock,
    os::password::{Enrollment, Verifier},
};
use std::{
    io,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

struct Clock;
impl MonotonicClock for Clock {
    fn now_ms(&self) -> u64 {
        unsafe { esp_idf_sys::esp_timer_get_time() as u64 / 1000 }
    }
}

static ENROLLMENT: Mutex<Enrollment<Clock>> = Mutex::new(Enrollment::new(Clock));
static SETUP_LOGIN: AtomicBool = AtomicBool::new(false);
static SETUP_IN_PROGRESS: AtomicBool = AtomicBool::new(false);
static ISSUED: AtomicBool = AtomicBool::new(false);
static GENERATION: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
static RETRY: Mutex<Option<Instant>> = Mutex::new(None);
static CHANGING: Mutex<()> = Mutex::new(());

fn stored() -> io::Result<Option<Verifier>> {
    Preferences::open("ssh")?.key("verifier").get()
}

pub(crate) fn has_password() -> bool {
    // A read error must not permit an unauthenticated initial setup.
    !matches!(stored(), Ok(None))
}

pub(super) fn configured() -> bool {
    pending() || stored().is_ok_and(|value| value.is_some())
}

pub(crate) fn pending() -> bool {
    ENROLLMENT.lock().is_ok_and(|state| state.pending())
}

pub(crate) fn begin(verifier: [u8; 32]) -> bool {
    if super::active() || stored().is_err() {
        return false;
    }
    let Ok(mut state) = ENROLLMENT.lock() else {
        return false;
    };
    state.begin(verifier);
    ISSUED.store(true, Ordering::Release);
    true
}

pub(crate) fn generation() -> u32 {
    GENERATION.load(Ordering::Acquire)
}

pub(crate) fn poll_setup() {
    if ISSUED.load(Ordering::Acquire) && !pending() {
        super::set_enabled(false, false);
    }
}

pub(crate) fn clear_setup() {
    let Ok(_guard) = CHANGING.lock() else { return };
    clear_setup_locked();
}

pub(super) fn stop_setup(stop: impl FnOnce()) {
    if let Ok(_guard) = CHANGING.lock() {
        stop();
        clear_setup_locked();
    } else {
        stop();
    }
}

fn clear_setup_locked() {
    let issued = ISSUED.swap(false, Ordering::AcqRel);
    let in_progress = SETUP_IN_PROGRESS.swap(false, Ordering::AcqRel);
    if let Ok(mut state) = ENROLLMENT.lock() {
        state.clear();
    }
    if issued || in_progress {
        GENERATION.fetch_add(1, Ordering::AcqRel);
    }
    if issued {
        reports::publish(Event::SshSetupDone);
    }
}

pub(super) fn take_setup_login() -> bool {
    SETUP_LOGIN.swap(false, Ordering::AcqRel)
}

pub(crate) fn verify(input: &[u8]) -> bool {
    stored().is_ok_and(|record| record.is_some_and(|verifier| verifier.verify(input)))
}

pub(super) fn login(input: &[u8]) -> bool {
    let Ok(mut retry) = RETRY.lock() else {
        return false;
    };
    if retry.is_some_and(|until| Instant::now() < until) {
        return false;
    }
    let setup = ENROLLMENT.lock().is_ok_and(|mut state| {
        if !state.attempt(input) {
            return false;
        }
        ISSUED.store(false, Ordering::Release);
        SETUP_IN_PROGRESS.store(true, Ordering::Release);
        SETUP_LOGIN.store(true, Ordering::Release);
        reports::publish(Event::SshSetupDone);
        true
    });
    let accepted = setup || verify(input);
    *retry = (!accepted).then(|| Instant::now() + Duration::from_secs(2));
    accepted
}

pub(crate) fn random() -> io::Result<[u8; 16]> {
    use esp_idf_sys::wolf;
    use std::ptr;
    let rng = unsafe { wolf::wc_rng_new(ptr::null_mut(), 0, ptr::null_mut()) };
    if rng.is_null() {
        return Err(io::Error::other("RNG unavailable"));
    }
    let mut bytes = [0u8; 16];
    let status = unsafe { wolf::wc_RNG_GenerateBlock(rng, bytes.as_mut_ptr(), bytes.len() as u32) };
    unsafe { wolf::wc_rng_free(rng) };
    if status == 0 {
        Ok(bytes)
    } else {
        Err(io::Error::other("RNG failed"))
    }
}

pub(crate) fn change(input: &[u8], expected: u32, setup: bool) -> io::Result<()> {
    let verifier = Verifier::new(input, random()?).ok_or(io::ErrorKind::InvalidInput)?;
    let _guard = CHANGING
        .lock()
        .map_err(|_| io::Error::other("credential store unavailable"))?;
    if expected != generation() {
        return Err(io::ErrorKind::Interrupted.into());
    }
    if setup && super::transport::stopping() {
        return Err(io::ErrorKind::Interrupted.into());
    }
    Preferences::open("ssh")?.key("verifier").set(verifier)?;
    GENERATION.fetch_add(1, Ordering::AcqRel);
    clear_setup_locked();
    Ok(())
}
