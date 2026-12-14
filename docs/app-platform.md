# Mintley app platform

## System apps

The default Home layout has an **Apps** widget that opens a grid of built-in and installed apps. Widgets can be added, removed, resized and reordered in Settings; holding center on Home opens Apps even without its widget. Use the left and right zones to move, center to open, or swipe across all three zones to change pages. Hold right on an installed app or press Delete to open its removal confirmation. Left or Esc cancels. Center or Enter confirms. Built-ins have stable system IDs and are protected from removal. A built-in can contribute a section to Settings. The ESP32-S3 firmware owns focus timer state, the TRMNL playlist player, radio control, and on-screen keyboard editing. The [OS session](development.md) routes navigation and builds each view for the Slint compositor. The simulator hosts both components while the firmware runs under emulation. [TRMNL settings and sync](trmnl.md)

Clock, Settings and TRMNL use the [native API](../src/api/native/mod.rs) for inputs and view data. The [firmware worker](../src/firmware/src/trmnl/mod.rs) owns TRMNL downloads and the slide cache. The [network service](../src/services/network.rs) checks which permission each destination needs. Built-in apps are trusted code in the firmware process.

Mintley's compositor owns the draw target and places the foreground page, status bar, navigation labels, and notifications. The display backend applies the frame and chooses the e-paper refresh. In the emulator, ESP32-S3 firmware sends view data to the Slint compositor on the desktop.

## Sideloaded apps

Use the `mintley-sdk` Rust crate from `src/sdk`. Each app has a unique ID and a Wasm module up to 16 KiB with a `mintley_main() -> i32` export; a signed package may be larger to hold its metadata. The number of apps is limited by free space on the shared data partition (1 MiB in the emulator, 9 MiB in the board layout). WAMR starts each invocation in a fresh instance within a shared 384 KiB allocator pool, with at most one 64 KiB linear-memory page and a 25,000-instruction limit per turn. A pending request can retain its instance across turns; the runtime has at most two guest instances. A guest trap returns the launcher to Apps with the fault message. [WAMR 2.4.6](https://github.com/bytecodealliance/wasm-micro-runtime/tree/0fa421193212b3fb45c7f59ec53662cc2851fcc7)

### Leaving an app

Holding center on an installed app's page acts as Back. Mintley closes the guest page and stops its foreground updates. A completed Wasm invocation has already released its instance. A pending invocation can remain suspended until its two-minute request deadline. Reopening the same installation before expiry can resume the request. Leaving dismisses the prompt and cancels foreground I/O. A driver already processing a call may finish, but its late reply is discarded.

[Background services](background.md) have a separate lifetime and need their own grants. **While open** stops granting access as soon as the owner leaves the foreground. In [TRMNL](trmnl.md), leaving the player retains the cached slide. Scheduled refresh requires **Background refresh**, permission to run in the background and, for online sources, permission to use the destination while in the background.

### Display and notifications

- `mintley_sdk::show_page(title, body)` submits a title of up to 48 UTF-8 bytes and a body of up to 320 bytes. The body can include newlines. Mintley displays the page only when the app was launched in the foreground. The left touchbar zone or Escape returns to Apps.
- `mintley_sdk::toast(message)` queues a message of up to 96 UTF-8 bytes. When notification permission is granted, Mintley displays it for about four seconds.
- `mintley_sdk::local_time()` returns minutes since local midnight. A foreground page that reads this value runs again when the minute changes while the device is awake or after waking.

The host validates page and toast content. A foreground guest can publish a page after a successful turn, including a pending turn; a toast goes through the notification permission policy and cannot be submitted on a pending turn. The public SDK handles the Wasm calls and provides typed errors.

Build the [Notes example](../src/sdk/examples/notes.rs) from the repository root in Bash or WSL.

```bash
rustup target add wasm32-unknown-unknown
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS="-C link-arg=-zstack-size=4096 -C link-arg=--max-memory=65536 -C strip=symbols" \
  cargo build --locked --release -p mintley-sdk --example notes --target wasm32-unknown-unknown
cargo run -p mintley-simulator --locked -- --esp --install-app notes=target/wasm32-unknown-unknown/release/examples/notes.wasm
```

Native Xtensa ELF loading gives code direct CPU execution. On this target it would also need a verified unprivileged boundary and a recovery path for native faults. Espressif's privilege-separation demo uses an older patched ESP-IDF, so native ELF is outside the current app interface. [Espressif ELF loader](https://components.espressif.com/components/espressif/elf_loader/versions/2.1.0/readme?language=en) · [ESP privilege separation](https://github.com/espressif/esp-privilege-separation)

The installer validates a replacement before writing it. Two CRC-checked slots per app on the wear-leveled FAT volume keep the previous committed image available during an interrupted update. Removal frees both slots. The emulator saves this volume next to timer NVS on normal exit. Adding, running, and removing apps leaves the base firmware image intact.

### Declarations and consent

Use [signed packages](packages.md) for publisher continuity and version-checked updates. The signer also creates explicit unsigned development manifests; raw and gzip Wasm are accepted as legacy development images with no declared permissions or services. A signature identifies the key used for later updates, not a publisher trusted before the first installation. The app ID supplied to the installer must match the package.

The manifest limits what the app may request. Only an explicit user decision grants access. When the foreground app requests a declared operation, Mintley can ask for **Deny**, **While open**, or **Always allow**, with Back cancelling the request. **Settings → Apps → Permissions** lists declarations and allows Ask/reset, denial or a grant. To change a resource, select **Choose folder**, **Choose device** or **Choose reading**, pick the resource and then select an access level. Back cancels the selection. Approving another resource replaces the previous one for that permission. For Bluetooth, scan in **Settings → Bluetooth LE** first. Mintley lists connectable devices with unambiguous addresses and asks you to choose again if the list changes. Guest apps can request their own identifier or a battery reading. Only the built-in TRMNL player has a [Cloud pairing and check-in option](trmnl.md#device-information). **While open** remembers the choice and grants access only in the foreground. Stop a running or scheduled service from this page. Background work needs the necessary always grants and cannot display a consent prompt over another app. See [background services](background.md).

App network requests currently accept canonical numeric IPv4 destinations, not DNS names or IPv6. Internet requests require HTTPS and a public address; local-network requests use RFC 1918 private addresses and may use HTTP or HTTPS. Loopback and link-local addresses are rejected, and redirect destinations are revalidated in the same class. HTTPS still needs a certificate valid for the numeric address. The same numeric address rules apply to TRMNL custom servers. Only the authenticated Cloud playlist may supply HTTPS image hostnames to the TRMNL worker. The package installer uses its own network path.
### Compressed packages

The same installer accepts raw Wasm and a single gzip member through the simulator, SFTP plus `apps install`, or `apps install-url`. The encoded file and decoded module must each fit in 16 KiB. The [Rust codec](../src/services/package.rs) checks the gzip trailer, rejects concatenated members and stops decoding at the limit. The runtime validates the module before replacing any installed version. It stores the smaller of the original Wasm and its best-compression gzip representation. Slot checksums cover stored bytes. Only launching the app requires decompression.

To package a build, run `gzip -n -9 -c notes.wasm > notes.wasm.gz`. Serve this file as a binary download.

### Clock

Clock is a native, protected system app. Open **Apps → Clock** or use its Home widget. The `clock` ID is reserved and cannot be installed or removed as a guest. An upgrade retains but ignores any earlier Clock guest package and launcher; it does not preload a guest replacement.

For localhost guest-package testing, add `--app-local-http` to the emulator launch options and serve a guest package from a local HTTP server. The installer maps localhost to the emulator host gateway for that run. On the physical X, `apps install-url` requires HTTPS, including redirects. The firmware smoke test generates its own test-only Wasm time probe and does not ship it.

## Device administration

The opt-in SSH service runs in Rust and uses generated bindings to wolfSSH and wolfCrypt. It is off after every boot and starts only when explicitly enabled in Settings or from the trusted console. Turning it off closes the active session and listener. The `mintley` account can use a configured password or an authorized Ed25519 or P-256 public key; the server generates its host key on first start. OpenSSH can start a PTY session or run a command directly. BreezyBox provides the Unix-style command parser and file commands. Mintley handles the shell session and `apps` command in Rust. SFTP and the shell share a [Unix filesystem](filesystem.md) and start in `/home`. App records and SSH keys live in separate directories on `/data`. [Rust and upstream bindings](development.md#rust-and-upstream-bindings)

For local emulator use, `--ssh-port` forwards host loopback to firmware port 22 and explicitly starts the service for that run. Provision a public key with `--ssh-key`, or open the first-login setup action in Settings and use its one-time on-screen code to choose a password over SSH. The code is valid for five minutes and is cleared from session state on leaving setup or sleeping. Repainting the retained e-paper panel before sleep still needs hardware verification. **Reset SSH password** is available locally while SSH is stopped or setup is needed; confirm it on the device. The old password stays valid until the replacement is committed, and public keys are unchanged. The listener is off after reboot and does not start without a configured credential or an active setup flow. [SSH run instructions](using-mintley.md#sideloading-and-ssh)

The shell adapter uses MIT-licensed BreezyBox. The SSH and crypto components use GPLv3 or commercial terms. The WAMR source is Apache 2.0 with the LLVM exception. [BreezyBox](https://components.espressif.com/components/valdanylchuk/breezybox) · [wolfSSH licensing](https://github.com/wolfSSL/wolfssh/blob/master/COPYING) · [wolfSSL licensing](https://github.com/wolfSSL/wolfssl/blob/master/COPYING)
