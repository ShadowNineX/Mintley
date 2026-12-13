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
The OS samples signal on connection and once a minute while awake. It may
take that long to notice a lost C5 link when there is no traffic.

## Board interface and power

[Stock modem configuration](https://github.com/usetrmnl/trmnl-firmware/blob/4ffa33acbe317e559aa50ee505ffa5fe4ed0272d/lib/trmnl_x/include/modem.h)
and [initialization](https://github.com/usetrmnl/trmnl-firmware/blob/4ffa33acbe317e559aa50ee505ffa5fe4ed0272d/lib/trmnl_x/src/modem.cpp#L24-L81)
specify TX43, RX44, RTS1 and CTS2. [The UART driver](../src/drivers/esp/src/modem/uart.rs)
starts at 115200 baud and uses the volatile 5 Mbaud setting with RTS/CTS.
[Panel power control](../src/drivers/esp/src/panel/power.rs) owns the shared
expander and releases pins 4 and 5 for normal boot before asserting C5 enable
on pin 6. Mintley does not install or update companion firmware.

[The radio lifecycle](../src/drivers/esp/src/wifi.rs) keeps the C5 disabled
when idle, including after a scan with no active C5 connection. Light sleep
defers during a busy transaction, then stops the S3 station and disables the
C5. On wake only a previously requested connection resumes. Credentials
are retained in RAM through light sleep. On cold boot or after deep sleep,
select the network again. The C5 uses
[volatile ESP-AT settings](https://docs.espressif.com/projects/esp-at/en/latest/esp32c5/AT_Command_Set/Basic_AT_Commands.html#at-sysstore-query-or-set-parameter-store-mode)
for the join. The driver does not erase existing C5 flash settings.

## HTTPS

[The relay](../src/drivers/esp/src/modem/tunnel.rs) forwards one local TLS
connection at a time through the C5 using
[ESP-AT passive TCP receive](https://docs.espressif.com/projects/esp-at/en/latest/esp32c5/AT_Command_Set/TCP-IP_AT_Commands.html).
The stock archive's factory C5 image contains the required command names.
This still needs a test against the firmware installed on the actual C5.

[The existing HTTP client](../src/drivers/esp/src/http.rs) on the S3 retains
the original Host header, certificate bundle and TLS hostname. The
[ESP-IDF 5.5.2 TLS adapter](https://github.com/espressif/esp-idf/blob/v5.5.2/components/esp-tls/esp_tls_mbedtls.c#L879-L901)
passes that name to mbedTLS. A listener bound only to IPv4 loopback on a
temporary port connects the two sides. This requires
`CONFIG_LWIP_NETIF_LOOPBACK=y`. An unsupported destination, failed relay or
failed TLS handshake ends the request. There is no plaintext fallback.

The C5 transport supports outgoing HTTPS to DNS names or IPv4 addresses,
including non-default ports. It does not create an S3 network interface
for arbitrary sockets. Incoming SSH, general UDP and native S3 SNTP need
the S3 radio. Check the system clock before testing TLS.

## Validation

Run `cargo test --locked -p mintley-drivers modem` to exercise literal SSIDs,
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
