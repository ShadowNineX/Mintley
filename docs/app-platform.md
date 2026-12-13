# Mintley app platform

## System apps

Home has an **Apps** card that opens a grid of built-in and installed apps. Use the left and right zones to move, center to open, or swipe across all three zones to change pages. Hold right on an installed app or press Delete to open its removal confirmation. Left or Esc cancels. Center or Enter confirms. Built-ins have stable system IDs and are protected from removal. A built-in can contribute a section to Settings. The ESP32-S3 firmware owns focus timer state, the TRMNL playlist player, radio control, and on-screen keyboard editing. The [OS session](development.md) routes navigation and builds each view for the Slint compositor. The simulator hosts both components while the firmware runs under emulation. [TRMNL settings and sync](trmnl.md)

Apps submit content. Mintley's compositor owns the draw target and places the foreground page, status bar, navigation labels, and notifications. The display backend applies the frame and chooses the e-paper refresh. In the emulator, ESP32-S3 firmware sends view data to the Slint compositor on the desktop.

## Sideloaded apps

Use the `mintley-sdk` Rust crate from `src/sdk`. Each app has a unique ID and a Wasm package up to 16 KiB with a `mintley_main() -> i32` export. The number of apps is limited by free space on the shared data partition (1 MiB in the emulator, 9 MiB in the board layout). WAMR gives each invocation a fresh instance in a bounded 128 KiB arena with one 64 KiB linear-memory page and a 25,000-instruction limit. A guest trap returns the launcher to Apps with the fault message. [WAMR 2.4.6](https://github.com/bytecodealliance/wasm-micro-runtime/tree/0fa421193212b3fb45c7f59ec53662cc2851fcc7)

### Display and notifications

- `mintley_sdk::show_page(title, body)` submits a title of up to 48 UTF-8 bytes and a body of up to 320 bytes. The body can include newlines. Mintley displays the page only when the app was launched in the foreground. The left touchbar zone or Escape returns to Apps.
- `mintley_sdk::toast(message)` queues a message of up to 96 UTF-8 bytes. Mintley displays it for about four seconds.
- `mintley_sdk::local_time()` returns minutes since local midnight. A foreground page that reads this value runs again when the minute changes while the device is awake or after waking.

The host accepts one page and one toast per run. It validates both requests, then publishes them after the entry point returns without trapping. The public SDK handles the Wasm calls and provides typed errors.

Build the [Notes example](../src/sdk/examples/notes.rs) from the repository root in Bash or WSL.

```bash
rustup target add wasm32-unknown-unknown
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS="-C link-arg=-zstack-size=4096 -C link-arg=--max-memory=65536 -C strip=symbols" \
  cargo build --locked --release -p mintley-sdk --example notes --target wasm32-unknown-unknown
cargo run --locked -- --esp --install-app notes=target/wasm32-unknown-unknown/release/examples/notes.wasm
```

Native Xtensa ELF loading gives code direct CPU execution. On this target it would also need a verified unprivileged boundary and a recovery path for native faults. Espressif's privilege-separation demo uses an older patched ESP-IDF, so native ELF is outside the current app interface. [Espressif ELF loader](https://components.espressif.com/components/espressif/elf_loader/versions/2.1.0/readme?language=en) · [ESP privilege separation](https://github.com/espressif/esp-privilege-separation)

The installer validates a replacement before writing it. Two CRC-checked slots per app on the wear-leveled FAT volume keep the previous committed image available during an interrupted update. Removal frees both slots. The emulator saves this volume next to timer NVS on normal exit. Adding, running, and removing apps leaves the base firmware image intact.

### Compressed packages

The same installer accepts raw Wasm and a single gzip member through the simulator, SFTP plus `apps install`, or `apps install-url`. The encoded file and decoded module must each fit in 16 KiB. The [Rust codec](../src/os/package.rs) checks the gzip trailer, rejects concatenated members and stops decoding at the limit. The runtime validates the module before replacing any installed version. It stores the smaller of the original Wasm and its best-compression gzip representation. Slot checksums cover stored bytes. Only launching the app requires decompression.

To package a build, run `gzip -n -9 -c notes.wasm > notes.wasm.gz`. Serve this file as a binary download. The firmware build produces both `clock.wasm` and `clock.wasm.gz` in the same directory.

### Clock

The firmware build packages the [Clock user app](../src/apps/clock) and installs it on first boot. Open **Apps → Clock** on the touchbar. Uninstall it by holding right on the Clock card and confirming, or run `apps remove clock` over SSH. That choice persists across restarts.

Reuse the package from the firmware build with `--install-app clock=target/factory-apps/wasm32-unknown-unknown/release/clock.wasm`. Repeat `--install-app ID=FILE` for other packages.

To reinstall from a package server, run `apps install-url clock https://your-server.example/clock.wasm.gz` over SSH. The firmware checks HTTPS certificates, bounds the download size, and validates the Wasm package before installing it.

For localhost testing, add `--app-local-http` to the emulator launch options and run the following in a second WSL terminal.

```bash
python3 -m http.server 8000 --bind 127.0.0.1 --directory target/factory-apps/wasm32-unknown-unknown/release
```

In the Mintley SSH shell, run `apps install-url clock http://localhost:8000/clock.wasm.gz`. With this flag, the package installer resolves localhost to the emulator's host gateway. The flag is scoped to the current emulator run. The [localhost adapter](../src/simulator/packages.rs) is compiled only for the emulator. On the physical X, `apps install-url` requires HTTPS on every request, including redirects.

## Device administration

The opt-in SSH service runs in Rust and uses generated bindings to wolfSSH and wolfCrypt. The `mintley` account uses an authorized Ed25519 or P-256 public key. The server generates its host key on first start. OpenSSH can start a PTY session or run a command directly. BreezyBox provides the Unix-style command parser and file commands. Mintley handles the shell session and `apps` command in Rust. SFTP and the shell share a [Unix filesystem](filesystem.md) and start in `/home`. App records and SSH keys live in separate directories on `/data`. [Rust and upstream bindings](../README.md#rust-and-upstream-bindings)

For local emulator use, `--ssh-port` forwards host loopback to firmware port 22. Firmware provisioning uses the trusted serial console with `~ssh-key <keytype> <public-key-blob>` and `~ssh-start`. Use `~ssh-stop` to stop the service. [SSH run instructions](../README.md#sideloading-and-ssh)

The shell adapter uses MIT-licensed BreezyBox. The SSH and crypto components use GPLv3 or commercial terms. The WAMR source is Apache 2.0 with the LLVM exception. [BreezyBox](https://components.espressif.com/components/valdanylchuk/breezybox) · [wolfSSH licensing](https://github.com/wolfSSL/wolfssh/blob/master/COPYING) · [wolfSSL licensing](https://github.com/wolfSSL/wolfssl/blob/master/COPYING)
