//! The shell submits work to the OS loop, which owns both drivers. Never wait
//! for a scan on that loop or hold the report lock while writing to a terminal.
use super::{Kind, Radio, decode_hex};
use crate::os::services::ssh;
use mintley::os::radio::{Command, Item, Network, Phase, Report};
use mintley::os::status::signal_bars;
use std::{
    ffi::CStr,
    io::Write,
    sync::atomic::{AtomicI8, Ordering},
    sync::{LazyLock, Mutex},
    thread,
    time::{Duration, Instant},
};

#[derive(Default)]
struct State {
    network: Network,
    version: u32,
}

static WIFI: LazyLock<Mutex<State>> = LazyLock::new(Default::default);
static BLE: LazyLock<Mutex<State>> = LazyLock::new(Default::default);

// Share the panel sample. A shell query must never compete for the C5 UART.
static RSSI: AtomicI8 = AtomicI8::new(0);

pub(in crate::os) fn signal(dbm: Option<i8>) {
    RSSI.store(dbm.unwrap_or(0), Ordering::Relaxed);
}

fn state(kind: Kind) -> &'static Mutex<State> {
    match kind {
        Kind::Wifi => &WIFI,
        Kind::Ble => &BLE,
    }
}

pub(super) fn observe(report: &Report) {
    let kind = match report {
        Report::Power(k, ..) | Report::Reset(k) | Report::Status(k, ..) | Report::Entry(k, _) => *k,
        _ => return,
    };
    let mut snapshot = state(kind).lock().unwrap();
    let network = &mut snapshot.network;
    match report {
        Report::Power(_, on, notice) => {
            if network.off == *on {
                *network = Network {
                    off: !on,
                    ..Network::default()
                };
            }
            network.power_notice.clone_from(notice);
        }
        _ if network.off => return,
        Report::Reset(_) => {
            network.entries.clear();
            return;
        }
        Report::Entry(_, item) => {
            network.update_entry(kind, item.clone());
            return;
        }
        Report::Status(_, phase, detail) => {
            network.phase = *phase;
            network.power_notice.clear();
            network.detail.clone_from(detail);
        }
        _ => return,
    }
    snapshot.version = snapshot.version.wrapping_add(1);
}

pub(in crate::os) struct Password(pub Vec<u8>);

impl Drop for Password {
    fn drop(&mut self) {
        self.0.fill(0);
    }
}

pub(in crate::os) enum Action {
    Forget(std::sync::mpsc::Sender<bool>),
    Power(bool),
    Scan,
    Disconnect,
    Bluetooth(String),
    Join(Vec<u8>, Password),
}

struct Request {
    kind: Kind,
    action: Action,
    expires: Instant,
}

static PENDING: Mutex<Option<Request>> = Mutex::new(None);

fn queue(kind: Kind, action: Action) -> bool {
    let mut pending = PENDING.lock().unwrap();
    if pending.is_some() {
        return false;
    }
    *pending = Some(Request {
        kind,
        action,
        expires: Instant::now() + Duration::from_secs(5),
    });
    true
}

pub(in crate::os) fn forget_wifi(out: &mut dyn Write) -> i32 {
    let (send, receive) = std::sync::mpsc::channel();
    if queue(Kind::Wifi, Action::Forget(send))
        && receive.recv_timeout(Duration::from_secs(5)) == Ok(true)
    {
        return i32::from(
            writeln!(out, "Saved network cleared. Current connection unchanged.").is_err(),
        );
    }
    let _ = writeln!(out, "Could not forget the network. Try again.");
    1
}

pub(in crate::os) fn common(kind: Kind, args: &[&CStr], out: &mut dyn Write) -> Option<i32> {
    let name = match args {
        [] => "status",
        [arg] => arg.to_str().ok()?,
        _ => return None,
    };
    Some(match name {
        "status" => status(kind, out),
        "on" => submit(kind, Action::Power(true), out),
        "off" => submit(kind, Action::Power(false), out),
        "scan" => submit(kind, Action::Scan, out),
        "list" => list(kind, out),
        "disconnect" => submit(kind, Action::Disconnect, out),
        _ => return None,
    })
}

impl Radio {
    pub(in crate::os) fn poll_console(&mut self) {
        #[cfg(not(feature = "trmnl-x"))]
        for line in crate::drivers::reports::drain() {
            if let Some(report) = Report::from_line(&line) {
                self.observe(&report);
            }
        }
        let Some(request) = PENDING.lock().unwrap().take() else {
            return;
        };
        if Instant::now() >= request.expires {
            return;
        }
        let kind = request.kind;
        let command = match request.action {
            Action::Forget(reply) => {
                let _ = reply.send(self.forget_wifi());
                return;
            }
            Action::Power(on) => Command::Power(kind, on),
            Action::Scan => Command::Scan(kind),
            Action::Disconnect => Command::Disconnect(kind),
            Action::Bluetooth(id) => Command::Connect(Kind::Ble, id),
            Action::Join(ssid, password) => {
                self.connect_wifi(&ssid, &password.0);
                return;
            }
        };
        let wire = command.encode();
        self.command(wire[1..].trim_end().as_bytes());
    }
}

pub(in crate::os) fn status(kind: Kind, out: &mut dyn Write) -> i32 {
    let text = {
        let snapshot = state(kind).lock().unwrap();
        let net = &snapshot.network;
        let power = if net.off { "off" } else { "on" };
        if net.off && net.power_notice.is_empty() {
            format!("{} off", kind.title())
        } else if kind == Kind::Wifi && !net.off && net.phase == Phase::Connected {
            let dbm = RSSI.load(Ordering::Relaxed);
            let strength = if dbm == 0 {
                "signal unavailable".to_string()
            } else {
                format!("{dbm} dBm ({}/3 bars)", signal_bars(Some(dbm)))
            };
            format!("Wi-Fi on - {} - {strength}", net.status())
        } else {
            format!("{} {power} - {}", kind.title(), net.status())
        }
    };
    i32::from(writeln!(out, "{text}").is_err())
}

pub(in crate::os) fn list(kind: Kind, out: &mut dyn Write) -> i32 {
    let entries = state(kind).lock().unwrap().network.entries.clone();
    if entries.is_empty() {
        return i32::from(writeln!(out, "No results. Run a scan.").is_err());
    }
    for (index, item) in entries.iter().enumerate() {
        let name = if item.name.is_empty() {
            &item.id
        } else {
            &item.name
        };
        let description = match kind {
            Kind::Wifi if item.protected => "secure",
            Kind::Wifi => "open",
            Kind::Ble if item.connectable => "connectable",
            Kind::Ble => "advertising only",
        };
        if writeln!(
            out,
            "{:>2}  {:>4} dBm  {description:<16} {name}",
            index + 1,
            item.rssi
        )
        .is_err()
        {
            return 1;
        }
    }
    0
}

pub(in crate::os) fn lookup(kind: Kind, arg: &str) -> Option<Item> {
    let snapshot = state(kind).lock().unwrap();
    let entries = &snapshot.network.entries;
    if let Ok(index) = arg.parse::<usize>() {
        return entries.get(index.checked_sub(1)?).cloned();
    }
    let mut matches = entries
        .iter()
        .filter(|item| item.name == arg || item.id == arg);
    let first = matches.next()?;
    matches.next().is_none().then(|| first.clone())
}

pub(in crate::os) fn ssid(item: &Item) -> Option<Vec<u8>> {
    let (bytes, len) = decode_hex::<32>(item.id.as_bytes())?;
    Some(bytes[..len].to_vec())
}

pub(in crate::os) fn submit(kind: Kind, action: Action, out: &mut dyn Write) -> i32 {
    if kind == Kind::Wifi
        && ssh::active()
        && matches!(
            action,
            Action::Disconnect | Action::Power(false) | Action::Join(..)
        )
    {
        let _ = writeln!(out, "Stop SSH and use USB to change the Wi-Fi connection.");
        return 1;
    }
    let scan = matches!(action, Action::Scan);
    let power = match &action {
        Action::Power(on) => Some(*on),
        _ => None,
    };
    let start = Instant::now();
    let version = {
        let snapshot = state(kind).lock().unwrap();
        if power.is_none() && snapshot.network.off {
            drop(snapshot);
            status(kind, out);
            return 1;
        }
        snapshot.version
    };
    if !queue(kind, action) {
        let _ = writeln!(out, "Radio busy. Try again.");
        return 1;
    }
    // Only the calling shell waits. A connection can take longer and reports
    // its final result through status, just as it does in Settings.
    while start.elapsed() < Duration::from_secs(15) {
        thread::sleep(Duration::from_millis(40));
        let snapshot = state(kind).lock().unwrap();
        let net = &snapshot.network;
        if snapshot.version == version || (scan && net.phase == Phase::Scanning && !net.off) {
            continue;
        }
        let failed = power.map_or(net.off || net.phase == Phase::Error, |on| on == net.off);
        drop(snapshot);
        if scan && !failed {
            return list(kind, out);
        }
        return status(kind, out).max(i32::from(failed));
    }
    let _ = writeln!(out, "No final radio response yet. Check status.");
    1
}
