//! Deliberate, authenticated inbound Bluetooth sessions.
use std::{
    ffi::c_void,
    ptr,
    sync::{Condvar, Mutex, OnceLock},
    thread,
    time::{Duration, Instant},
};

use mintley::api::native::radio::{Phase, Radio as Kind, Report};

use super::{
    ADDRESS_TYPE, ALREADY, BUSY, CENTRAL_HANDLE, CONNECT, CONNECTING, DISCONNECT, NO_CONNECTION,
    REMOTE_USER_TERMINATED, SCAN_PENDING, SCAN_RESULTS, STOPPING, ready, stop_advertising, sys,
    with_hostname,
};
use crate::reports::{radio, status as report_status};
use std::sync::atomic::Ordering::SeqCst;

const WINDOW: Duration = Duration::from_secs(60);
const SECURITY_TIMEOUT: Duration = Duration::from_secs(30);
const NUMERIC_COMPARISON: u8 = sys::BLE_SM_IOACT_NUMCMP as u8;
const ADV_COMPLETE: u8 = sys::BLE_GAP_EVENT_ADV_COMPLETE as u8;
const PASSKEY_ACTION: u8 = sys::BLE_GAP_EVENT_PASSKEY_ACTION as u8;
const ENC_CHANGE: u8 = sys::BLE_GAP_EVENT_ENC_CHANGE as u8;
const IDENTITY_RESOLVED: u8 = sys::BLE_GAP_EVENT_IDENTITY_RESOLVED as u8;
const REPEAT_PAIRING: u8 = sys::BLE_GAP_EVENT_REPEAT_PAIRING as u8;
const INVALID: i32 = sys::BLE_HS_EINVAL as i32;
const NOT_CONNECTED: i32 = sys::BLE_HS_ENOTCONN as i32;
const NOT_FOUND: i32 = sys::BLE_HS_ENOENT as i32;
const OUR_SEC: i32 = sys::BLE_STORE_OBJ_TYPE_OUR_SEC as i32;
const PEER_SEC: i32 = sys::BLE_STORE_OBJ_TYPE_PEER_SEC as i32;
const PEER_RPA: i32 = sys::BLE_STORE_OBJ_TYPE_PEER_ADDR as i32;
const OUR_KEY: u8 = 1;
const PEER_KEY: u8 = 2;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Approval {
    Waiting,
    Compare,
    Confirmed,
    ExistingBond,
}

#[derive(Clone, Copy)]
struct PendingLink {
    handle: u16,
    approval: Approval,
    resolved_peer: Option<sys::ble_addr_t>,
    saved_peer: Option<sys::ble_addr_t>,
    saved_keys: u8,
    saved_rpa: Option<sys::ble_addr_t>,
}

struct Attempt {
    id: u32,
    deadline: Instant,
    advertising: bool,
    link: Option<PendingLink>,
}

enum State {
    Idle,
    Pairing(Attempt),
    Connected(u32, u16),
    Closing {
        id: u32,
        handle: Option<u16>,
        notify_idle: bool,
    },
    Forgetting,
}

static STATE: Mutex<State> = Mutex::new(State::Idle);
static CHANGE: Condvar = Condvar::new();
static WATCHER: Mutex<Option<thread::JoinHandle<()>>> = Mutex::new(None);
// Serialize native advertisement start/stop across the radio and timeout
// threads. The state lock itself must not cross a GAP call.
static ADVERTISING: Mutex<()> = Mutex::new(());
type StoreWrite = unsafe extern "C" fn(i32, *const sys::ble_store_value) -> i32;
type StoreRead =
    unsafe extern "C" fn(i32, *const sys::ble_store_key, *mut sys::ble_store_value) -> i32;
static STORE_WRITE: OnceLock<StoreWrite> = OnceLock::new();
static STORE_READ: OnceLock<StoreRead> = OnceLock::new();

unsafe extern "C" {
    // The pinned ESP-IDF examples call this exported host-store initializer.
    fn ble_store_config_init();
}

/// Run before starting the host task so the security configuration is stable.
pub(super) fn configure() {
    unsafe {
        // The host task cannot read or modify its configuration yet.
        let config = &mut *(&raw mut sys::ble_hs_cfg);
        config.sm_io_cap = sys::BLE_SM_IO_CAP_DISP_YES_NO as u8;
        config.set_sm_bonding(1);
        config.set_sm_mitm(1);
        config.set_sm_sc(1);
        config.set_sm_sc_only(1);
        config.sm_sec_lvl = 4;
        // Request identity material so a phone using private addresses can
        // reconnect using its stored, authenticated bond.
        let keys = (sys::BLE_SM_PAIR_KEY_DIST_ENC | sys::BLE_SM_PAIR_KEY_DIST_ID) as u8;
        config.sm_our_key_dist = keys;
        config.sm_their_key_dist = keys;
    }
    unsafe {
        // This initializer installs the standard store's read/write callbacks.
        ble_store_config_init();
        let config = &mut *(&raw mut sys::ble_hs_cfg);
        if let Some(write) = config.store_write_cb {
            let _ = STORE_WRITE.set(write);
        }
        if let Some(read) = config.store_read_cb {
            let _ = STORE_READ.set(read);
        }
        config.store_write_cb = Some(write_store);
        // No callback that evicts a saved peer if the store fills.
        config.store_status_cb = None;
    }
}

fn secure_key(key: &sys::ble_store_value_sec) -> bool {
    key.ltk_present() != 0 && key.authenticated() != 0 && key.sc() != 0 && key.key_size == 16
}

unsafe extern "C" fn write_store(kind: i32, value: *const sys::ble_store_value) -> i32 {
    let Some(write) = STORE_WRITE.get() else {
        return sys::BLE_HS_ESTORE_FAIL as i32;
    };
    if kind == PEER_RPA {
        return unsafe { write_peer_address(write, value) };
    }
    if kind == OUR_SEC || kind == PEER_SEC {
        // Reject any unapproved bond before the host store can save it as a
        // side effect of a Just Works or otherwise unsupported pairing.
        let mut state = STATE.lock().unwrap();
        let Some(key) = (unsafe { value.cast::<sys::ble_store_value_sec>().as_ref() }) else {
            return INVALID;
        };
        if !STOPPING.load(SeqCst)
            && let State::Pairing(attempt) = &mut *state
            && attempt.deadline > Instant::now()
            && let Some(link) = &mut attempt.link
            && link.approval == Approval::Confirmed
            && secure_key(key)
        {
            let bit = if kind == OUR_SEC { OUR_KEY } else { PEER_KEY };
            if link.saved_keys & bit != 0
                || link.saved_peer.map_or_else(
                    || has_stored_keys_locked(key.peer_addr),
                    |peer| !same_peer(peer, key.peer_addr),
                )
            {
                // Refuse to replace an older bond even if the phone only
                // disclosed the conflicting identity during key distribution.
                return sys::BLE_HS_EAUTHEN as i32;
            }
            // The underlying callback can update RAM even if persisting to
            // NVS fails. Track this new identity before trying either write.
            link.saved_peer = Some(key.peer_addr);
            let status = unsafe { write(kind, value) };
            if status == 0 {
                link.saved_keys |= bit;
            }
            return status;
        }
        return sys::BLE_HS_EAUTHEN as i32;
    }
    unsafe { write(kind, value) }
}

unsafe fn write_peer_address(write: &StoreWrite, value: *const sys::ble_store_value) -> i32 {
    let Some(record) = (unsafe { value.cast::<sys::ble_store_value_rpa_rec>().as_ref() }) else {
        return INVALID;
    };
    let mut state = STATE.lock().unwrap();
    if !STOPPING.load(SeqCst)
        && let State::Pairing(attempt) = &mut *state
        && attempt.deadline > Instant::now()
        && let Some(link) = &mut attempt.link
        && link.approval == Approval::Confirmed
        && link.saved_keys == (OUR_KEY | PEER_KEY)
        && link
            .saved_peer
            .is_some_and(|peer| same_peer(peer, record.peer_addr))
        && link
            .resolved_peer
            .is_some_and(|peer| same_peer(peer, record.peer_addr))
        && let Some(read) = STORE_READ.get()
    {
        let key = sys::ble_store_key {
            rpa_rec: rpa_key(record.peer_rpa_addr),
        };
        let mut existing = sys::ble_store_value::default();
        // Preserve any older mapping for this address. The bond keys alone
        // are sufficient when the controller resolves the peer normally.
        if unsafe { read(PEER_RPA, &key, &mut existing) } == NOT_FOUND {
            link.saved_rpa = Some(record.peer_rpa_addr);
            return unsafe { write(PEER_RPA, value) };
        }
    }
    sys::BLE_HS_EAUTHEN as i32
}

fn same_peer(first: sys::ble_addr_t, second: sys::ble_addr_t) -> bool {
    first.type_ == second.type_ && first.val == second.val
}

fn has_stored_keys_locked(peer: sys::ble_addr_t) -> bool {
    let Some(read) = STORE_READ.get() else {
        return true;
    };
    let key = sys::ble_store_key {
        sec: sys::ble_store_key_sec {
            peer_addr: peer,
            idx: 0,
        },
    };
    let mut existing = sys::ble_store_value::default();
    // NimBLE invokes write_store with the host lock held. Call its raw store
    // reader here as the public read functions would lock the host again.
    unsafe {
        read(OUR_SEC, &key, &mut existing) != NOT_FOUND
            || read(PEER_SEC, &key, &mut existing) != NOT_FOUND
    }
}

#[cfg(feature = "trmnl-x")]
pub fn pairing_active() -> bool {
    matches!(*STATE.lock().unwrap(), State::Pairing(_))
}

pub(super) fn inbound_busy() -> bool {
    !matches!(*STATE.lock().unwrap(), State::Idle)
}

pub fn request_pairing(id: u32) -> i32 {
    if id == 0 || STOPPING.load(SeqCst) {
        return INVALID;
    }
    {
        let mut state = STATE.lock().unwrap();
        if !matches!(*state, State::Idle)
            || CONNECTING.load(SeqCst)
            || CENTRAL_HANDLE.load(SeqCst) != NO_CONNECTION
            || SCAN_PENDING.load(SeqCst)
            || SCAN_RESULTS.lock().unwrap().is_some()
        {
            return BUSY;
        }
        *state = State::Pairing(Attempt {
            id,
            deadline: Instant::now() + WINDOW,
            advertising: false,
            link: None,
        });
        let Ok(worker) = thread::Builder::new()
            .name("ble-pairing".into())
            .stack_size(4096)
            .spawn(move || watch(id))
        else {
            *state = State::Idle;
            return sys::BLE_HS_ENOMEM as i32;
        };
        *WATCHER.lock().unwrap() = Some(worker);
    }
    let status = advertise(id);
    if status != 0 {
        // The caller reports an immediate failure for this exact request.
        if let Some(attempt) = take_attempt(id) {
            reject(attempt);
        }
    } else {
        let state = STATE.lock().unwrap();
        if matches!(&*state, State::Pairing(attempt) if attempt.id == id) {
            report_status(Kind::Ble, Phase::Connecting, "Waiting for secure pairing");
        }
    }
    status
}

fn watch(id: u32) {
    let mut state = STATE.lock().unwrap();
    loop {
        let State::Pairing(attempt) = &*state else {
            return;
        };
        if attempt.id != id {
            return;
        }
        let remaining = attempt.deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            let attempt = take_attempt_locked(&mut state, id).unwrap();
            drop(state);
            fail(attempt, "Pairing timed out");
            return;
        }
        (state, _) = CHANGE.wait_timeout(state, remaining).unwrap();
    }
}

fn take_attempt_locked(state: &mut State, id: u32) -> Option<Attempt> {
    let State::Pairing(attempt) = state else {
        return None;
    };
    if attempt.id != id {
        return None;
    }
    let closing = State::Closing {
        id,
        handle: attempt.link.map(|link| link.handle),
        notify_idle: false,
    };
    let State::Pairing(attempt) = std::mem::replace(state, closing) else {
        unreachable!();
    };
    CHANGE.notify_all();
    Some(attempt)
}

fn take_attempt(id: u32) -> Option<Attempt> {
    take_attempt_locked(&mut STATE.lock().unwrap(), id)
}

fn end_report(id: u32) {
    radio(Report::PairingEnded(id));
}

fn fail(attempt: Attempt, hint: &str) {
    discard_new_keys(attempt.link);
    end_report(attempt.id);
    report_status(Kind::Ble, Phase::Error, hint);
    reject(attempt);
}

fn discard_new_keys(link: Option<PendingLink>) {
    let Some(link) = link else {
        return;
    };
    if let Some(address) = link.saved_rpa {
        let status = unsafe { sys::ble_store_delete_rpa_rec(&rpa_key(address)) };
        if status != 0 && status != NOT_FOUND {
            crate::emulator_log!("MINTLEY BLE STORE ERROR {status}");
        }
    }
    if let Some(peer) = link.saved_peer {
        let key = sys::ble_store_key_sec {
            peer_addr: peer,
            idx: 0,
        };
        // Try both halves independently if one deletion fails, and leave
        // other persistent metadata alone.
        let statuses = unsafe {
            [
                sys::ble_store_delete_our_sec(&key),
                sys::ble_store_delete_peer_sec(&key),
            ]
        };
        for status in statuses {
            if status != 0 && status != NOT_FOUND {
                crate::emulator_log!("MINTLEY BLE STORE ERROR {status}");
            }
        }
    }
}

fn rpa_key(peer_rpa_addr: sys::ble_addr_t) -> sys::ble_store_key_rpa_rec {
    sys::ble_store_key_rpa_rec {
        peer_rpa_addr,
        idx: 0,
    }
}

fn reject(attempt: Attempt) {
    if let Some(link) = attempt.link {
        let _ = terminate(attempt.id, link.handle);
    } else {
        let _advertising = ADVERTISING.lock().unwrap();
        if !matches!(*STATE.lock().unwrap(), State::Closing { id, handle: None, .. } if id == attempt.id)
        {
            return;
        }
        let status = stop_advertising();
        if status != 0 && !STOPPING.load(SeqCst) {
            unsafe { sys::ble_hs_sched_reset(status) };
        } else {
            clear_closing(&mut STATE.lock().unwrap(), attempt.id, None);
        }
    }
}

fn clear_closing(state: &mut State, expected_id: u32, expected_handle: Option<u16>) {
    if let State::Closing {
        id,
        handle,
        notify_idle,
    } = *state
        && id == expected_id
        && handle == expected_handle
    {
        *state = State::Idle;
        if notify_idle {
            report_status(Kind::Ble, Phase::Idle, "");
        }
    }
}

fn terminate(id: u32, handle: u16) -> i32 {
    let status = unsafe { sys::ble_gap_terminate(handle, REMOTE_USER_TERMINATED) };
    if status == NOT_CONNECTED {
        clear_closing(&mut STATE.lock().unwrap(), id, Some(handle));
    } else if status != 0 && status != ALREADY && !STOPPING.load(SeqCst) {
        // A live, rejected link must not linger if the close command fails.
        unsafe { sys::ble_hs_sched_reset(status) };
    }
    if status == NOT_CONNECTED || status == ALREADY {
        0
    } else {
        status
    }
}

pub fn cancel_pairing(id: u32) -> i32 {
    let Some(attempt) = take_attempt(id) else {
        return INVALID;
    };
    discard_new_keys(attempt.link);
    end_report(id);
    report_status(Kind::Ble, Phase::Idle, "Pairing canceled");
    reject(attempt);
    0
}

pub fn answer_pairing(id: u32, allow: bool) -> i32 {
    let handle = {
        let mut state = STATE.lock().unwrap();
        let State::Pairing(attempt) = &mut *state else {
            return INVALID;
        };
        let Some(link) = &mut attempt.link else {
            return INVALID;
        };
        if attempt.id != id || link.approval != Approval::Compare {
            return INVALID;
        }
        if attempt.deadline <= Instant::now() {
            return sys::BLE_HS_ETIMEOUT as i32;
        }
        if allow {
            link.approval = Approval::Confirmed;
        }
        link.handle
    };
    if !allow {
        let Some(attempt) = take_attempt(id) else {
            return INVALID;
        };
        // Invalidate the request before NimBLE may call us back synchronously.
        let _ = answer_number(handle, false);
        fail(attempt, "Pairing was declined");
        return 0;
    }
    let status = answer_number(handle, true);
    if status != 0
        && let Some(attempt) = take_attempt(id)
    {
        fail(attempt, "Could not confirm pairing");
    }
    status
}

fn answer_number(handle: u16, allow: bool) -> i32 {
    let mut response = sys::ble_sm_io::default();
    response.action = NUMERIC_COMPARISON;
    response.__bindgen_anon_1.numcmp_accept = u8::from(allow);
    unsafe { sys::ble_sm_inject_io(handle, &mut response) }
}

pub(super) fn advertise_pending() {
    let id = {
        let state = STATE.lock().unwrap();
        match &*state {
            State::Pairing(attempt) => attempt.id,
            _ => return,
        }
    };
    if advertise(id) != 0
        && let Some(attempt) = take_attempt(id)
    {
        fail(attempt, "Could not start pairing");
    }
}

pub(super) fn restart_advertising() {
    let advertising = ADVERTISING.lock().unwrap();
    if unsafe { sys::ble_gap_adv_active() } != 0 && stop_advertising() == 0 {
        if let State::Pairing(attempt) = &mut *STATE.lock().unwrap() {
            attempt.advertising = false;
        }
        drop(advertising);
        advertise_pending();
    }
}

fn advertise(id: u32) -> i32 {
    let _advertising = ADVERTISING.lock().unwrap();
    if !ready() {
        return if super::starting() {
            0
        } else {
            sys::BLE_HS_ENOTSYNCED as i32
        };
    }
    let duration = {
        let mut state = STATE.lock().unwrap();
        let State::Pairing(attempt) = &mut *state else {
            return 0;
        };
        if attempt.id != id || attempt.advertising || attempt.link.is_some() {
            return 0;
        }
        let duration = attempt.deadline.saturating_duration_since(Instant::now());
        if duration.is_zero() {
            return sys::BLE_HS_ETIMEOUT as i32;
        }
        attempt.advertising = true;
        duration.as_millis().max(1) as i32
    };
    let status = with_hostname(|name| {
        let mut fields = sys::ble_hs_adv_fields {
            flags: (sys::BLE_HS_ADV_F_DISC_GEN | sys::BLE_HS_ADV_F_BREDR_UNSUP) as u8,
            name: name.as_ptr().cast(),
            name_len: name.to_bytes().len() as u8,
            ..Default::default()
        };
        fields.set_name_is_complete(1);
        let parameters = sys::ble_gap_adv_params {
            conn_mode: sys::BLE_GAP_CONN_MODE_UND as u8,
            disc_mode: sys::BLE_GAP_DISC_MODE_GEN as u8,
            ..Default::default()
        };
        unsafe {
            let status = sys::ble_gap_adv_set_fields(&fields);
            if status != 0 {
                return status;
            }
            sys::ble_gap_adv_start(
                ADDRESS_TYPE.load(SeqCst),
                ptr::null(),
                duration,
                &parameters,
                Some(event),
                id as usize as *mut c_void,
            )
        }
    });
    if status == 0 {
        crate::emulator_log!("MINTLEY BLE ADVERTISING");
    }
    status
}

fn descriptor(handle: u16) -> Option<sys::ble_gap_conn_desc> {
    let mut descriptor = sys::ble_gap_conn_desc::default();
    (unsafe { sys::ble_gap_conn_find(handle, &mut descriptor) } == 0).then_some(descriptor)
}

fn identity(descriptor: &sys::ble_gap_conn_desc) -> sys::ble_addr_t {
    let mut peer = descriptor.peer_id_addr;
    // NimBLE's store API expects the identity's public/random base type.
    peer.type_ &= 1;
    peer
}

fn stored_bond(peer_addr: sys::ble_addr_t) -> bool {
    let key = sys::ble_store_key_sec { peer_addr, idx: 0 };
    let mut ours = sys::ble_store_value_sec::default();
    let mut theirs = sys::ble_store_value_sec::default();
    // Both halves of a Secure Connections bond use the same LTK. This also
    // rejects partial writes left by failed pairings.
    (unsafe { sys::ble_store_read_our_sec(&key, &mut ours) } == 0)
        && (unsafe { sys::ble_store_read_peer_sec(&key, &mut theirs) } == 0)
        && secure_key(&ours)
        && secure_key(&theirs)
        && ours.ltk == theirs.ltk
}

fn connected(id: u32, handle: u16) {
    let Some(descriptor) = descriptor(handle) else {
        reject_inbound(id, handle, "Could not verify the pairing link");
        return;
    };
    let existing = stored_bond(identity(&descriptor));
    {
        let mut state = STATE.lock().unwrap();
        if !STOPPING.load(SeqCst)
            && let State::Pairing(attempt) = &mut *state
            && attempt.id == id
            && attempt.deadline > Instant::now()
            && attempt.link.is_none()
            && descriptor.role == sys::BLE_GAP_ROLE_SLAVE as u8
        {
            attempt.link = Some(PendingLink {
                handle,
                approval: if existing {
                    Approval::ExistingBond
                } else {
                    Approval::Waiting
                },
                resolved_peer: None,
                saved_peer: None,
                saved_keys: 0,
                saved_rpa: None,
            });
            attempt.deadline = attempt.deadline.min(Instant::now() + SECURITY_TIMEOUT);
            CHANGE.notify_all();
        } else {
            drop(state);
            reject_inbound(id, handle, "Pairing window closed");
            return;
        }
    }
    let status = unsafe { sys::ble_gap_security_initiate(handle) };
    if status != 0
        && status != ALREADY
        && let Some(attempt) = take_attempt(id)
    {
        fail(attempt, "Could not start secure pairing");
    }
}

fn reject_inbound(id: u32, handle: u16, hint: &str) {
    {
        let mut state = STATE.lock().unwrap();
        if let Some(attempt) = take_attempt_locked(&mut state, id) {
            *state = State::Closing {
                id,
                handle: Some(handle),
                notify_idle: false,
            };
            end_report(attempt.id);
            report_status(Kind::Ble, Phase::Error, hint);
        }
    }
    let _ = terminate(id, handle);
}

fn compare_number(id: u32, handle: u16, action: u8, number: u32) {
    {
        let mut state = STATE.lock().unwrap();
        if let State::Pairing(attempt) = &mut *state
            && attempt.id == id
            && attempt.deadline > Instant::now()
            && let Some(link) = &mut attempt.link
            && link.handle == handle
            && link.approval == Approval::Waiting
            && action == NUMERIC_COMPARISON
            && number <= 999_999
        {
            link.approval = Approval::Compare;
            radio(Report::Pairing(id, number));
            return;
        }
    }
    if let Some(attempt) = take_attempt(id) {
        fail(attempt, "The other device did not offer numeric comparison");
    }
}

fn encryption_changed(id: u32, handle: u16, status: i32) {
    let secured_peer = (status == 0)
        .then(|| descriptor(handle))
        .flatten()
        .and_then(|descriptor| {
            let security = descriptor.sec_state;
            let peer = identity(&descriptor);
            (security.encrypted() != 0
                && security.authenticated() != 0
                && security.bonded() != 0
                && security.key_size() == 16
                && stored_bond(peer))
            .then_some(peer)
        });
    let mut state = STATE.lock().unwrap();
    if let State::Pairing(attempt) = &*state
        && attempt.id == id
        && attempt.link.is_some_and(|link| link.handle == handle)
    {
        let approved = attempt.link.is_some_and(|link| {
            link.approval == Approval::ExistingBond
                || (link.approval == Approval::Confirmed
                    && link.saved_keys == (OUR_KEY | PEER_KEY)
                    && link
                        .saved_peer
                        .zip(secured_peer)
                        .is_some_and(|(saved, peer)| same_peer(saved, peer)))
        });
        if !STOPPING.load(SeqCst)
            && secured_peer.is_some()
            && approved
            && attempt.deadline > Instant::now()
        {
            *state = State::Connected(id, handle);
            CHANGE.notify_all();
            end_report(id);
            crate::emulator_log!("MINTLEY BLE CONNECTED");
            report_status(Kind::Ble, Phase::Connected, "Secure pairing");
        } else if let Some(attempt) = take_attempt_locked(&mut state, id) {
            drop(state);
            fail(attempt, "Secure pairing failed");
        }
    } else if secured_peer.is_none()
        && matches!(*state, State::Connected(active_id, active) if active_id == id && active == handle)
    {
        *state = State::Closing {
            id,
            handle: Some(handle),
            notify_idle: true,
        };
        drop(state);
        let _ = terminate(id, handle);
    }
}

fn disconnected(id: u32, handle: u16) {
    let mut state = STATE.lock().unwrap();
    match &*state {
        State::Pairing(attempt)
            if attempt.id == id && attempt.link.is_some_and(|link| link.handle == handle) =>
        {
            let attempt = take_attempt_locked(&mut state, id).unwrap();
            drop(state);
            discard_new_keys(attempt.link);
            clear_closing(&mut STATE.lock().unwrap(), id, Some(handle));
            end_report(id);
            report_status(Kind::Ble, Phase::Error, "Pairing connection closed");
        }
        State::Connected(active_id, active) if *active_id == id && *active == handle => {
            *state = State::Idle;
            report_status(Kind::Ble, Phase::Idle, "");
        }
        _ => clear_closing(&mut state, id, Some(handle)),
    }
}

unsafe extern "C" fn event(event: *mut sys::ble_gap_event, arg: *mut c_void) -> i32 {
    let id = arg as usize as u32;
    if let Some(event) = unsafe { event.as_ref() } {
        match event.type_ {
            CONNECT => {
                let connect = unsafe { event.__bindgen_anon_1.connect };
                if connect.status == 0 {
                    connected(id, connect.conn_handle);
                } else if let Some(attempt) = take_attempt(id) {
                    fail(attempt, "Pairing connection failed");
                }
            }
            DISCONNECT => {
                let disconnect = unsafe { event.__bindgen_anon_1.disconnect };
                disconnected(id, disconnect.conn.conn_handle);
            }
            ADV_COMPLETE => {
                let reason = unsafe { event.__bindgen_anon_1.adv_complete.reason };
                let mut state = STATE.lock().unwrap();
                if reason != 0
                    && matches!(&*state, State::Pairing(attempt) if attempt.link.is_none())
                    && let Some(attempt) = take_attempt_locked(&mut state, id)
                {
                    // This callback means the controller has stopped
                    // advertising. Avoid a second stop on its host task.
                    *state = State::Idle;
                    end_report(attempt.id);
                    report_status(Kind::Ble, Phase::Idle, "Pairing window ended");
                }
            }
            PASSKEY_ACTION => {
                let key = unsafe { event.__bindgen_anon_1.passkey };
                compare_number(id, key.conn_handle, key.params.action, key.params.numcmp);
            }
            ENC_CHANGE => {
                let encryption = unsafe { event.__bindgen_anon_1.enc_change };
                encryption_changed(id, encryption.conn_handle, encryption.status);
            }
            IDENTITY_RESOLVED => {
                let identity = unsafe { event.__bindgen_anon_1.identity_resolved };
                let mut state = STATE.lock().unwrap();
                if let State::Pairing(attempt) = &mut *state
                    && attempt.id == id
                    && let Some(link) = &mut attempt.link
                    && link.handle == identity.conn_handle
                {
                    link.resolved_peer = Some(identity.peer_id_addr);
                }
            }
            REPEAT_PAIRING => {
                if let Some(attempt) = take_attempt(id) {
                    fail(attempt, "Forget the old pairing before pairing again");
                }
                return sys::BLE_GAP_REPEAT_PAIRING_IGNORE as i32;
            }
            _ => (),
        }
    }
    0
}

pub(super) fn disconnect() -> Option<i32> {
    let mut state = STATE.lock().unwrap();
    match &*state {
        State::Pairing(attempt) => {
            let id = attempt.id;
            drop(state);
            Some(cancel_pairing(id))
        }
        State::Connected(id, handle) => {
            let (id, handle) = (*id, *handle);
            *state = State::Closing {
                id,
                handle: Some(handle),
                notify_idle: true,
            };
            drop(state);
            Some(terminate(id, handle))
        }
        _ => None,
    }
}

pub(super) fn stop() {
    let mut state = STATE.lock().unwrap();
    let old = std::mem::replace(&mut *state, State::Idle);
    CHANGE.notify_all();
    drop(state);
    if let State::Pairing(attempt) = old {
        discard_new_keys(attempt.link);
        end_report(attempt.id);
    }
}

/// Called only by the radio task, while the host can still process cleanup.
pub(super) fn prepare_for_power_off() {
    let id = match &*STATE.lock().unwrap() {
        State::Pairing(attempt) => Some(attempt.id),
        _ => None,
    };
    if let Some(id) = id {
        let _ = cancel_pairing(id);
    }
    // A worker that already took the attempt may still be calling NimBLE.
    // Wait with both mutexes released and never from a host callback.
    let worker = WATCHER.lock().unwrap().take();
    if let Some(worker) = worker {
        let _ = worker.join();
    }
}

pub fn forget_pairings() -> i32 {
    if STOPPING.load(SeqCst) {
        return INVALID;
    }
    {
        let mut state = STATE.lock().unwrap();
        if !matches!(*state, State::Idle)
            || CONNECTING.load(SeqCst)
            || CENTRAL_HANDLE.load(SeqCst) != NO_CONNECTION
            || SCAN_PENDING.load(SeqCst)
            || SCAN_RESULTS.lock().unwrap().is_some()
        {
            return BUSY;
        }
        *state = State::Forgetting;
    }
    // The NimBLE-owned store contains only Bluetooth settings and bond data.
    let status = unsafe { sys::ble_store_clear() };
    *STATE.lock().unwrap() = State::Idle;
    status
}
