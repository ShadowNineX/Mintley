use std::{
    ffi::c_void,
    net::Ipv4Addr,
    ptr,
    sync::atomic::{AtomicBool, AtomicU32, Ordering::SeqCst},
};

use esp_idf_sys::{self as sys, EspError};

use super::Hex;

const MAX_SCAN_RESULTS: usize = 32;
const MAX_RETRIES: u32 = 5;
const SCAN_DONE: i32 = sys::wifi_event_t_WIFI_EVENT_SCAN_DONE as i32;
const DISCONNECTED: i32 = sys::wifi_event_t_WIFI_EVENT_STA_DISCONNECTED as i32;
const GOT_IP: i32 = sys::ip_event_t_IP_EVENT_STA_GOT_IP as i32;

static WANTED: AtomicBool = AtomicBool::new(false);
static ONLINE: AtomicBool = AtomicBool::new(false);

pub fn online() -> bool {
    ONLINE.load(SeqCst)
}

pub fn rssi() -> Option<i8> {
    if !online() {
        return None;
    }
    let mut access_point = sys::wifi_ap_record_t::default();
    EspError::convert(unsafe { sys::esp_wifi_sta_get_ap_info(&mut access_point) }).ok()?;
    (access_point.rssi < 0).then_some(access_point.rssi)
}

pub fn station_mac() -> Option<[u8; 6]> {
    let mut address = [0; 6];
    EspError::convert(unsafe {
        sys::esp_wifi_get_mac(sys::wifi_interface_t_WIFI_IF_STA, address.as_mut_ptr())
    })
    .ok()?;
    Some(address)
}

/// Create a locally administered unicast address for a BYOD emulator identity.
pub fn new_local_mac() -> [u8; 6] {
    let mut address = [0u8; 6];
    unsafe { sys::esp_fill_random(address.as_mut_ptr().cast(), address.len()) };
    address[0] = (address[0] & !1) | 2;
    address
}
static SCANNING: AtomicBool = AtomicBool::new(false);
static RETRIES: AtomicU32 = AtomicU32::new(0);

pub fn start() -> Result<(), EspError> {
    // The configuration is copied on initialization. The handlers and event bases are static.
    unsafe {
        EspError::convert(sys::esp_netif_init())?;
        EspError::convert(sys::esp_event_loop_create_default())?;
        if sys::esp_netif_create_default_wifi_sta().is_null() {
            return Err(EspError::from_infallible::<{ sys::ESP_ERR_NO_MEM as i32 }>());
        }
        EspError::convert(sys::esp_wifi_init(&init_config()))?;
        EspError::convert(sys::esp_wifi_set_storage(
            sys::wifi_storage_t_WIFI_STORAGE_RAM,
        ))?;
        EspError::convert(sys::esp_wifi_set_mode(sys::wifi_mode_t_WIFI_MODE_STA))?;
        EspError::convert(sys::esp_event_handler_register(
            sys::WIFI_EVENT,
            sys::ESP_EVENT_ANY_ID,
            Some(event),
            ptr::null_mut(),
        ))?;
        EspError::convert(sys::esp_event_handler_register(
            sys::IP_EVENT,
            GOT_IP,
            Some(event),
            ptr::null_mut(),
        ))?;
        EspError::convert(sys::esp_wifi_start())
    }
}

fn init_config() -> sys::wifi_init_config_t {
    // Rust translation of ESP-IDF 5.5.2's WIFI_INIT_CONFIG_DEFAULT initializer.
    // The generated config constants are selected by sdkconfig.
    let (osi_funcs, wpa_crypto_funcs) = unsafe {
        (
            &raw mut sys::g_wifi_osi_funcs,
            sys::g_wifi_default_wpa_crypto_funcs,
        )
    };
    sys::wifi_init_config_t {
        osi_funcs,
        wpa_crypto_funcs,
        static_rx_buf_num: sys::CONFIG_ESP_WIFI_STATIC_RX_BUFFER_NUM as i32,
        dynamic_rx_buf_num: sys::CONFIG_ESP_WIFI_DYNAMIC_RX_BUFFER_NUM as i32,
        tx_buf_type: sys::CONFIG_ESP_WIFI_TX_BUFFER_TYPE as i32,
        static_tx_buf_num: sys::WIFI_STATIC_TX_BUFFER_NUM as i32,
        dynamic_tx_buf_num: sys::WIFI_DYNAMIC_TX_BUFFER_NUM as i32,
        rx_mgmt_buf_type: sys::CONFIG_ESP_WIFI_DYNAMIC_RX_MGMT_BUF as i32,
        rx_mgmt_buf_num: sys::WIFI_RX_MGMT_BUF_NUM_DEF as i32,
        cache_tx_buf_num: sys::WIFI_CACHE_TX_BUFFER_NUM as i32,
        csi_enable: sys::WIFI_CSI_ENABLED as i32,
        ampdu_rx_enable: sys::WIFI_AMPDU_RX_ENABLED as i32,
        ampdu_tx_enable: sys::WIFI_AMPDU_TX_ENABLED as i32,
        amsdu_tx_enable: sys::WIFI_AMSDU_TX_ENABLED as i32,
        nvs_enable: sys::WIFI_NVS_ENABLED as i32,
        nano_enable: sys::WIFI_NANO_FORMAT_ENABLED as i32,
        rx_ba_win: sys::WIFI_DEFAULT_RX_BA_WIN as i32,
        wifi_task_core_id: sys::WIFI_TASK_CORE_ID as i32,
        beacon_max_len: sys::WIFI_SOFTAP_BEACON_MAX_LEN as i32,
        mgmt_sbuf_num: sys::WIFI_MGMT_SBUF_NUM as i32,
        feature_caps: u64::from(sys::WIFI_FEATURE_CAPS),
        sta_disconnected_pm: sys::WIFI_STA_DISCONNECTED_PM_ENABLED != 0,
        espnow_max_encrypt_num: sys::CONFIG_ESP_WIFI_ESPNOW_MAX_ENCRYPT_NUM as i32,
        tx_hetb_queue_num: sys::WIFI_TX_HETB_QUEUE_NUM as i32,
        dump_hesigb_enable: sys::WIFI_DUMP_HESIGB_ENABLED != 0,
        magic: sys::WIFI_INIT_CONFIG_MAGIC as i32,
    }
}

pub fn scan() -> Result<(), EspError> {
    if WANTED.load(SeqCst) && !ONLINE.load(SeqCst) {
        return Err(EspError::from_infallible::<
            { sys::ESP_ERR_INVALID_STATE as i32 },
        >());
    }
    if SCANNING.swap(true, SeqCst) {
        return Ok(());
    }
    println!("MINTLEY RADIO WIFI RESET");
    println!("MINTLEY RADIO WIFI STATE scanning");
    // A null scan config selects ESP-IDF's defaults and false requests an asynchronous scan.
    let result = EspError::convert(unsafe { sys::esp_wifi_scan_start(ptr::null(), false) });
    if result.is_err() {
        SCANNING.store(false, SeqCst);
    }
    result
}

pub fn connect(ssid: &[u8], password: &[u8]) -> Result<(), EspError> {
    let mut station = sys::wifi_sta_config_t::default();
    if ssid.is_empty()
        || ssid.len() > station.ssid.len()
        || (!password.is_empty() && !(8..=63).contains(&password.len()))
        || password.contains(&0)
    {
        return Err(EspError::from_infallible::<
            { sys::ESP_ERR_INVALID_ARG as i32 },
        >());
    }
    if SCANNING.load(SeqCst) || WANTED.load(SeqCst) {
        return Err(EspError::from_infallible::<
            { sys::ESP_ERR_INVALID_STATE as i32 },
        >());
    }
    station.ssid[..ssid.len()].copy_from_slice(ssid);
    station.password[..password.len()].copy_from_slice(password);
    station.threshold.authmode = if password.is_empty() {
        sys::wifi_auth_mode_t_WIFI_AUTH_OPEN
    } else {
        sys::wifi_auth_mode_t_WIFI_AUTH_WPA2_PSK
    };
    station.sae_pwe_h2e = sys::wifi_sae_pwe_method_t_WPA3_SAE_PWE_BOTH;

    let mut config = sys::wifi_config_t { sta: station };
    // WIFI_IF_STA selects this union field, which the API copies before returning.
    EspError::convert(unsafe {
        sys::esp_wifi_set_config(sys::wifi_interface_t_WIFI_IF_STA, &mut config)
    })?;
    RETRIES.store(0, SeqCst);
    WANTED.store(true, SeqCst);
    println!("MINTLEY RADIO WIFI STATE connecting");
    let result = EspError::convert(unsafe { sys::esp_wifi_connect() });
    if result.is_err() {
        WANTED.store(false, SeqCst);
    }
    result
}

pub fn disconnect() -> Result<(), EspError> {
    let was_wanted = WANTED.swap(false, SeqCst);
    let status = unsafe { sys::esp_wifi_disconnect() };
    if status == 0 || status == sys::ESP_ERR_WIFI_NOT_CONNECT as i32 {
        ONLINE.store(false, SeqCst);
        println!("MINTLEY RADIO WIFI STATE idle");
        Ok(())
    } else {
        WANTED.store(was_wanted, SeqCst);
        EspError::convert(status)
    }
}

unsafe extern "C" fn event(
    _: *mut c_void,
    base: sys::esp_event_base_t,
    id: i32,
    data: *mut c_void,
) {
    // The event base and ID determine ESP-IDF's payload type for this callback.
    if base == unsafe { sys::WIFI_EVENT } {
        match id {
            SCAN_DONE => {
                let scan = unsafe { data.cast::<sys::wifi_event_sta_scan_done_t>().as_ref() };
                report_scan(scan.is_some_and(|event| event.status == 0));
            }
            DISCONNECTED => reconnect(),
            _ => (),
        }
    } else if base == unsafe { sys::IP_EVENT } && id == GOT_IP {
        if !WANTED.load(SeqCst) {
            unsafe { sys::esp_wifi_disconnect() };
        } else if let Some(event) = unsafe { data.cast::<sys::ip_event_got_ip_t>().as_ref() } {
            RETRIES.store(0, SeqCst);
            ONLINE.store(true, SeqCst);
            let address = Ipv4Addr::from(event.ip_info.ip.addr.to_ne_bytes());
            println!("MINTLEY WIFI ONLINE {address}");
            println!("MINTLEY RADIO WIFI STATE connected {address}");
        }
    }
}

fn reconnect() {
    ONLINE.store(false, SeqCst);
    if !WANTED.load(SeqCst) {
        return;
    }
    if RETRIES.fetch_add(1, SeqCst) < MAX_RETRIES && unsafe { sys::esp_wifi_connect() } == 0 {
        println!("MINTLEY RADIO WIFI STATE connecting Reconnecting");
        return;
    }
    WANTED.store(false, SeqCst);
    println!("MINTLEY WIFI DISCONNECTED");
    println!("MINTLEY RADIO WIFI STATE error Connection failed");
}

fn report_scan(succeeded: bool) {
    let mut records = Vec::new();
    let result = if succeeded && records.try_reserve_exact(MAX_SCAN_RESULTS).is_ok() {
        records.resize(MAX_SCAN_RESULTS, sys::wifi_ap_record_t::default());
        let mut count = MAX_SCAN_RESULTS as u16;
        // The driver writes at most count records into the allocated buffer.
        if unsafe { sys::esp_wifi_scan_get_ap_records(&mut count, records.as_mut_ptr()) } == 0 {
            records.truncate(usize::from(count));
            Some(records)
        } else {
            None
        }
    } else {
        None
    };
    let Some(records) = result else {
        unsafe { sys::esp_wifi_clear_ap_list() };
        SCANNING.store(false, SeqCst);
        println!("MINTLEY RADIO WIFI STATE error Scan failed");
        return;
    };
    for record in records {
        let ssid = &record.ssid[..32];
        let length = ssid
            .iter()
            .position(|&byte| byte == 0)
            .unwrap_or(ssid.len());
        if length != 0 {
            let protected = u8::from(record.authmode != sys::wifi_auth_mode_t_WIFI_AUTH_OPEN);
            println!(
                "MINTLEY RADIO WIFI ITEM {} {} {protected}",
                Hex(&ssid[..length]),
                record.rssi
            );
        }
    }
    SCANNING.store(false, SeqCst);
    let state = if ONLINE.load(SeqCst) {
        "connected"
    } else {
        "ready"
    };
    println!("MINTLEY RADIO WIFI STATE {state}");
}
