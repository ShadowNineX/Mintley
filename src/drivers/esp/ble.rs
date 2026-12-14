use std::{
    ffi::{CStr, c_void},
    ptr, slice,
    sync::{
        Condvar, Mutex,
        atomic::{AtomicBool, AtomicU8, AtomicU16, Ordering::SeqCst},
    },
    time::{Duration, Instant},
};

use esp_idf_sys::{self as sys, EspError};
use mintley::{
    api::native::radio::{Phase, Radio as Kind, Report},
    api::request::{MAX_PAYLOAD_BYTES, Status},
    drivers::ble_scan::{Observation, ScanResults},
};

use crate::reports::{radio, status as report_status};

mod pairing;
#[cfg(feature = "trmnl-x")]
pub use pairing::pairing_active;
pub use pairing::{answer_pairing, cancel_pairing, forget_pairings, request_pairing};

const NAME: &CStr = c"Mintley";
// The legacy primary advertisement has two headers and a flags byte.
const ADVERTISED_NAME_LEN: usize = 26;
const SCAN_MS: i32 = 5000;
const CONNECT_MS: i32 = 10000;
const CONNECT: u8 = sys::BLE_GAP_EVENT_CONNECT as u8;
const DISCONNECT: u8 = sys::BLE_GAP_EVENT_DISCONNECT as u8;
const DISCOVERY: u8 = sys::BLE_GAP_EVENT_DISC as u8;
const DISCOVERY_DONE: u8 = sys::BLE_GAP_EVENT_DISC_COMPLETE as u8;
const NO_CONNECTION: u16 = sys::BLE_HS_CONN_HANDLE_NONE as u16;
const REMOTE_USER_TERMINATED: u8 = sys::ble_error_codes_BLE_ERR_REM_USER_CONN_TERM as u8;
const ALREADY: i32 = sys::BLE_HS_EALREADY as i32;
const BUSY: i32 = sys::BLE_HS_EBUSY as i32;

static STOPPING: AtomicBool = AtomicBool::new(true);
const NO_ADDRESS: u8 = u8::MAX;
static ADDRESS_TYPE: AtomicU8 = AtomicU8::new(NO_ADDRESS);
static SYNCED: AtomicBool = AtomicBool::new(false);
static SCAN_PENDING: AtomicBool = AtomicBool::new(false);
static CONNECTING: AtomicBool = AtomicBool::new(false);
static CANCEL_CONNECTION: AtomicBool = AtomicBool::new(false);
static CENTRAL_HANDLE: AtomicU16 = AtomicU16::new(NO_CONNECTION);
static SCAN_RESULTS: Mutex<Option<ScanResults>> = Mutex::new(None);
static HOSTNAME: Mutex<Option<[u8; ADVERTISED_NAME_LEN + 1]>> = Mutex::new(None);

fn with_hostname<T>(call: impl FnOnce(&CStr) -> T) -> T {
    let configured = *HOSTNAME.lock().unwrap();
    let name = configured
        .as_ref()
        .and_then(|bytes| CStr::from_bytes_until_nul(bytes).ok())
        .unwrap_or(NAME);
    call(name)
}

fn apply_gap_name() -> i32 {
    with_hostname(|name| unsafe { sys::ble_svc_gap_device_name_set(name.as_ptr()) })
}

/// Use the configured display name on the next advertisement and host startup.
pub fn set_hostname(hostname: &str) {
    if hostname.is_empty()
        || hostname.len() > ADVERTISED_NAME_LEN
        || !hostname
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b' ' | b'-'))
    {
        return;
    }
    let mut name = [0; ADVERTISED_NAME_LEN + 1];
    name[..hostname.len()].copy_from_slice(hostname.as_bytes());
    {
        let mut configured = HOSTNAME.lock().unwrap();
        if *configured == Some(name) {
            return;
        }
        *configured = Some(name);
    }
    if ready() {
        let status = apply_gap_name();
        if status != 0 {
            crate::emulator_log!("MINTLEY BLE NAME ERROR {status}");
        } else {
            pairing::restart_advertising();
        }
    }
}

struct ReadWait {
    token: usize,
    connection: u16,
    result: Option<Result<Vec<u8>, Status>>,
}
#[derive(Clone, Copy)]
pub struct Peer {
    pub address: [u8; 6],
    pub address_type: u8,
}

struct ReadState {
    peer: Option<Peer>,
    connection: u16,
    next_token: usize,
    pending: Option<ReadWait>,
}
static READ_STATE: Mutex<ReadState> = Mutex::new(ReadState {
    peer: None,
    connection: NO_CONNECTION,
    next_token: 1,
    pending: None,
});
static READ_READY: Condvar = Condvar::new();

fn clear_connection() {
    if let Ok(mut state) = READ_STATE.lock() {
        state.peer = None;
        state.connection = NO_CONNECTION;
        if let Some(wait) = &mut state.pending {
            wait.result = Some(Err(Status::Failed));
        }
        READ_READY.notify_all();
    }
}

pub fn connected_peer() -> Option<Peer> {
    let state = READ_STATE.lock().ok()?;
    state.peer.filter(|_| state.connection != NO_CONNECTION)
}

pub fn starting() -> bool {
    !SYNCED.load(SeqCst)
}

fn ready() -> bool {
    !starting() && !STOPPING.load(SeqCst) && ADDRESS_TYPE.load(SeqCst) != NO_ADDRESS
}

pub fn connecting() -> bool {
    CONNECTING.load(SeqCst)
}

/// NimBLE's ble_hs_stop preempts GAP activity and terminates connections.
/// A standing link alone must not veto an authorized suspend.
pub fn power_off() -> Result<(), EspError> {
    let invalid_state = || EspError::from_infallible::<{ sys::ESP_ERR_INVALID_STATE as i32 }>();
    if !SYNCED.load(SeqCst) || STOPPING.swap(true, SeqCst) {
        return Err(invalid_state());
    }
    // Prevent callbacks from restarting advertising while NimBLE stops.
    pairing::prepare_for_power_off();
    if let Err(error) = EspError::convert(unsafe { sys::nimble_port_stop() }) {
        STOPPING.store(false, SeqCst);
        return Err(error);
    }
    pairing::stop();
    SYNCED.store(false, SeqCst);
    ADDRESS_TYPE.store(NO_ADDRESS, SeqCst);
    EspError::convert(unsafe { sys::nimble_port_deinit() })?;
    SCAN_PENDING.store(false, SeqCst);
    CONNECTING.store(false, SeqCst);
    CANCEL_CONNECTION.store(false, SeqCst);
    CENTRAL_HANDLE.store(NO_CONNECTION, SeqCst);
    *SCAN_RESULTS.lock().unwrap() = None;
    clear_connection();
    Ok(())
}

pub fn start() -> Result<(), EspError> {
    // Set up the GAP/GATT services and callback before starting the NimBLE host task.
    unsafe {
        if let Err(error) = EspError::convert(sys::nimble_port_init()) {
            let internal = sys::MALLOC_CAP_INTERNAL | sys::MALLOC_CAP_8BIT;
            let psram = sys::MALLOC_CAP_SPIRAM | sys::MALLOC_CAP_8BIT;
            eprintln!(
                "Bluetooth host initialization failed ({error}). Largest free blocks: internal {} B, PSRAM {} B.",
                sys::heap_caps_get_largest_free_block(internal),
                sys::heap_caps_get_largest_free_block(psram),
            );
            return Err(error);
        }
        sys::ble_hs_cfg.sync_cb = Some(host_synced);
        sys::ble_hs_cfg.reset_cb = Some(host_reset);
        pairing::configure();
        sys::ble_svc_gap_init();
        sys::ble_svc_gatt_init();
        if apply_gap_name() != 0 {
            sys::nimble_port_deinit();
            return Err(EspError::from_infallible::<{ sys::ESP_FAIL as i32 }>());
        }
        STOPPING.store(false, SeqCst);
        sys::nimble_port_freertos_init(Some(host_task));
    }
    Ok(())
}

unsafe extern "C" fn host_task(_: *mut c_void) {
    // NimBLE invokes this only as its FreeRTOS host task.
    unsafe {
        sys::nimble_port_run();
        sys::nimble_port_freertos_deinit();
    }
}

unsafe extern "C" fn host_reset(_: i32) {
    SYNCED.store(false, SeqCst);
    ADDRESS_TYPE.store(NO_ADDRESS, SeqCst);
    pairing::stop();
}

unsafe extern "C" fn host_synced() {
    let mut address_type = 0;
    let status = unsafe { sys::ble_hs_id_infer_auto(0, &mut address_type) };
    if status != 0 {
        // The host did synchronize, so it can be stopped safely even without
        // a usable local address. Reject GAP work until a successful sync.
        ADDRESS_TYPE.store(NO_ADDRESS, SeqCst);
        SYNCED.store(true, SeqCst);
        pairing::stop();
        SCAN_PENDING.store(false, SeqCst);
        crate::emulator_log!("MINTLEY BLE ERROR {status}");
        report_status(Kind::Ble, Phase::Error, "Address unavailable");
        return;
    }
    ADDRESS_TYPE.store(address_type, SeqCst);
    SYNCED.store(true, SeqCst);
    let _ = apply_gap_name();
    if SCAN_PENDING.swap(false, SeqCst) {
        let status = scan();
        if status != 0 {
            report_status(Kind::Ble, Phase::Error, format!("Scan failed ({status})"));
        }
    } else {
        pairing::advertise_pending();
    }
}

pub fn request_scan() -> i32 {
    if STOPPING.load(SeqCst) {
        return sys::BLE_HS_ENOTSYNCED as i32;
    }
    if pairing::inbound_busy() {
        return BUSY;
    }
    SCAN_PENDING.store(true, SeqCst);
    if !SYNCED.load(SeqCst) || !SCAN_PENDING.swap(false, SeqCst) {
        return 0;
    }
    scan()
}

fn scan() -> i32 {
    if !ready() {
        return sys::BLE_HS_ENOTSYNCED as i32;
    }
    if pairing::inbound_busy() || CONNECTING.load(SeqCst) {
        return BUSY;
    }
    if unsafe { sys::ble_gap_disc_active() } != 0 {
        return 0;
    }
    {
        let mut results = SCAN_RESULTS.lock().unwrap();
        if results.is_some() {
            return 0;
        }
        let Ok(reserved) = ScanResults::try_new() else {
            return sys::BLE_HS_ENOMEM as i32;
        };
        *results = Some(reserved);
    }
    let mut parameters = sys::ble_gap_disc_params::default();
    parameters.set_passive(0);
    // Let scan responses reach the host even when the controller has seen
    // earlier advertisements from this address. Merge repeats here instead.
    parameters.set_filter_duplicates(0);
    radio(Report::Reset(Kind::Ble));
    report_status(Kind::Ble, Phase::Scanning, "");
    // NimBLE copies these discovery parameters before returning.
    let status = unsafe {
        sys::ble_gap_disc(
            ADDRESS_TYPE.load(SeqCst),
            SCAN_MS,
            &parameters,
            Some(discovery_event),
            ptr::null_mut(),
        )
    };
    if status != 0 {
        *SCAN_RESULTS.lock().unwrap() = None;
    }
    status
}

unsafe extern "C" fn discovery_event(event: *mut sys::ble_gap_event, _: *mut c_void) -> i32 {
    // The discovery data and any pointers inside it are valid only during the callback.
    if let Some(event) = unsafe { event.as_ref() } {
        match event.type_ {
            DISCOVERY => collect_device(unsafe { &event.__bindgen_anon_1.disc }),
            DISCOVERY_DONE => finish_scan(unsafe { event.__bindgen_anon_1.disc_complete.reason }),
            _ => (),
        }
    }
    0
}

fn collect_device(report: &sys::ble_gap_disc_desc) {
    let address_type = report.addr.type_;
    if address_type > sys::BLE_ADDR_RANDOM_ID as u8 {
        return;
    }
    let mut address = report.addr.val;
    address.reverse();
    let data = if report.length_data != 0
        && report.length_data <= sys::BLE_HS_ADV_MAX_SZ as u8
        && !report.data.is_null()
    {
        // NimBLE owns the bounded payload for this callback.
        unsafe { slice::from_raw_parts(report.data, usize::from(report.length_data)) }
    } else {
        &[]
    };
    let event_type = u32::from(report.event_type);
    let connectable = matches!(
        event_type,
        sys::BLE_HCI_ADV_RPT_EVTYPE_ADV_IND | sys::BLE_HCI_ADV_RPT_EVTYPE_DIR_IND
    );
    if let Some(results) = SCAN_RESULTS.lock().unwrap().as_mut() {
        results.observe(Observation {
            address,
            address_type,
            rssi: report.rssi,
            connectable,
            data,
        });
    }
}

fn finish_scan(reason: i32) {
    {
        // Keep the result batch and its final state before any new scan's reset.
        let mut pending = SCAN_RESULTS.lock().unwrap();
        let Some(results) = pending.take() else {
            return;
        };
        if STOPPING.load(SeqCst) || CONNECTING.load(SeqCst) {
            return;
        }
        if reason == 0 {
            for device in results.devices() {
                if let Some(report) = Report::ble_entry(
                    device.address,
                    device.address_type,
                    device.rssi,
                    device.connectable,
                    device.name(),
                ) {
                    radio(report);
                }
            }
            let phase = if CENTRAL_HANDLE.load(SeqCst) == NO_CONNECTION {
                Phase::Ready
            } else {
                Phase::Connected
            };
            report_status(Kind::Ble, phase, "");
        } else {
            report_status(
                Kind::Ble,
                Phase::Error,
                format!("Scan interrupted ({reason})"),
            );
        }
    }
}

pub fn connect(mut address: [u8; 6], address_type: u8) -> i32 {
    if !ready() {
        return sys::BLE_HS_ENOTSYNCED as i32;
    }
    if pairing::inbound_busy()
        || CENTRAL_HANDLE.load(SeqCst) != NO_CONNECTION
        || CONNECTING.swap(true, SeqCst)
    {
        return BUSY;
    }
    if unsafe { sys::ble_gap_disc_active() } != 0 {
        let status = unsafe { sys::ble_gap_disc_cancel() };
        if status != 0 && status != ALREADY {
            CONNECTING.store(false, SeqCst);
            return status;
        }
        *SCAN_RESULTS.lock().unwrap() = None;
    }
    if let Ok(mut state) = READ_STATE.lock() {
        state.peer = Some(Peer {
            address,
            address_type,
        });
        state.connection = NO_CONNECTION;
    } else {
        CONNECTING.store(false, SeqCst);
        return BUSY;
    }
    address.reverse();
    let peer = sys::ble_addr_t {
        type_: address_type,
        val: address,
    };
    CANCEL_CONNECTION.store(false, SeqCst);
    report_status(Kind::Ble, Phase::Connecting, "");
    // NimBLE uses this descriptor synchronously to submit the connection request.
    let status = unsafe {
        sys::ble_gap_connect(
            ADDRESS_TYPE.load(SeqCst),
            &peer,
            CONNECT_MS,
            ptr::null(),
            Some(central_event),
            ptr::null_mut(),
        )
    };
    if status != 0 {
        CONNECTING.store(false, SeqCst);
        clear_connection();
    }
    status
}

fn stop_advertising() -> i32 {
    if unsafe { sys::ble_gap_adv_active() } == 0 {
        return 0;
    }
    let status = unsafe { sys::ble_gap_adv_stop() };
    if status == ALREADY { 0 } else { status }
}

unsafe extern "C" fn central_event(event: *mut sys::ble_gap_event, _: *mut c_void) -> i32 {
    // NimBLE supplies a live event whose type selects the active union member.
    if let Some(event) = unsafe { event.as_ref() } {
        match event.type_ {
            CONNECT => {
                let connect = unsafe { event.__bindgen_anon_1.connect };
                let cancel = CANCEL_CONNECTION.swap(false, SeqCst);
                if connect.status == 0 {
                    CENTRAL_HANDLE.store(connect.conn_handle, SeqCst);
                    if !cancel && let Ok(mut state) = READ_STATE.lock() {
                        state.connection = connect.conn_handle;
                    }
                    CONNECTING.store(false, SeqCst);
                    if !cancel
                        || unsafe {
                            sys::ble_gap_terminate(connect.conn_handle, REMOTE_USER_TERMINATED)
                        } != 0
                    {
                        report_status(Kind::Ble, Phase::Connected, "");
                    }
                } else {
                    clear_connection();
                    CONNECTING.store(false, SeqCst);
                    if cancel {
                        report_status(Kind::Ble, Phase::Idle, "");
                    } else {
                        report_status(Kind::Ble, Phase::Error, "Connection failed");
                    }
                }
            }
            DISCONNECT => {
                CENTRAL_HANDLE.store(NO_CONNECTION, SeqCst);
                clear_connection();
                report_status(Kind::Ble, Phase::Idle, "");
            }
            _ => (),
        }
    }
    0
}

pub fn disconnect() -> i32 {
    if STOPPING.load(SeqCst) {
        return sys::BLE_HS_ENOTSYNCED as i32;
    }
    if let Some(status) = pairing::disconnect() {
        return status;
    }
    let handle = CENTRAL_HANDLE.load(SeqCst);
    if handle != NO_CONNECTION {
        // Stop new app reads as soon as the user requests disconnection.
        clear_connection();
        return unsafe { sys::ble_gap_terminate(handle, REMOTE_USER_TERMINATED) };
    }
    if CONNECTING.load(SeqCst) {
        CANCEL_CONNECTION.store(true, SeqCst);
        return unsafe { sys::ble_gap_conn_cancel() };
    }
    report_status(Kind::Ble, Phase::Idle, "");
    0
}

/// Read an ATT characteristic value from the device already selected and
/// connected by the user. This does not start the radio or initiate a connection.
/// The result is a single bounded ATT read, not a long-read operation.
pub fn read_connected(peer: [u8; 6], attribute: u16) -> Result<Vec<u8>, Status> {
    if attribute == 0 {
        return Err(Status::Invalid);
    }
    if !ready() {
        return Err(Status::Failed);
    }
    let (token, connection) = {
        let mut state = READ_STATE.lock().map_err(|_| Status::Failed)?;
        if state.peer.map(|p| p.address) != Some(peer) || state.connection == NO_CONNECTION {
            return Err(Status::Failed);
        }
        if state.pending.is_some() {
            return Err(Status::Capacity);
        }
        let token = state.next_token;
        state.next_token = token.checked_add(1).ok_or(Status::Capacity)?;
        let connection = state.connection;
        state.pending = Some(ReadWait {
            token,
            connection,
            result: None,
        });
        (token, connection)
    };
    // The integer token is carried as an opaque value, never dereferenced.
    // It remains unique for the process lifetime, including after a timeout.
    let status = unsafe {
        sys::ble_gattc_read(
            connection,
            attribute,
            Some(read_complete),
            token as *mut c_void,
        )
    };
    let mut state = READ_STATE.lock().map_err(|_| Status::Failed)?;
    if status != 0 {
        if state
            .pending
            .as_ref()
            .is_some_and(|wait| wait.token == token)
        {
            state.pending = None;
        }
        return Err(if status == BUSY || status == ALREADY {
            Status::Capacity
        } else {
            Status::Failed
        });
    }
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let Some(wait) = state.pending.as_mut().filter(|wait| wait.token == token) else {
            return Err(Status::Failed);
        };
        if let Some(result) = wait.result.take() {
            state.pending = None;
            return result;
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            state.pending = None;
            return Err(Status::Failed);
        }
        let (next, _) = READ_READY
            .wait_timeout(state, remaining)
            .map_err(|_| Status::Failed)?;
        state = next;
    }
}

unsafe extern "C" fn read_complete(
    connection: u16,
    error: *const sys::ble_gatt_error,
    attribute: *mut sys::ble_gatt_attr,
    argument: *mut c_void,
) -> i32 {
    let token = argument as usize;
    let Ok(mut state) = READ_STATE.lock() else {
        return 0;
    };
    let Some(wait) = state
        .pending
        .as_mut()
        .filter(|wait| wait.token == token && wait.connection == connection)
    else {
        return 0;
    };
    if wait.result.is_some() {
        return 0;
    }
    let result = (|| {
        let error = unsafe { error.as_ref() }.ok_or(Status::Failed)?;
        if error.status != 0 {
            return Err(Status::Failed);
        }
        let attribute = unsafe { attribute.as_ref() }.ok_or(Status::Failed)?;
        if attribute.om.is_null() {
            return Err(Status::Failed);
        }
        // One extra byte detects values that exceed the SDK payload limit.
        let mut bytes = [0u8; MAX_PAYLOAD_BYTES + 1];
        let mut count = 0u16;
        let rc = unsafe {
            sys::ble_hs_mbuf_to_flat(
                attribute.om,
                bytes.as_mut_ptr().cast(),
                bytes.len() as u16,
                &mut count,
            )
        };
        if rc != 0 {
            return Err(Status::Failed);
        }
        if usize::from(count) > MAX_PAYLOAD_BYTES {
            return Err(Status::Capacity);
        }
        Ok(bytes[..usize::from(count)].to_vec())
    })();
    wait.result = Some(result);
    READ_READY.notify_all();
    0
}
