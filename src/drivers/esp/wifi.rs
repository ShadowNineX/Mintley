use std::{
    ffi::{CStr, c_void},
    net::Ipv4Addr,
    ptr,
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU32, Ordering::SeqCst},
    },
};

use esp_idf_sys::{self as sys, EspError};
use mintley::api::native::{
    hostname::Hostname,
    radio::{Phase, Radio as Kind, Report},
};

#[cfg(feature = "trmnl-x")]
use crate::drivers::modem;
use crate::reports;

const MAX_SCAN_RESULTS: usize = 32;
const MAX_RETRIES: u32 = 5;
const SCAN_DONE: i32 = sys::wifi_event_t_WIFI_EVENT_SCAN_DONE as i32;
const DISCONNECTED: i32 = sys::wifi_event_t_WIFI_EVENT_STA_DISCONNECTED as i32;
const GOT_IP: i32 = sys::ip_event_t_IP_EVENT_STA_GOT_IP as i32;

static WANTED: AtomicBool = AtomicBool::new(false);
static ONLINE: AtomicBool = AtomicBool::new(false);
type HostnameBytes = [u8; Hostname::MAX_BYTES + 1];
static HOSTNAME: Mutex<Option<HostnameBytes>> = Mutex::new(None);

/// Keep the desired DHCP hostname for the next association without disrupting
/// an active link. The board and emulator apply it through their chosen radio.
pub fn set_hostname(hostname: &str) {
    if Hostname::is_wifi_label(hostname) {
        let mut bytes = [0; Hostname::MAX_BYTES + 1];
        bytes[..hostname.len()].copy_from_slice(hostname.as_bytes());
        *HOSTNAME.lock().unwrap() = Some(bytes);
    }
}

fn with_hostname<T>(use_name: impl FnOnce(&CStr) -> T) -> T {
    let configured = *HOSTNAME.lock().unwrap();
    let hostname = configured
        .as_ref()
        .and_then(|bytes| CStr::from_bytes_until_nul(bytes).ok())
        .unwrap_or(c"mintley");
    use_name(hostname)
}

/// Requests on either radio must finish before the board can power it down.
pub(crate) static TRANSFERS: std::sync::RwLock<()> = std::sync::RwLock::new(());

#[cfg(not(feature = "trmnl-x"))]
pub fn station_requested() -> bool {
    WANTED.load(SeqCst)
}

pub fn online() -> bool {
    #[cfg(feature = "trmnl-x")]
    if modem::online() {
        return true;
    }
    ONLINE.load(SeqCst)
}

#[cfg(feature = "trmnl-x")]
pub(crate) fn connecting() -> bool {
    (JOINING.load(SeqCst) && !leaving_c5()) || (WANTED.load(SeqCst) && !ONLINE.load(SeqCst))
}

pub fn rssi() -> Option<i8> {
    #[cfg(feature = "trmnl-x")]
    if modem::online() {
        return modem::rssi();
    }
    if !online() {
        return None;
    }
    // Sample the most recent beacon from the associated AP, never a scan result.
    let mut dbm = 0;
    EspError::convert(unsafe { sys::esp_wifi_sta_get_rssi(&mut dbm) }).ok()?;
    i8::try_from(dbm).ok()
}

static SCANNING: AtomicBool = AtomicBool::new(false);
static RETRIES: AtomicU32 = AtomicU32::new(0);
static S3_STARTED: AtomicBool = AtomicBool::new(false);
#[cfg(feature = "trmnl-x")]
static RESUME_S3: AtomicBool = AtomicBool::new(false);
#[cfg(feature = "trmnl-x")]
static JOINING: AtomicBool = AtomicBool::new(false);
#[cfg(feature = "trmnl-x")]
static LEAVING: AtomicBool = AtomicBool::new(false);

#[cfg(feature = "trmnl-x")]
pub(crate) fn leaving_c5() -> bool {
    LEAVING.load(SeqCst)
}

#[cfg(feature = "trmnl-x")]
pub(crate) fn cancelling_join() -> bool {
    leaving_c5() && JOINING.load(SeqCst)
}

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
        #[cfg(not(feature = "trmnl-x"))]
        start_s3()?;
        Ok(())
    }
}

fn start_s3() -> Result<(), EspError> {
    if !S3_STARTED.load(SeqCst) {
        EspError::convert(unsafe { sys::esp_wifi_start() })?;
        S3_STARTED.store(true, SeqCst);
    }
    Ok(())
}

fn stop_s3() -> Result<(), EspError> {
    if S3_STARTED.load(SeqCst) {
        EspError::convert(unsafe { sys::esp_wifi_stop() })?;
        S3_STARTED.store(false, SeqCst);
        ONLINE.store(false, SeqCst);
    }
    Ok(())
}

/// Turn off Wi-Fi while retaining the initialized station and event handlers.
pub fn power_off() -> Result<(), EspError> {
    let _transfers = TRANSFERS
        .try_write()
        .map_err(|_| EspError::from_infallible::<{ sys::ESP_ERR_INVALID_STATE as i32 }>())?;
    if SCANNING.load(SeqCst) {
        return Err(EspError::from_infallible::<
            { sys::ESP_ERR_INVALID_STATE as i32 },
        >());
    }
    #[cfg(feature = "trmnl-x")]
    {
        if JOINING.load(SeqCst) || leaving_c5() {
            return Err(modem::busy());
        }
        modem::power_off()?;
        RESUME_S3.store(false, SeqCst);
    }
    let wanted = WANTED.swap(false, SeqCst);
    if let Err(error) = stop_s3() {
        WANTED.store(wanted, SeqCst);
        return Err(error);
    }
    ONLINE.store(false, SeqCst);
    RETRIES.store(0, SeqCst);
    Ok(())
}

#[cfg(feature = "trmnl-x")]
pub(crate) fn suspend_busy() -> bool {
    SCANNING.load(SeqCst) || JOINING.load(SeqCst) || leaving_c5()
}

#[cfg(feature = "trmnl-x")]
pub fn prepare_sleep() -> Result<(), EspError> {
    if suspend_busy() {
        return Err(modem::busy());
    }
    modem::prepare_sleep()?;
    let reconnect = WANTED.swap(false, SeqCst);
    if let Err(error) = stop_s3() {
        WANTED.store(reconnect, SeqCst);
        return Err(error);
    }
    RESUME_S3.store(reconnect, SeqCst);
    Ok(())
}

#[cfg(feature = "trmnl-x")]
pub fn resume() -> Result<(), EspError> {
    if let Some(command) = modem::take_resume_command()? {
        return join_c5(command);
    }
    if RESUME_S3.swap(false, SeqCst) {
        start_s3()?;
        return join_s3();
    }
    Ok(())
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
    #[cfg(feature = "trmnl-x")]
    if JOINING.load(SeqCst) || leaving_c5() {
        return Err(modem::busy());
    }
    if WANTED.load(SeqCst) && !ONLINE.load(SeqCst) {
        return Err(EspError::from_infallible::<
            { sys::ESP_ERR_INVALID_STATE as i32 },
        >());
    }
    if SCANNING.swap(true, SeqCst) {
        return Ok(());
    }
    reports::radio(Report::Reset(Kind::Wifi));
    reports::status(Kind::Wifi, Phase::Scanning, "");
    #[cfg(feature = "trmnl-x")]
    {
        let connected = modem::online();
        let result = worker(move || {
            if modem::scan(MAX_SCAN_RESULTS).is_ok() {
                report_scan_complete();
                SCANNING.store(false, SeqCst);
            } else if connected || start_s3().and_then(|_| scan_s3()).is_err() {
                reports::status(Kind::Wifi, Phase::Error, "Scan failed");
                SCANNING.store(false, SeqCst);
            }
        });
        if result.is_err() {
            SCANNING.store(false, SeqCst);
        }
        result
    }
    #[cfg(not(feature = "trmnl-x"))]
    {
        let result = start_s3().and_then(|_| scan_s3());
        if result.is_err() {
            SCANNING.store(false, SeqCst);
        }
        result
    }
}

fn scan_s3() -> Result<(), EspError> {
    // A null scan config selects ESP-IDF's defaults and false requests an asynchronous scan.
    let result = EspError::convert(unsafe { sys::esp_wifi_scan_start(ptr::null(), false) });
    if result.is_err() {
        SCANNING.store(false, SeqCst);
    }
    result
}

#[cfg(feature = "trmnl-x")]
fn worker(task: impl FnOnce() + Send + 'static) -> Result<(), EspError> {
    std::thread::Builder::new()
        .stack_size(12 * 1024)
        .spawn(task)
        .map(|_| ())
        .map_err(|_| EspError::from_infallible::<{ sys::ESP_ERR_NO_MEM as i32 }>())
}

#[cfg(feature = "trmnl-x")]
fn join_c5(command: Vec<u8>) -> Result<(), EspError> {
    stop_s3()?;
    JOINING.store(true, SeqCst);
    reports::status(Kind::Wifi, Phase::Connecting, "");
    let result = worker(move || {
        let result = with_hostname(|name| modem::join(command, name.to_str().unwrap_or("mintley")));
        if result.is_err() && !leaving_c5() {
            reports::status(Kind::Wifi, Phase::Error, "Connection failed");
        }
        JOINING.store(false, SeqCst);
    });
    if result.is_err() {
        JOINING.store(false, SeqCst);
    }
    result
}

/// Return the selected radio so the OS can restore a C5 association before any scan.
pub fn connect(ssid: &[u8], password: &[u8], prefer_c5: bool) -> Result<bool, EspError> {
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
    #[cfg(feature = "trmnl-x")]
    {
        if JOINING.load(SeqCst) || leaving_c5() || modem::online() {
            return Err(modem::busy());
        }
        if prefer_c5 || modem::prefer_c5(ssid, !password.is_empty())? {
            let command = mintley::drivers::modem::join_command(ssid, password)
                .ok_or_else(EspError::from_infallible::<{ sys::ESP_ERR_INVALID_ARG as i32 }>)?;
            return join_c5(command).map(|()| true);
        }
        start_s3()?;
    }
    #[cfg(not(feature = "trmnl-x"))]
    {
        if prefer_c5 {
            return Err(EspError::from_infallible::<
                { sys::ESP_ERR_NOT_SUPPORTED as i32 },
            >());
        }
        start_s3()?;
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
    join_s3().map(|()| false)
}

fn join_s3() -> Result<(), EspError> {
    RETRIES.store(0, SeqCst);
    WANTED.store(true, SeqCst);
    reports::status(Kind::Wifi, Phase::Connecting, "");
    let result = associate_s3();
    if result.is_err() {
        WANTED.store(false, SeqCst);
    }
    result
}

fn associate_s3() -> Result<(), EspError> {
    // The default station lives until reboot. ESP-NETIF copies the name.
    unsafe {
        let station = sys::esp_netif_get_handle_from_ifkey(c"WIFI_STA_DEF".as_ptr());
        if station.is_null() {
            eprintln!("Wi-Fi station interface unavailable for setting its hostname.");
        } else {
            with_hostname(|name| {
                if let Err(error) =
                    EspError::convert(sys::esp_netif_set_hostname(station, name.as_ptr()))
                {
                    eprintln!("Could not set the Wi-Fi station hostname ({error}).");
                }
            });
        }
        EspError::convert(sys::esp_wifi_connect())
    }
}

pub fn disconnect() -> Result<(), EspError> {
    #[cfg(feature = "trmnl-x")]
    {
        if SCANNING.load(SeqCst) {
            return Err(modem::busy());
        }
        if modem::online() || !S3_STARTED.load(SeqCst) {
            if LEAVING.swap(true, SeqCst) {
                return Ok(());
            }
            // Cancel a pending association or relay first. Its owner must leave
            // UART data mode before another task can safely send CWQAP.
            let result = worker(|| {
                while JOINING.load(SeqCst) {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                if modem::disconnect().is_err() {
                    reports::status(Kind::Wifi, Phase::Error, "Disconnect failed");
                }
                LEAVING.store(false, SeqCst);
            });
            if result.is_err() {
                LEAVING.store(false, SeqCst);
            }
            return result;
        }
    }
    let was_wanted = WANTED.swap(false, SeqCst);
    let status = unsafe { sys::esp_wifi_disconnect() };
    if status == 0 || status == sys::ESP_ERR_WIFI_NOT_CONNECT as i32 {
        ONLINE.store(false, SeqCst);
        #[cfg(feature = "trmnl-x")]
        stop_s3()?;
        reports::status(Kind::Wifi, Phase::Idle, "");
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
            crate::emulator_log!("MINTLEY WIFI ONLINE {address}");
            reports::status(Kind::Wifi, Phase::Connected, address.to_string());
        }
    }
}

fn reconnect() {
    ONLINE.store(false, SeqCst);
    if !WANTED.load(SeqCst) {
        return;
    }
    if RETRIES.fetch_add(1, SeqCst) < MAX_RETRIES && associate_s3().is_ok() {
        reports::status(Kind::Wifi, Phase::Connecting, "Reconnecting");
        return;
    }
    WANTED.store(false, SeqCst);
    crate::emulator_log!("MINTLEY WIFI DISCONNECTED");
    reports::status(Kind::Wifi, Phase::Error, "Connection failed");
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
        reports::status(Kind::Wifi, Phase::Error, "Scan failed");
        SCANNING.store(false, SeqCst);
        return;
    };
    for record in records {
        let ssid = &record.ssid[..32];
        let length = ssid
            .iter()
            .position(|&byte| byte == 0)
            .unwrap_or(ssid.len());
        let protected = record.authmode != sys::wifi_auth_mode_t_WIFI_AUTH_OPEN;
        if let Some(report) = Report::wifi_entry(&ssid[..length], record.rssi, protected) {
            reports::radio(report);
        }
    }
    report_scan_complete();
    SCANNING.store(false, SeqCst);
}

fn report_scan_complete() {
    let phase = if online() {
        Phase::Connected
    } else {
        Phase::Ready
    };
    reports::status(Kind::Wifi, phase, "");
}
