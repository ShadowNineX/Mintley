//! ESP-AT framing for the X's ESP32-C5. The host tests exercise the same wire
//! protocol as UART0. Only the transport and power sequencing depend on ESP-IDF.
extern crate alloc;

use alloc::{format, vec::Vec};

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

/// A validated TCP destination. Only the DNS name and port go into CIPSTART.
/// The request target travels inside the TLS session.
#[derive(Debug, PartialEq, Eq)]
pub struct Destination<'a> {
    pub authority: &'a str,
    pub host: &'a str,
    pub port: u16,
    pub target: &'a str,
}

impl<'a> Destination<'a> {
    pub fn https(url: &'a str) -> Option<Self> {
        if url.bytes().any(|b| b.is_ascii_control() || b == b' ') {
            return None;
        }
        let rest = url.strip_prefix("https://")?;
        let (authority, target) = rest.split_at(rest.find(['/', '?', '#']).unwrap_or(rest.len()));
        let (host, port) = match authority.split_once(':') {
            Some((host, digits)) if digits.bytes().all(|b| b.is_ascii_digit()) => {
                (host, digits.parse().ok()?)
            }
            Some(_) => return None,
            None => (authority, 443),
        };
        // Leave room for command syntax inside ESP-AT's 256-byte line limit.
        if host.is_empty()
            || host.len() > 220
            || port == 0
            || !host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.'))
        {
            return None;
        }
        Some(Self {
            authority,
            host,
            port,
            target,
        })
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
mod tests {
    use super::*;

    #[derive(Default)]
    struct Capture<'a> {
        rx: &'a [u8],
        tx: Vec<u8>,
    }

    impl Port for Capture<'_> {
        fn begin(&mut self, _: u32) {}
        fn write(&mut self, bytes: &[u8]) -> Result<(), Error> {
            self.tx.extend_from_slice(bytes);
            Ok(())
        }
        fn read_exact(&mut self, bytes: &mut [u8]) -> Result<(), Error> {
            let (part, rest) = self
                .rx
                .split_at_checked(bytes.len())
                .ok_or(Error::Timeout)?;
            bytes.copy_from_slice(part);
            self.rx = rest;
            Ok(())
        }
    }

    fn from_reply(rx: &[u8]) -> Link<Capture<'_>> {
        Link::new(Capture {
            rx,
            ..Default::default()
        })
    }

    #[test]
    fn scan_preserves_literal_ssids_band_and_signal() {
        let ap = scan_result(br#"+CWLAP:(3,"my,"net\","bad","00:01:02:03:04:05",36)"#);
        assert!(ap.is_none());
        let ap = scan_result(br#"+CWLAP:(3,"my,"net\",-69,"00:01:02:03:04:05",36,0,0)"#).unwrap();
        assert_eq!(ap.ssid, br#"my,"net\"#);
        assert_eq!(ap.channel, 36);
        assert_eq!(ap.rssi, -69);
        assert!(ap.protected);
        assert!(
            !scan_result(br#"+CWLAP:(0,"guest",-42,"00:01:02:03:04:05",11)"#)
                .unwrap()
                .protected
        );
        assert!(scan_result(br#"+CWLAP:(5,"office",-42,"00:01:02:03:04:05",11)"#).is_none());
        assert_eq!(
            joined_rssi(br#"+CWJAP:"my,"ssid","00:01:02:03:04:05",40,-68,0"#),
            Some(-68)
        );
    }

    #[test]
    fn duplicate_names_cannot_downgrade_security_or_fill_the_list() {
        let mut list = Vec::new();
        for line in [
            br#"+CWLAP:(3,"home",-72,"00:01:02:03:04:05",11)"#,
            br#"+CWLAP:(3,"home",-61,"00:01:02:03:04:06",40)"#,
            br#"+CWLAP:(0,"home",-45,"00:01:02:03:04:07",11)"#,
            br#"+CWLAP:(0,"away",-75,"00:01:02:03:04:08",11)"#,
        ] {
            collect_network(&mut list, line, 1);
        }
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].ssid, b"home");
        assert_eq!(list[0].channel, 40);
        assert!(list[0].protected);
    }

    #[test]
    fn joining_quotes_fields_and_rejects_control_bytes() {
        assert_eq!(
            join_command("Ö,net".as_bytes(), br#"abcd"\,e"#).unwrap(),
            r#"AT+CWJAP="Ö\,net","abcd\"\\\,e""#.as_bytes()
        );
        assert!(join_command(b"bad\r\nAT", b"").is_none());
        assert!(join_command(b"open", b"short").is_none());
        assert!(join_command(b"open", &[0; 8]).is_none());
        assert!(join_command(&[b'a'; 33], b"").is_none());
    }

    #[test]
    fn tunnel_keeps_authority_out_of_request_target_and_rejects_injection() {
        let endpoint = Destination::https("https://a.example:8443/path?q=1").unwrap();
        assert_eq!(endpoint.authority, "a.example:8443");
        assert_eq!(endpoint.target, "/path?q=1");
        let mut link = from_reply(b"OK\r\nOK\r\nOK\r\nCONNECT\r\nOK\r\n");
        link.tcp_connect(&endpoint).unwrap();
        assert!(
            link.port
                .tx
                .ends_with(b"AT+CIPSTART=\"TCP\",\"a.example\",8443\r\n")
        );
        for bad in [
            "http://a",
            "https://x@y",
            "https://a\",\r\nAT",
            "https://:0",
            "https://a:0/",
            "https://a/#\r\n",
        ] {
            assert!(Destination::https(bad).is_none());
        }
    }

    #[test]
    fn passive_receive_preserves_binary_and_interleaved_status() {
        let mut link = from_reply(b"WIFI GOT IP\r\n+IPD,10\r\n+CIPRECVLEN:10,,,,,\r\nOK\r\n+CIPRECVDATA:10,\x00\r\nOK\r\n>\xFF!\r\nOK\r\n");
        let mut buffer = [0; 20];
        assert_eq!(link.receive(&mut buffer), Ok(10));
        assert_eq!(&buffer[..10], b"\x00\r\nOK\r\n>\xFF!");
        assert!(link.online);
        assert!(link.port.rx.is_empty());
    }

    #[test]
    fn bad_or_partial_frames_never_escape_as_payload() {
        let mut buffer = [0; 8];
        let mut link = from_reply(b"+CIPRECVLEN:5\r\nOK\r\n+CIPRECVDATA:6,");
        assert_eq!(link.receive(&mut buffer), Err(Error::Framing));
        let mut link = from_reply(b"+CIPRECVLEN:5\r\nOK\r\n+CIPRECVDATA:5,\xff");
        assert_eq!(link.receive(&mut buffer), Err(Error::Timeout));
        let mut link = from_reply(b"ERROR\r\n");
        assert_eq!(link.send(b"test"), Err(Error::Rejected));
        assert_eq!(link.port.tx, b"AT+CIPSEND=4\r\n");
    }

    #[test]
    fn send_requires_prompt_and_final_confirmation() {
        let mut link = from_reply(b"OK\r\n>Recv 4 bytes\r\nSEND OK\r\n");
        link.send(b"test").unwrap();
        assert_eq!(link.port.tx, b"AT+CIPSEND=4\r\ntest");
        let mut link = from_reply(b"OK\r\n>WIFI DISCONNECT\r\nSEND FAIL\r\n");
        link.online = true;
        assert_eq!(link.send(b"test"), Err(Error::Rejected));
        assert!(!link.online);
    }
}
