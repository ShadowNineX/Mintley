# Built-in app services

The X and the emulated ESP run the same Rust services. The composition root supplies storage, time, power and connectivity. A view returns an effect to its host. The host checks the requesting installation and its permissions before using a protected service. Installed apps use the [sandbox and SDK](app-platform.md). They have no direct access to private settings, radio credentials or sockets.

The [guest adapter](../src/os/esp/app_runtime/access.rs) validates request payloads and derives a scope. The [permission store](../src/services/access.rs) binds decisions to the installation. The [native player adapter](../src/os/esp/services/trmnl_access.rs) has a distinct built-in subject. It requires the appropriate network grant and, when hidden, an ongoing background grant. The TRMNL worker asks separately before reading the station address or attaching battery and signal headers to Cloud requests. A pending action can resume only for the precise permission prompt it created. Changing the account, device token, source or custom server cancels that continuation. An app cannot use the trusted package installer or time synchronization to perform arbitrary network requests.

## Save a preference

```rust
use crate::os::Preferences;

fn toggle_fullscreen() -> std::io::Result<bool> {
    let prefs = Preferences::open("reader")?;
    let fullscreen = prefs.key("fullscreen");
    let current = fullscreen.get_or(false)?;
    fullscreen.set(!current)
}
```

Use one namespace per service. The ESP backend accepts ASCII names of 1–15 bytes for both namespaces and keys. Keep a key's type stable. Choose a single writer per key. A read followed by a write is not a transaction.

- `key.get::<u32>()?` returns `None` if absent. `key.get_or(900u32)?` supplies the default only in that case. Both propagate read and decoding errors.
- `key.set(value)?` skips unchanged data. Otherwise it commits once, checks the stored bytes and returns the verified value. Publish the change to the UI after this succeeds.
- `key.remove()?` forgets the value. Removing a missing key succeeds.
- Supported types include `bool`, `u8`, `u32`, fixed byte arrays and UTF-8 strings up to 512 bytes. For fields that belong together, implement [Record](../src/api/native/preferences.rs) and validate lengths and values in the decoder. Examples include the [Wi-Fi profile](../src/os/radio/profile.rs) and [TRMNL link](../src/apps/trmnl/setup.rs).

The [storage service](../src/os/esp/services/storage.rs) owns startup and filesystem provisioning. The [NVS](../src/drivers/esp/nvs.rs) and [volume](../src/drivers/esp/volume.rs) drivers own ESP handles and flash calls. Use [Unix paths](filesystem.md) for user-editable files. Keep credentials outside that namespace.

The development firmware uses **unencrypted NVS**. A raw flash reader or a copy of the simulator's saved flash can expose credentials. Forget removes the active record without a secure erase. See [Espressif's NVS security notes](https://docs.espressif.com/projects/esp-idf/en/stable/esp32s3/api-reference/storage/nvs_flash.html#security-tampering-and-robustness).

## Use Wi-Fi

For app requests use [the SDK contract](sdk.md) and [destination checks](app-network.md). The firmware host supplies a per-request authorization check to `network::app_fetch`. It runs again at each redirect. The OS reserves the unrestricted transport for operations with their own authority, such as a package installation requested by the device owner.

Use `network::online()` or the worker's `ServiceContext::wifi_online` to decide whether to offer a network action. The [network service](../src/os/esp/services/network.rs) checks connectivity again at send time. It returns `NotConnected` without enabling Wi-Fi. Requests default to HTTPS and require a response size limit. Add `.headers(&headers)` or `.patch(bytes)` as needed. Only anonymous downloads follow redirects.

For an interactive app, offer **Connect to Wi-Fi** when the current operation requires it. Have the [session](../src/os/session/input.rs) route that action to `open_wifi()`. Back restores the caller's page. Keep local actions accessible and do not start a sign-in or pairing operation automatically. A connected station can still have an unreachable server. Offer a retry in that case. Background jobs use `ServiceContext::allows_run` and wait for connectivity without opening Settings.

## Register a service

The board and emulator each construct a [ServiceWakes](../src/os/power/services.rs) coordinator. The host calls `register()` once per built-in worker and passes the resulting `WakeSource` into the app. A worker calls `begin()` around a transaction and publishes its next authorized wall-clock deadline with `turn.schedule(...)`. Use `None` to clear the deadline. Invalidate the source on revocation so an old completion cannot reinstate it. The OS obtains a nonblocking pause before sleep or reboot. The pause merges native deadlines with the guest supervisor's holds and monotonic timers, translated to wall time at the boundary.

## SSH authentication

[Password setup and recovery](filesystem.md#changing-the-ssh-password) use a short-lived code generated locally. Only its digest is held for comparison. The simulator sends the digest to its emulator. The panel retains the displayed code until repaint, so the board explicitly exits setup and overwrites that image before sleep or restart. The server verifies a replacement before committing a versioned salted PBKDF2-HMAC-SHA-256 record with 600,000 iterations. The [verifier](../src/services/password.rs) uses constant-time comparison. Password input is hidden and buffers are wiped on exit.

The password length and iteration count draw on [NIST password guidance](https://pages.nist.gov/800-63-4/sp800-63b.html) and the [OWASP password storage guide](https://cheatsheetseries.owasp.org/cheatsheets/Password_Storage_Cheat_Sheet.html). Check entropy availability against [the ESP32-S3 RNG guidance](https://docs.espressif.com/projects/esp-idf/en/stable/esp32s3/api-reference/system/random.html) and measure KDF latency on the board before treating the development build as production authentication.

## Read capacity

[Settings](../src/apps/settings/view.rs) requests a snapshot on entry and when you open **Storage & memory**. Tap center to refresh it on demand. The [resource service](../src/os/esp/services/mod.rs) measures free and total byte-addressable internal heap, PSRAM heap and mounted FAT space. The emulator sends these six counts from the guest on request, so desktop memory and disk sizes never appear as device capacity.

**Internal RAM** is the fast working memory inside the processor. Some system tasks and drivers need it even when the other meter shows plenty of space. **PSRAM** (pseudo-static RAM) is extra working memory. The X has 8 MiB of it. Mintley uses it for large allocations such as the two [screen buffers](display-hardware.md). The meters show the memory the allocator can use, so their totals may be lower than the installed capacity. Both pools lose their contents when power is removed. See [Espressif's memory guide](https://docs.espressif.com/projects/esp-idf/en/stable/esp32s3/api-guides/external-ram.html) for the hardware constraints.

[Storage & memory](../src/apps/settings/storage.rs) subtracts free bytes from total bytes before rounding. **Apps & files** covers the usable filesystem. The X dedicates 9 MiB to that partition and the filesystem reserves part of it, leaving about 8.8 MiB for user data. Firmware and private settings live in other partitions. Small amounts appear in KiB or bytes. Missing or inconsistent readings show **Unavailable**.
