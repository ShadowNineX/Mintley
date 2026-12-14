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
fn c5_uses_utc_and_rejects_unsynchronized_or_invalid_timestamps() {
    let mut link = from_reply(b"OK\r\n+TIME_UPDATED\r\n+SYSTIMESTAMP:1797157017\r\nOK\r\n");
    link.start_sntp().unwrap();
    assert_eq!(link.network_time_ms(), Ok(Some(1_797_157_017_000)));
    assert_eq!(
        link.port.tx,
        b"AT+CIPSNTPCFG=1,0,\"pool.ntp.org\"\r\nAT+SYSTIMESTAMP?\r\n"
    );
    for bad in ["0", "bad", "18446744073709551615", "4102444800"] {
        let reply = format!("+SYSTIMESTAMP:{bad}\r\nOK\r\n");
        assert_eq!(from_reply(reply.as_bytes()).network_time_ms(), Ok(None));
    }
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
fn station_hostname_is_sent_before_join_for_each_association() {
    let join = br#"AT+CWJAP="example","""#;
    let mut link = from_reply(b"OK\r\nWIFI GOT IP\r\nOK\r\nOK\r\nWIFI GOT IP\r\nOK\r\n");
    assert_eq!(link.join_station(join, "trmnl-x-mintley"), Ok(true));
    assert_eq!(link.join_station(join, "desk-2"), Ok(true));
    assert_eq!(
        link.port.tx,
        b"AT+CWHOSTNAME=\"trmnl-x-mintley\"\r\nAT+CWJAP=\"example\",\"\"\r\n\
          AT+CWHOSTNAME=\"desk-2\"\r\nAT+CWJAP=\"example\",\"\"\r\n"
    );
}

#[test]
fn rejected_hostname_command_still_joins_but_transport_failure_stops() {
    let mut link = from_reply(b"ERROR\r\nWIFI GOT IP\r\nOK\r\n");
    let join = br#"AT+CWJAP="example","""#;
    assert_eq!(link.join_station(join, "mintley"), Ok(false));
    assert!(link.online);
    let mut link = from_reply(b"");
    assert_eq!(link.join_station(join, "mintley"), Err(Error::Timeout));
    assert_eq!(link.port.tx, b"AT+CWHOSTNAME=\"mintley\"\r\n");
}

#[test]
fn invalid_station_names_never_generate_at_commands() {
    for name in [
        "",
        "-mintley",
        "mintley-",
        "desk x",
        "mixedCase",
        "host.local",
        "mïntley",
        "name\"\r\nAT",
        "abcdefghijklmnopqrstuvwxyz0",
    ] {
        let mut link = from_reply(b"");
        assert_eq!(link.join_station(b"join", name), Err(Error::Rejected));
        assert!(link.port.tx.is_empty());
    }
    assert!(Hostname::is_wifi_label("abcdefghijklmnopqrstuvwxyz"));
}

#[test]
fn tunnel_keeps_authority_out_of_request_target_and_rejects_injection() {
    let endpoint = Destination::parse("https://a.example:8443/path?q=1", false).unwrap();
    assert_eq!(endpoint.authority, "a.example:8443");
    assert_eq!(endpoint.target, "/path?q=1");
    assert_eq!(endpoint.tls_server_name(), Some("a.example"));
    assert_eq!(
        endpoint.loopback_url(47500),
        "https://127.0.0.1:47500/path?q=1"
    );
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
        assert!(Destination::parse(bad, false).is_none());
    }
}

#[test]
fn tunnel_uses_http_only_for_approved_private_addresses() {
    let endpoint = Destination::parse("http://192.168.1.22?x=1", true).unwrap();
    assert_eq!(endpoint.authority, "192.168.1.22");
    assert_eq!(endpoint.tls_server_name(), None);
    assert_eq!(endpoint.loopback_url(47500), "http://127.0.0.1:47500/?x=1");
    assert_eq!(endpoint.origin(), "http://192.168.1.22");
    let mut link = from_reply(b"OK\r\nOK\r\nOK\r\nCONNECT\r\nOK\r\n");
    link.tcp_connect(&Destination::parse(&endpoint.origin(), true).unwrap())
        .unwrap();
    assert!(
        link.port
            .tx
            .ends_with(b"AT+CIPSTART=\"TCP\",\"192.168.1.22\",80\r\n")
    );

    let endpoint = Destination::parse("http://10.0.0.2:8080/a", true).unwrap();
    assert_eq!(endpoint.authority, "10.0.0.2:8080");
    assert_eq!(endpoint.loopback_url(47500), "http://127.0.0.1:47500/a");
    assert_eq!(
        Destination::parse(&endpoint.origin(), true).unwrap().port,
        8080
    );

    for (url, local_http) in [
        ("http://10.0.0.2/a", false),
        ("http://1.1.1.1/a", true),
        ("http://a.example/a", true),
        ("http://010.0.0.2/a", true),
        ("http://10.0.0.2@127.0.0.1/a", true),
    ] {
        assert!(Destination::parse(url, local_http).is_none(), "{url}");
    }
}

#[test]
fn http_opt_in_keeps_https_encrypted_with_its_original_server_name() {
    let endpoint = Destination::parse("https://10.0.0.2/a", true).unwrap();
    assert_eq!(endpoint.origin(), "https://10.0.0.2");
    assert_eq!(endpoint.loopback_url(47500), "https://127.0.0.1:47500/a");
    assert_eq!(endpoint.tls_server_name(), Some("10.0.0.2"));
    let mut link = from_reply(b"OK\r\nOK\r\nOK\r\nCONNECT\r\nOK\r\n");
    link.tcp_connect(&Destination::parse(&endpoint.origin(), true).unwrap())
        .unwrap();
    assert!(
        link.port
            .tx
            .ends_with(b"AT+CIPSTART=\"TCP\",\"10.0.0.2\",443\r\n")
    );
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

#[test]
fn station_query_accepts_only_the_live_station_address() {
    let mut link = from_reply(
        b"+CIPSTA:ip:\"192.0.2.14\"\r\n+CIPSTA:gateway:\"192.0.2.1\"\r\n+CIPSTA:netmask:\"255.255.255.0\"\r\nOK\r\n\
          +CIPSTA:ip:\"0.0.0.0\"\r\nOK\r\n+CIPSTA:ip:\"bad\"\r\nOK\r\nERROR\r\n\
          +CIPSTA:ip:\"192.0.2.15\"\r\nWIFI DISCONNECT\r\nOK\r\n",
    );
    link.online = true;
    assert_eq!(link.station_address(), Ok(Some([192, 0, 2, 14].into())));
    assert_eq!(link.port.tx, b"AT+CIPSTA?\r\n");
    assert_eq!(link.station_address(), Ok(None));
    assert_eq!(link.station_address(), Ok(None));
    assert_eq!(link.station_address(), Err(Error::Rejected));
    assert!(link.online);
    assert_eq!(link.station_address(), Ok(None));
    assert!(!link.online);
}

#[test]
fn association_query_distinguishes_busy_invalid_and_disconnected() {
    let mut link = from_reply(
        b"+CWJAP:\"test,net\",\"00:01:02:03:04:05\",40,-69,0,1,3,0,1\r\nOK\r\n\
          +CWJAP:invalid\r\nOK\r\nERROR\r\nNo AP\r\nOK\r\n",
    );
    link.online = true;
    assert_eq!(link.signal_rssi(), Ok(Some(-69)));
    assert_eq!(link.port.tx, b"AT+CWJAP?\r\n");
    assert_eq!(link.signal_rssi(), Ok(None));
    assert!(link.online);
    assert_eq!(link.signal_rssi(), Err(Error::Rejected));
    assert!(link.online);
    assert_eq!(link.signal_rssi(), Ok(None));
    assert!(!link.online);

    let mut link = from_reply(b"WIFI DISCONNECT\r\nOK\r\n");
    link.online = true;
    assert_eq!(link.signal_rssi(), Ok(None));
    assert!(!link.online);
}
