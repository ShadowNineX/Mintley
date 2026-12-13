use std::{
    ffi::{CStr, c_void},
    ptr, slice,
    sync::atomic::{AtomicBool, AtomicU8, AtomicU16, Ordering::SeqCst},
};

use esp_idf_sys::{self as sys, EspError};

use super::Hex;

const NAME: &CStr = c"Mintley";
// NimBLE's BLE_HS_FOREVER macro is INT32_MAX.
const FOREVER: i32 = i32::MAX;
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
static ADDRESS_TYPE: AtomicU8 = AtomicU8::new(0);
static SYNCED: AtomicBool = AtomicBool::new(false);
static SCAN_PENDING: AtomicBool = AtomicBool::new(false);
static PERIPHERAL_CONNECTED: AtomicBool = AtomicBool::new(false);
static CONNECTING: AtomicBool = AtomicBool::new(false);
static CANCEL_CONNECTION: AtomicBool = AtomicBool::new(false);
static CENTRAL_HANDLE: AtomicU16 = AtomicU16::new(NO_CONNECTION);

#[cfg(feature = "trmnl-x")]
pub fn prepare_sleep() -> Result<(), EspError> {
    if !SYNCED.load(SeqCst)
        || CONNECTING.load(SeqCst)
        || PERIPHERAL_CONNECTED.load(SeqCst)
        || CENTRAL_HANDLE.load(SeqCst) != NO_CONNECTION
        || SCAN_PENDING.load(SeqCst)
        || unsafe { sys::ble_gap_disc_active() } != 0
    {
        return Err(EspError::from_infallible::<
            { sys::ESP_ERR_INVALID_STATE as i32 },
        >());
    }
    power_off()
}

/// Explicit power-off allows NimBLE's ble_hs_stop to preempt GAP activity
/// and terminate connections. Sleep above only stops an idle host.
pub fn power_off() -> Result<(), EspError> {
    let invalid_state = || EspError::from_infallible::<{ sys::ESP_ERR_INVALID_STATE as i32 }>();
    if !SYNCED.load(SeqCst) || STOPPING.swap(true, SeqCst) {
        return Err(invalid_state());
    }
    // Prevent callbacks from restarting advertising while NimBLE stops.
    if let Err(error) = EspError::convert(unsafe { sys::nimble_port_stop() }) {
        STOPPING.store(false, SeqCst);
        return Err(error);
    }
    SYNCED.store(false, SeqCst);
    EspError::convert(unsafe { sys::nimble_port_deinit() })?;
    SCAN_PENDING.store(false, SeqCst);
    PERIPHERAL_CONNECTED.store(false, SeqCst);
    CONNECTING.store(false, SeqCst);
    CANCEL_CONNECTION.store(false, SeqCst);
    CENTRAL_HANDLE.store(NO_CONNECTION, SeqCst);
    Ok(())
}

pub fn start() -> Result<(), EspError> {
    // Set up the GAP/GATT services and callback before starting the NimBLE host task.
    unsafe {
        EspError::convert(sys::nimble_port_init())?;
        sys::ble_hs_cfg.sync_cb = Some(host_synced);
        sys::ble_svc_gap_init();
        sys::ble_svc_gatt_init();
        if sys::ble_svc_gap_device_name_set(NAME.as_ptr()) != 0 {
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

unsafe extern "C" fn host_synced() {
    let mut address_type = 0;
    let status = unsafe { sys::ble_hs_id_infer_auto(0, &mut address_type) };
    if status != 0 {
        crate::report!("MINTLEY BLE ERROR {status}");
        crate::report!("MINTLEY RADIO BLE STATE error Address unavailable");
        return;
    }
    ADDRESS_TYPE.store(address_type, SeqCst);
    SYNCED.store(true, SeqCst);
    if SCAN_PENDING.swap(false, SeqCst) {
        let status = scan();
        if status != 0 {
            crate::report!("MINTLEY RADIO BLE STATE error Scan failed ({status})");
        }
    } else {
        advertise();
    }
}

fn advertise() {
    if STOPPING.load(SeqCst)
        || PERIPHERAL_CONNECTED.load(SeqCst)
        || CONNECTING.load(SeqCst)
        || unsafe { sys::ble_gap_adv_active() != 0 || sys::ble_gap_disc_active() != 0 }
    {
        return;
    }
    let name = NAME.to_bytes();
    let mut fields = sys::ble_hs_adv_fields {
        flags: (sys::BLE_HS_ADV_F_DISC_GEN | sys::BLE_HS_ADV_F_BREDR_UNSUP) as u8,
        name: name.as_ptr(),
        name_len: name.len() as u8,
        ..Default::default()
    };
    fields.set_name_is_complete(1);
    let parameters = sys::ble_gap_adv_params {
        conn_mode: sys::BLE_GAP_CONN_MODE_UND as u8,
        disc_mode: sys::BLE_GAP_DISC_MODE_GEN as u8,
        ..Default::default()
    };
    // NimBLE copies the advertising fields and parameters and keeps only the static callback.
    let status = unsafe {
        let status = sys::ble_gap_adv_set_fields(&fields);
        if status == 0 {
            sys::ble_gap_adv_start(
                ADDRESS_TYPE.load(SeqCst),
                ptr::null(),
                FOREVER,
                &parameters,
                Some(peripheral_event),
                ptr::null_mut(),
            )
        } else {
            status
        }
    };
    if status == 0 {
        crate::report!("MINTLEY BLE ADVERTISING");
    } else {
        crate::report!("MINTLEY BLE ERROR {status}");
    }
}

unsafe extern "C" fn peripheral_event(event: *mut sys::ble_gap_event, _: *mut c_void) -> i32 {
    // NimBLE supplies a live event whose type selects the active union member.
    if let Some(event) = unsafe { event.as_ref() } {
        if event.type_ == CONNECT && unsafe { event.__bindgen_anon_1.connect.status } == 0 {
            PERIPHERAL_CONNECTED.store(true, SeqCst);
            crate::report!("MINTLEY BLE CONNECTED");
        } else if matches!(event.type_, CONNECT | DISCONNECT) {
            PERIPHERAL_CONNECTED.store(false, SeqCst);
            advertise();
        }
    }
    0
}

pub fn request_scan() -> i32 {
    if STOPPING.load(SeqCst) {
        return sys::BLE_HS_ENOTSYNCED as i32;
    }
    SCAN_PENDING.store(true, SeqCst);
    if !SYNCED.load(SeqCst) || !SCAN_PENDING.swap(false, SeqCst) {
        return 0;
    }
    scan()
}

fn scan() -> i32 {
    if CONNECTING.load(SeqCst) {
        return BUSY;
    }
    if unsafe { sys::ble_gap_disc_active() } != 0 {
        return 0;
    }
    let status = stop_advertising();
    if status != 0 {
        return status;
    }
    let mut parameters = sys::ble_gap_disc_params::default();
    parameters.set_filter_duplicates(1);
    crate::report!("MINTLEY RADIO BLE RESET");
    crate::report!("MINTLEY RADIO BLE STATE scanning");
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
        advertise();
    }
    status
}

unsafe extern "C" fn discovery_event(event: *mut sys::ble_gap_event, _: *mut c_void) -> i32 {
    // The discovery data and any pointers inside it are valid only during the callback.
    if let Some(event) = unsafe { event.as_ref() } {
        match event.type_ {
            DISCOVERY => report_device(unsafe { &event.__bindgen_anon_1.disc }),
            DISCOVERY_DONE if !CONNECTING.load(SeqCst) => {
                let state = if CENTRAL_HANDLE.load(SeqCst) == NO_CONNECTION {
                    "ready"
                } else {
                    "connected"
                };
                crate::report!("MINTLEY RADIO BLE STATE {state}");
                advertise();
            }
            _ => (),
        }
    }
    0
}

fn report_device(report: &sys::ble_gap_disc_desc) {
    let address_type = report.addr.type_;
    if address_type > sys::BLE_ADDR_RANDOM_ID as u8 {
        return;
    }
    let mut address = report.addr.val;
    address.reverse();
    let mut fields = sys::ble_hs_adv_fields::default();
    let name = if report.length_data != 0
        && report.length_data <= sys::BLE_HS_ADV_MAX_SZ as u8
        && !report.data.is_null()
        && unsafe { sys::ble_hs_adv_parse_fields(&mut fields, report.data, report.length_data) }
            == 0
        && fields.name_len != 0
        && fields.name_len <= report.length_data
        && !fields.name.is_null()
    {
        // The successful parser points at a bounded field in the current advertisement.
        unsafe { slice::from_raw_parts(fields.name, usize::from(fields.name_len)) }
    } else {
        &[]
    };
    let event_type = u32::from(report.event_type);
    let connectable = u8::from(matches!(
        event_type,
        sys::BLE_HCI_ADV_RPT_EVTYPE_ADV_IND | sys::BLE_HCI_ADV_RPT_EVTYPE_DIR_IND
    ));
    crate::report!(
        "MINTLEY RADIO BLE ITEM {}{address_type:x} {} {connectable} {}",
        Hex(&address),
        report.rssi,
        Hex(name),
    );
}

pub fn connect(mut address: [u8; 6], address_type: u8) -> i32 {
    if STOPPING.load(SeqCst) || !SYNCED.load(SeqCst) {
        return sys::BLE_HS_ENOTSYNCED as i32;
    }
    if CENTRAL_HANDLE.load(SeqCst) != NO_CONNECTION || CONNECTING.swap(true, SeqCst) {
        return BUSY;
    }
    if unsafe { sys::ble_gap_disc_active() } != 0 {
        let status = unsafe { sys::ble_gap_disc_cancel() };
        if status != 0 && status != ALREADY {
            CONNECTING.store(false, SeqCst);
            return status;
        }
    }
    let status = stop_advertising();
    if status != 0 {
        CONNECTING.store(false, SeqCst);
        return status;
    }
    address.reverse();
    let peer = sys::ble_addr_t {
        type_: address_type,
        val: address,
    };
    CANCEL_CONNECTION.store(false, SeqCst);
    crate::report!("MINTLEY RADIO BLE STATE connecting");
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
        advertise();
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
                CONNECTING.store(false, SeqCst);
                let cancel = CANCEL_CONNECTION.swap(false, SeqCst);
                if connect.status == 0 {
                    CENTRAL_HANDLE.store(connect.conn_handle, SeqCst);
                    if !cancel
                        || unsafe {
                            sys::ble_gap_terminate(connect.conn_handle, REMOTE_USER_TERMINATED)
                        } != 0
                    {
                        crate::report!("MINTLEY RADIO BLE STATE connected");
                    }
                } else {
                    if cancel {
                        crate::report!("MINTLEY RADIO BLE STATE idle");
                    } else {
                        crate::report!("MINTLEY RADIO BLE STATE error Connection failed");
                    }
                    advertise();
                }
            }
            DISCONNECT => {
                CENTRAL_HANDLE.store(NO_CONNECTION, SeqCst);
                crate::report!("MINTLEY RADIO BLE STATE idle");
                advertise();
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
    let handle = CENTRAL_HANDLE.load(SeqCst);
    if handle != NO_CONNECTION {
        return unsafe { sys::ble_gap_terminate(handle, REMOTE_USER_TERMINATED) };
    }
    if CONNECTING.load(SeqCst) {
        CANCEL_CONNECTION.store(true, SeqCst);
        return unsafe { sys::ble_gap_conn_cancel() };
    }
    crate::report!("MINTLEY RADIO BLE STATE idle");
    0
}
