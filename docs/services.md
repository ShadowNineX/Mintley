# Built-in app services

The X and the emulated ESP run the same Rust services. Built-in apps use these APIs inside the firmware. Sideloaded Wasm apps keep their [sandbox and SDK](app-platform.md). They have no direct access to private settings, radio credentials, or sockets.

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
- Supported types include `bool`, `u8`, `u32`, fixed byte arrays and UTF-8 strings up to 512 bytes. For fields that belong together, implement [Record](../src/os/preferences.rs) and validate lengths and values in the decoder. Examples include the [Wi-Fi profile](../src/os/radio/profile.rs) and [TRMNL link](../src/apps/trmnl/setup.rs).

The [storage service](../src/os/esp/services/storage.rs) owns startup and filesystem provisioning. The [NVS](../src/drivers/esp/nvs.rs) and [volume](../src/drivers/esp/volume.rs) drivers own ESP handles and flash calls. Use [Unix paths](filesystem.md) for user-editable files. Keep credentials outside that namespace.

The development firmware uses **unencrypted NVS**. A raw flash reader or a copy of the simulator's saved flash can expose credentials. Forget removes the active record without a secure erase. See [Espressif's NVS security notes](https://docs.espressif.com/projects/esp-idf/en/stable/esp32s3/api-reference/storage/nvs_flash.html#security-tampering-and-robustness).

## Use Wi-Fi

```rust
use crate::os::network;

fn fetch(url: &str) -> std::io::Result<Vec<u8>> {
    network::get(url).body(32 * 1024)
}
```

Use `network::online()` or the worker's `ServiceContext::wifi_online` to decide whether to offer a network action. The [network service](../src/os/esp/services/network.rs) checks connectivity again at send time. It returns `NotConnected` without enabling Wi-Fi. Requests default to HTTPS and require a response size limit. Add `.headers(&headers)` or `.patch(bytes)` as needed. Only anonymous downloads follow redirects.

For an interactive app, offer **Connect to Wi-Fi** when the current operation requires it. Have the [session](../src/os/session/input.rs) route that action to `open_wifi()`. Back restores the caller's page. Keep local actions accessible and do not start a sign-in or pairing operation automatically. A connected station can still have an unreachable server. Offer a retry in that case. Background jobs use `ServiceContext::allows_run` and wait for connectivity without opening Settings.

## Read capacity

[Settings](../src/apps/settings/view.rs) requests a snapshot on entry and when you open **Storage & memory**. Tap center to refresh it on demand. The [resource service](../src/os/esp/services/mod.rs) measures free and total byte-addressable internal heap, PSRAM heap and mounted FAT space. The emulator sends these six counts from the guest on request, so desktop memory and disk sizes never appear as device capacity.

[Storage & memory](../src/apps/settings/storage.rs) subtracts free bytes from total bytes before rounding. **Apps & files** covers the usable filesystem. The X dedicates 9 MiB to that partition and the filesystem reserves part of it, leaving about 8.8 MiB for user data. Firmware and private settings live in other partitions. Small amounts appear in KiB or bytes. Missing or inconsistent readings show **Unavailable**.
