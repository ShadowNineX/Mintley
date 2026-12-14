//! ESP-AT framing for the X's ESP32-C5. The host tests exercise the same wire
//! protocol as UART0. Only the transport and power sequencing depend on ESP-IDF.
extern crate alloc;

use alloc::{format, string::String, vec::Vec};
use mintley_api::native::hostname::Hostname;

#[derive(Debug, PartialEq, Eq)]
pub struct AccessPoint {
    pub ssid: Vec<u8>,
    pub rssi: i8,
    pub channel: u8,
    pub protected: bool,
}

fn number<T: core::str::FromStr>(field: &[u8]) -> Option<T> {
    core::str::from_utf8(field).ok()?.parse().ok()
}

// The X's modem reports SSIDs verbatim, even when they contain quotes,
// commas or backslashes. Split at the final quoted BSSID instead.
fn around_bssid(fields: &[u8]) -> Option<(&[u8], &[u8])> {
    let mut parts = fields.rsplitn(3, |&b| b == b'"');
    let tail = parts.next()?.strip_prefix(b",")?;
    let bssid = parts.next()?;
    if bssid.len() != 17
        || !bssid
            .split(|&b| b == b':')
            .all(|pair| pair.len() == 2 && pair.iter().all(u8::is_ascii_hexdigit))
    {
        return None;
    }
    Some((parts.next()?.strip_suffix(b",")?, tail))
}

pub fn scan_result(line: &[u8]) -> Option<AccessPoint> {
    let list = line.strip_prefix(b"+CWLAP:(")?.strip_suffix(b")")?;
    let mut fields = list.splitn(2, |&b| b == b',');
    let security: u8 = number(fields.next()?)?;
    // The Mintley network prompt only accepts open networks and personal PSKs.
    if !matches!(security, 0 | 2..=4 | 6 | 7) {
        return None;
    }
    let (head, tail) = around_bssid(fields.next()?)?;
    let mut start = head.rsplitn(2, |&b| b == b',');
    let rssi = number(start.next()?)?;
    let ssid = start.next()?.strip_prefix(b"\"")?.strip_suffix(b"\"")?;
    if !(1..=32).contains(&ssid.len()) || ssid.iter().any(u8::is_ascii_control) {
        return None;
    }
    let channel = number(tail.split(|&b| b == b',').next()?)?;
    if !(-127..=0).contains(&rssi) || !matches!(channel, 1..=14 | 36..=177) {
        return None;
    }
    Some(AccessPoint {
        ssid: ssid.to_vec(),
        rssi,
        channel,
        protected: security != 0,
    })
}

pub fn joined_rssi(line: &[u8]) -> Option<i8> {
    let (_, rest) = around_bssid(line.strip_prefix(b"+CWJAP:")?)?;
    number(rest.split(|&b| b == b',').nth(1)?)
}

/// Settings identifies networks by SSID. Keep one entry per name, prefer
/// secured over open and select the best signal for that security level.
pub fn collect_network(list: &mut Vec<AccessPoint>, line: &[u8], limit: usize) {
    let Some(ap) = scan_result(line) else { return };
    if let Some(old) = list.iter_mut().find(|old| old.ssid == ap.ssid) {
        if (ap.protected, ap.rssi) > (old.protected, old.rssi) {
            *old = ap;
        }
    } else if list.len() < limit {
        list.push(ap);
    }
}

pub fn join_command(ssid: &[u8], password: &[u8]) -> Option<Vec<u8>> {
    if !(1..=32).contains(&ssid.len())
        || !(password.is_empty() || (8..=63).contains(&password.len()))
    {
        return None;
    }
    let mut command = Vec::with_capacity(16 + 2 * (ssid.len() + password.len()));
    command.extend_from_slice(b"AT+CWJAP=");
    for (index, field) in [ssid, password].into_iter().enumerate() {
        if index != 0 {
            command.push(b',');
        }
        command.push(b'"');
        for &byte in field {
            if byte.is_ascii_control() {
                return None;
            }
            if matches!(byte, b',' | b'"' | b'\\') {
                command.push(b'\\');
            }
            command.push(byte);
        }
        command.push(b'"');
    }
    Some(command)
}

/// A checked HTTP destination. Only the host and port go into CIPSTART.
/// The request target goes to the S3 HTTP client through the loopback relay.
#[derive(Debug, PartialEq, Eq)]
pub struct Destination<'a> {
    scheme: &'static str,
    pub authority: &'a str,
    pub host: &'a str,
    pub port: u16,
    pub target: &'a str,
}

impl<'a> Destination<'a> {
    pub fn parse(url: &'a str, local_http: bool) -> Option<Self> {
        if url.bytes().any(|b| b.is_ascii_control() || b == b' ') {
            return None;
        }
        let (scheme, rest, default_port) = if let Some(rest) = url.strip_prefix("https://") {
            ("https", rest, 443)
        } else if local_http {
            ("http", url.strip_prefix("http://")?, 80)
        } else {
            return None;
        };
        let (authority, target) = rest.split_at(rest.find(['/', '?', '#']).unwrap_or(rest.len()));
        let (host, port) = match authority.split_once(':') {
            Some((host, digits)) if digits.bytes().all(|b| b.is_ascii_digit()) => {
                (host, digits.parse().ok()?)
            }
            Some(_) => return None,
            None => (authority, default_port),
        };
        // Leave room for command syntax inside ESP-AT's 256-byte line limit.
        if host.is_empty()
            || host.len() > 220
            || port == 0
            || !host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.'))
            || (scheme == "http"
                && !host
                    .parse::<core::net::Ipv4Addr>()
                    .is_ok_and(|address| address.is_private()))
        {
            return None;
        }
        Some(Self {
            scheme,
            authority,
            host,
            port,
            target,
        })
    }

    pub fn origin(&self) -> String {
        format!("{}://{}", self.scheme, self.authority)
    }

    pub fn loopback_url(&self, port: u16) -> String {
        let slash = if self.target.starts_with('/') {
            ""
        } else {
            "/"
        };
        format!("{}://127.0.0.1:{port}{slash}{}", self.scheme, self.target)
    }

    pub fn tls_server_name(&self) -> Option<&'a str> {
        (self.scheme == "https").then_some(self.host)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Timeout,
    Io,
    Framing,
    Rejected,
}

/// All reads and writes in a transaction share one absolute timeout.
pub trait Port {
    fn begin(&mut self, timeout_secs: u32);
    fn write(&mut self, bytes: &[u8]) -> Result<(), Error>;
    fn read_exact(&mut self, bytes: &mut [u8]) -> Result<(), Error>;
}

pub struct Link<P> {
    pub port: P,
    pub online: bool,
    pub closed: bool,
}

impl<P: Port> Link<P> {
    pub fn new(port: P) -> Self {
        Self {
            port,
            online: false,
            closed: true,
        }
    }

    pub fn command(
        &mut self,
        cmd: &[u8],
        seconds: u32,
        mut visit: impl FnMut(&[u8]),
    ) -> Result<(), Error> {
        self.start(cmd, seconds)?;
        self.reply(b"OK", &mut visit)
    }

    pub fn simple(&mut self, cmd: &[u8]) -> Result<(), Error> {
        self.command(cmd, 5, |_| {})
    }

    /// Apply the station name before joining, so the first DHCP request uses it.
    /// Some older modems reject the optional hostname command.
    pub fn join_station(&mut self, command: &[u8], hostname: &str) -> Result<bool, Error> {
        if !Hostname::is_wifi_label(hostname) {
            return Err(Error::Rejected);
        }
        let hostname_command = format!("AT+CWHOSTNAME=\"{hostname}\"");
        let hostname_applied = match self.command(hostname_command.as_bytes(), 1, |_| {}) {
            Ok(()) => true,
            Err(Error::Rejected) => false,
            Err(error) => return Err(error),
        };
        self.online = false;
        self.command(command, 20, |_| {})?;
        if !self.online {
            return Err(Error::Rejected);
        }
        Ok(hostname_applied)
    }

    pub fn start_sntp(&mut self) -> Result<(), Error> {
        self.command(br#"AT+CIPSNTPCFG=1,0,"pool.ntp.org""#, 1, |_| {})
    }

    pub fn network_time_ms(&mut self) -> Result<Option<u64>, Error> {
        let mut seconds = None;
        self.command(b"AT+SYSTIMESTAMP?", 1, |line| {
            if let Some(value) = line.strip_prefix(b"+SYSTIMESTAMP:") {
                seconds = number::<u64>(value);
            }
        })?;
        Ok(seconds
            .and_then(|s| s.checked_mul(1000))
            .filter(|ms| crate::os::clock::valid_time(*ms)))
    }

    /// Ask once after association. Ignore the gateway, netmask and IPv6 records.
    pub fn station_address(&mut self) -> Result<Option<core::net::Ipv4Addr>, Error> {
        let mut address = None;
        self.command(b"AT+CIPSTA?", 1, |line| {
            if let Some(ip) = line
                .strip_prefix(b"+CIPSTA:ip:\"")
                .and_then(|field| field.strip_suffix(b"\""))
            {
                address = number::<core::net::Ipv4Addr>(ip);
            }
        })?;
        Ok(address.filter(|ip| self.online && !ip.is_unspecified() && !ip.is_broadcast()))
    }

    /// A missing measurement alone does not mean the station disconnected.
    pub fn signal_rssi(&mut self) -> Result<Option<i8>, Error> {
        let mut no_ap = false;
        let mut reading = None;
        self.command(b"AT+CWJAP?", 1, |line| {
            no_ap |= line == b"No AP";
            if let Some(value) = joined_rssi(line) {
                reading = Some(value);
            }
        })?;
        if no_ap {
            self.online = false;
        }
        Ok(reading.filter(|_| self.online))
    }

    fn start(&mut self, cmd: &[u8], seconds: u32) -> Result<(), Error> {
        self.port.begin(seconds);
        self.port.write(cmd)?;
        self.port.write(b"\r\n")
    }

    // Only read binary payloads after a length-prefixed CIPRECVDATA response.
    // In particular, CRLF/OK and unsolicited event text in TLS bytes are opaque.
    fn reply(&mut self, expected: &[u8], visit: &mut impl FnMut(&[u8])) -> Result<(), Error> {
        let mut line = [0; 320];
        let mut len = 0;
        loop {
            let mut byte = [0];
            self.port.read_exact(&mut byte)?;
            match byte[0] {
                b'\n' => {
                    let text = line[..len].strip_suffix(b"\r").unwrap_or(&line[..len]);
                    if text == expected {
                        return Ok(());
                    }
                    match text {
                        b"ERROR" | b"FAIL" | b"SEND FAIL" => return Err(Error::Rejected),
                        b"WIFI GOT IP" => self.online = true,
                        b"WIFI DISCONNECT" | b"ready" => self.online = false,
                        b"CONNECT" => self.closed = false,
                        b"CLOSED" => self.closed = true,
                        b"" => (),
                        _ => visit(text),
                    }
                    len = 0;
                }
                b'>' if len == 0 && expected == b">" => return Ok(()),
                b',' if expected == b"+CIPRECVDATA:" && line[..len].starts_with(expected) => {
                    visit(&line[expected.len()..len]);
                    return Ok(());
                }
                b => {
                    *line.get_mut(len).ok_or(Error::Framing)? = b;
                    len += 1;
                }
            }
        }
    }

    pub fn tcp_connect(&mut self, dest: &Destination<'_>) -> Result<(), Error> {
        self.simple(b"AT+CIPMUX=0")?;
        self.simple(b"AT+CIPDINFO=0")?;
        self.simple(b"AT+CIPRECVTYPE=1")?;
        self.command(
            format!("AT+CIPSTART=\"TCP\",\"{}\",{}", dest.host, dest.port).as_bytes(),
            15,
            |_| {},
        )?;
        self.closed = false;
        Ok(())
    }

    pub fn send(&mut self, bytes: &[u8]) -> Result<(), Error> {
        self.start(format!("AT+CIPSEND={}", bytes.len()).as_bytes(), 5)?;
        self.reply(b">", &mut |_| {})?;
        self.port.write(bytes)?;
        self.reply(b"SEND OK", &mut |_| {})
    }

    pub fn receive(&mut self, buffer: &mut [u8]) -> Result<usize, Error> {
        let mut available = None;
        self.command(b"AT+CIPRECVLEN?", 5, |line| {
            if let Some(fields) = line.strip_prefix(b"+CIPRECVLEN:") {
                let first = fields.split(|&b| b == b',').next().unwrap_or_default();
                available = if first.is_empty() {
                    Some(0)
                } else {
                    number::<usize>(first)
                };
            }
        })?;
        let requested = available.ok_or(Error::Framing)?.min(buffer.len());
        if requested == 0 {
            return Ok(0);
        }
        self.start(format!("AT+CIPRECVDATA={requested}").as_bytes(), 5)?;
        let mut size = None;
        self.reply(b"+CIPRECVDATA:", &mut |field| size = number::<usize>(field))?;
        let size = size
            .filter(|n| (1..=requested).contains(n))
            .ok_or(Error::Framing)?;
        self.port.read_exact(&mut buffer[..size])?;
        self.reply(b"OK", &mut |_| {})?;
        Ok(size)
    }
}

#[cfg(test)]
#[path = "../../tests/drivers/modem.rs"]
mod tests;
