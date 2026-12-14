# Wi-Fi on TRMNL X Gen 1

The physical build gives UART0 to the ESP32-C5. The emulator keeps UART0 for
the simulator protocol and uses the S3 Wi-Fi API. Only the hardware target
can exercise the C5.

## Joining a network

Open **Settings → Wi-Fi**, scan, choose an SSID and enter its passphrase
through the OS keyboard. The C5 scans both bands. Settings has one row per
SSID, so the driver prefers a secured entry and then the strongest signal.
A selected channel of 36 or above routes the connection through the C5.
The modem can choose either band when several access points share a name.
For a conclusive 5 GHz test, use a distinct 5 GHz-only SSID and check the
association on the access point. The S3 handles 2.4 GHz selections, direct
connections without a matching scan result and fallback scans when the C5
cannot start. The S3 station MAC remains the application device identity
across both paths.

The C5 path accepts visible open and personal Wi-Fi networks. It filters
enterprise and WEP scan entries. The driver caps the list at 32 names.
Connection status and errors go to the OS, with no credential or raw
command logging. Explicit disconnect cancels an active join or relay.

## Station IP address

The S3 supplies IPv4 on the station GOT_IP event. On the C5, Mintley asks for the [station configuration](https://docs.espressif.com/projects/esp-at/en/latest/esp32c5/AT_Command_Set/Wi-Fi_AT_Commands.html#at-cipsta) once after association. It parses only the station IPv4 field. If the optional query fails, the connection can still work. The next join obtains a new address. The C5 path does not poll for mid-session DHCP changes.

Wi-Fi Settings, Device status, the TRMNL device page and `wifi status` reuse this report. A rescan on the same connection preserves the address. Reconnecting, disconnecting or turning off Wi-Fi removes the old address. The C5 supports outbound traffic. For an incoming SSH connection use the S3 network.

## Signal strength

Run `wifi status` to compare the latest sample with the panel. Mintley reads
the connected access point from [AT+CWJAP? on the C5](https://docs.espressif.com/projects/esp-at/en/latest/esp32c5/AT_Command_Set/Wi-Fi_AT_Commands.html)
or the most recent beacon via [esp_wifi_sta_get_rssi on the S3](https://docs.espressif.com/projects/esp-idf/en/stable/esp32s3/api-reference/network/esp_wifi.html#_CPPv421esp_wifi_sta_get_rssiPi).
It samples on connection, on wake and every 10 seconds while awake. A missing
or invalid reading triggers a retry after 3 seconds. Reading status does not
start a scan. Battery sampling stays on its own one-minute timer.

| Connection | Dark parts of the icon |
| --- | --- |
| Disconnected | None |
| Connected, no measurement | Dot only |
| −81 dBm or weaker | Dot and one arc |
| −80 through −68 dBm | Dot and two arcs |
| −67 dBm or stronger | Dot and three arcs |

These are Mintley's display thresholds. RSSI measures received signal power.
It does not measure internet speed or whether a server is reachable.

## Board interface and power

[Stock modem configuration](https://github.com/usetrmnl/trmnl-firmware/blob/4ffa33acbe317e559aa50ee505ffa5fe4ed0272d/lib/trmnl_x/include/modem.h)
and [initialization](https://github.com/usetrmnl/trmnl-firmware/blob/4ffa33acbe317e559aa50ee505ffa5fe4ed0272d/lib/trmnl_x/src/modem.cpp#L24-L81)
specify TX43, RX44, RTS1 and CTS2. [The UART driver](../src/drivers/esp/modem/uart.rs)
starts at 115200 baud and uses the volatile 5 Mbaud setting with RTS/CTS.
[Panel power control](../src/drivers/esp/panel/power.rs) owns the shared
expander and releases pins 4 and 5 for normal boot before asserting C5 enable
on pin 6. Mintley does not install or update companion firmware.

[The radio lifecycle](../src/drivers/esp/wifi.rs) keeps the C5 disabled
when idle, including after a scan with no active C5 connection. Light sleep
defers during a busy transaction, then stops the S3 station and disables the
C5. The [sleep scheduler](../src/os/power.rs) leaves them off for display-only and local playlist wakes. Touch, USB activity or a scheduled network check-in can resume a previously requested connection. The S3 keeps
the last successful network, password and radio choice in
[private preferences](services.md). When Wi-Fi is enabled at startup the OS can
rejoin a 5 GHz network on the C5 before scanning. The C5 uses
[volatile ESP-AT settings](https://docs.espressif.com/projects/esp-at/en/latest/esp32c5/AT_Command_Set/Basic_AT_Commands.html#at-sysstore-query-or-set-parameter-store-mode)
for the join. The driver does not erase existing C5 flash settings.

## HTTP and HTTPS

[The relay](../src/drivers/esp/modem/tunnel.rs) forwards one local HTTP or HTTPS
connection at a time through the C5 using
[ESP-AT passive TCP receive](https://docs.espressif.com/projects/esp-at/en/latest/esp32c5/AT_Command_Set/TCP-IP_AT_Commands.html).
The stock archive's factory C5 image contains the required command names.
This still needs a test against the firmware installed on the actual C5.

[The existing HTTP client](../src/drivers/esp/http.rs) on the S3 retains
the original Host header, certificate bundle and TLS hostname. The
[ESP-IDF 5.5.2 TLS adapter](https://github.com/espressif/esp-idf/blob/v5.5.2/components/esp-tls/esp_tls_mbedtls.c#L879-L901)
passes that name to mbedTLS for HTTPS. A listener bound only to IPv4 loopback on a
temporary port connects the two sides. This requires
`CONFIG_LWIP_NETIF_LOOPBACK=y`. An unsupported destination, failed relay or
failed TLS handshake ends the request.

The C5 transport supports outgoing HTTPS to DNS names or IPv4 addresses,
including non-default ports. When the request is eligible for local HTTP,
the relay accepts private IPv4 addresses and preserves the request's scheme,
port and original Host header. See [app network policy](app-network.md) for
the permissions checked before the transport opens a connection. Arbitrary
sockets, incoming SSH, general UDP and native S3 SNTP use the S3 radio. Check
the system clock before testing TLS.

## Validation

Run `cargo test --locked modem` to exercise literal SSIDs,
duplicate network selection, command escaping, host parsing and binary
framing. A successful build or host test cannot confirm board wiring,
radio performance, certificate validation on the actual device or current
draw.

After hardware authorization and recovery preflight, check both bands,
a rejected password, cancellation, scan fallback, and association across
repeated light sleep cycles. Use a controlled HTTPS server to confirm SNI
and Host, transfer a full panel image, and check rejection of a wrong-name
certificate and an untrusted chain. Measure idle and sleep current against
stock with the same AP, display and USB state.
