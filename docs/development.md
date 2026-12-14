# Working on Mintley

The desktop executable normally boots the ESP32-S3 guest and provides the window, touchbar simulation and transport. `--native` uses portable host state without the firmware's radio, guest runtime or SSH services. The standalone board runs the Rust session and Slint renderer on the ESP32-S3. The display is read-only; user navigation comes from the three-zone touchbar or the simulator keyboard.

## Workspace boundaries

| Crate | Responsibility |
| --- | --- |
| `mintley-api` | Allocation-free ABI, permissions and bounded requests. The `native` feature adds built-in app contracts, value types and views using `alloc`. |
| `mintley-core` | Portable app lifecycle, package policy, grants, Home layout, power and service supervisor. |
| `mintley-hal` | Portable device interfaces and display boundaries. |
| `mintley-services` | Portable service implementations, package encoding and the optional `mintley-sign` host tool. |
| `mintley-apps` | Focus Timer, Settings and TRMNL logic and presentation, plus the native Clock re-export. Only the API and Clock are internal dependencies. |
| `mintley-shell` | Session, widget editor, touchbar routing, Slint presentation and compositor. The session source is under `src/os/session`. |
| `mintley-sdk` | Public Wasm SDK for installable guest apps. |
| `mintley-clock` | Native Clock system-app state and formatting. |
| `mintley-simulator` | Desktop input, window, storage and ESP emulator transport. |
| `mintley` | Product assembly, including the device loop, emulator protocol and compatibility re-exports for hosts. ESP services are under `src/os/esp`. |

The firmware has its own manifest and lockfile. The [TRMNL worker](../src/firmware/src/trmnl/mod.rs) receives a wake source from the host, alongside the guest supervisor. The shell registers Focus Timer, Clock, TRMNL and System Settings alongside additional in-process apps. Settings opens as an overlay so the shell can retain the current app or launcher selection. See the [verification record](overhaul.md) for the remaining boundaries.

The [Cargo boundary tests](../tests/firmware/test_architecture.py) check direct dependencies and the separate Wasm SDK feature graph. Built-in apps receive [input and view contracts](../src/api/native/mod.rs) from the API. A settings record can encode and decode its own value. The OS owns the storage backend, credentials, keyboard buffer and device access. TRMNL checks a memory budget before decoding a slide in either orientation.

## Add a built-in or a fake service

Implement [`BuiltinApp`](../src/api/native/builtin.rs) with a unique `AppId::User` ID, title, typed view and input handler. At startup, call `Session::register_builtin(Box::new(app), handle_command)` before selecting startup content. The session rejects duplicate IDs and routes each command to the handler registered for its app. Return `BuiltinAction::Changed` for local view edits. For service work, return a command and let the injected handler use the app's service interfaces. The handler runs on the input thread. It can return an immediate text report or queue longer work and deliver a `BuiltinReport` later through `Session::builtin_report`. The [registration test](../tests/os/session.rs) covers input, reports under Settings and return to the launch screen. Built-ins are trusted firmware code. Use a [signed Wasm app](packages.md) when isolation or independent installation is required.

For persistence, implement the existing backend interface and pass it to the same constructor used in production. The [device tests](../tests/device.rs) boot from fake storage, inject write failures and reopen the same state. The [access tests](../tests/services/access.rs) do the same for grants across package replacement. For time-dependent flows, supply a test clock implementing `mintley_hal::MonotonicClock` or pass explicit timestamps to the supervisor. Never sleep a host test to simulate a deadline.

## Following an input

1. The [desktop loop](../src/simulator/desktop.rs) or board adapter passes input and reports to `Session`.
2. The session changes focus or returns an `Effect`; the platform handles persistence, service calls and app lifecycle. Home and startup preferences are acknowledged back into the session only after storage succeeds.
3. An app request is checked against its declared permissions, scope and installation-specific grants before protected I/O. Consent, wake scheduling and cancellation are OS-owned. See [app platform](app-platform.md) and [background work](background.md).
4. `Session::next_frame` coalesces visible changes; the compositor and display backend choose the e-paper update. A pending SSH setup screen must be cleared and repainted before physical sleep because the panel retains its last image.

TRMNL sends `PlayerCommand` to its player and receives `PlayerUpdate` in return. The standalone X transfers the decoded slide with its original pixel buffer and retains only the latest pending frame. The simulator assembles and validates serial image fragments before handing the result to the shell.

Settings receives acknowledged state and emits [typed requests](../src/api/native/settings.rs). The shell routes requests from the active Settings overlay and owns the sensitive confirmations. On the X, settings receive [radio reports](../src/api/native/radio/mod.rs) from the service queue. The emulator formats those reports for the desktop at the console boundary.

[Focus Timer](../src/apps/focus.rs) owns its countdown state, gesture commands and snapshot format. The [device adapter](../src/device.rs) supplies storage and time, handles standby and publishes a `BuiltinReport::Focus`. The app screen and Home widget read that same view through the registry. The emulator carries the reading through the product's [serial codec](../src/wire.rs).

The [firmware event queue](../src/firmware/src/reports.rs) also carries app pages, permission prompts, toasts and SSH state to the X's session in emission order. The session checks that permission prompts match the visible app and that the requested scope belongs to it.

## Focused checks

```sh
cargo test --locked -p mintley-core
cargo test --locked -p mintley-apps -p mintley-shell
cargo test --locked -p mintley-sdk
cargo test --locked -p mintley --all-features --test panel -- --test-threads=1
cargo clippy --locked -p mintley-shell --all-targets -- -D warnings
cargo test --locked --workspace
python3 -B -m unittest discover -s tests/firmware -p 'test_architecture.py'
```

The [architecture checks](../tests/firmware/test_architecture.py) use Cargo metadata from both manifests, including optional and build dependencies. They run offline after the host dependencies have been fetched. The [firmware build](../firmware/build.sh) also checks the actual Xtensa dependency graph for each target. Only the standalone X includes the shell.

Set `MINTLEY_FIRMWARE_OUTPUT` to qualify firmware in its own directory. The build writes the emulator and standalone artifacts under its `esp32s3/` and `trmnl-x/` subdirectories. Keep the same setting when running the emulator and SDK tests so they read those images. Cargo caches stay under `target`. The physical updater reads and verifies the image in `target/trmnl-x`.

```sh
export MINTLEY_FIRMWARE_OUTPUT=target/radio-qualification
bash firmware/build.sh
bash firmware/build.sh --board
bash tests/firmware/smoke.sh
```

To render a Home preview from PowerShell, run `$env:MINTLEY_CAPTURE_HOME='1'; cargo test -p mintley --test panel --locked -- --test-threads=1`. The test writes `target/home-screen.png` using fixture data. It does not show real hardware output. The tests under `tests/firmware/` need a separately built ESP emulator image and their documented dependencies; host tests alone do not verify WAMR, radio, sleep, storage failure or board behavior.

Run the desktop with `cargo run -p mintley-simulator --locked`. See the [README](../README.md) for emulator prerequisites and the [hardware guide](hardware.md) before touching a physical device. Normal simulator data lives under `.mintley`; tests use their own paths under `target`.

## Emulator checks

After building the ESP image, run `cargo test -p mintley-simulator --locked clock_in_firmware -- --ignored` to test Apps → Clock → Apps and protected removal through the desktop transport. It boots a fresh emulator with temporary storage and skips account provisioning.

Run `bash tests/firmware/smoke.sh` in Linux or WSL after building the emulator image. It boots Mintley twice and checks gesture dispatch, sleep, and flash persistence.

Run `bash tests/firmware/check-sdk.sh` for the six [SDK emulator suites](sdk.md#emulator-checks). Build the Wasm examples and Linux signer first and make Bumble available to Python. The checks use temporary flash and simulated devices.

Run `python3 tests/firmware/smoke-apps.py` for Wasm app persistence and fault isolation. Pass `--ssh` to check the firmware SSH server, SFTP, and a test-only Wasm guest downloaded from a loopback package server.

With Bumble 0.0.236 available to Python, run `python3 tests/firmware/smoke-radio.py` in Linux or WSL. It checks virtual Wi-Fi and standard Bluetooth LE Numeric Comparison with a simulated phone, including matching six-digit codes, refusal, timeout, reconnecting after a restart, forgetting a bond, and the advertised device name. See [Bluetooth LE pairing on the X](hardware.md#pairing-over-bluetooth-le). Run `python3 tests/firmware/smoke-settings.py` to verify scanning, connecting, and disconnecting as a Wi-Fi station and BLE central. Repeat with `--secure-wifi` for US password entry or `--swedish-wifi` for UTF-8 password entry and layout persistence across restart. Each run also checks guest memory and storage, failed joins, automatic reconnection, Wi-Fi power and Forget across four boots. `python3 tests/firmware/smoke-apps.py --trmnl` checks local and custom playlists, offline pairing and persisted app settings using a local test server.

Run `python3 tests/firmware/smoke-console.py` in the same Bumble environment to test an interactive SSH terminal, command history, Tab completion, Wi-Fi signal reporting and scanning, protection against cutting the SSH connection, and Bluetooth power and connection commands with a virtual sensor. This uses a temporary flash image and a local test key.

## Rust and upstream bindings

The entry point in `src/firmware/src/main.rs` links ESP-IDF and starts Mintley's OS. The build downloads wolfSSH, wolfCrypt, BreezyBox, and WAMR by pinned commit, verifies the archive checksums, and compiles the upstream sources from the ignored `target/esp-tools` cache. Build settings, pins, and binding inputs live in `firmware/dependencies`.

`esp-idf-sys` runs bindgen during the Xtensa build. Wi-Fi and NimBLE use its existing ESP-IDF bindings. The other libraries register their directories and public headers explicitly through `extra_components` generated by `firmware/build.sh`. Bindgen generates target-specific Rust declarations for the libraries, and the Rust modules handle resource ownership, callbacks, and errors at that boundary. Use `bash firmware/build.sh` to fetch the pinned sources, generate bindings, and build the image together. [ESP-IDF build options](https://github.com/esp-rs/esp-idf-sys/blob/master/BUILD-OPTIONS.md#extra-components) · [Bindgen guide](https://rust-lang.github.io/rust-bindgen/introduction.html)

- `firmware/dependencies/wamr` uses WAMR's upstream ESP-IDF recipe and configures the interpreter and bounded allocator.
- `firmware/dependencies/breezybox` selects BreezyBox's parser and file commands. It uses the upstream headers and scopes filesystem symbol remapping to those sources. The shell session and filesystem callbacks live in Rust.
- `firmware/dependencies/wolfssh` selects the wolfSSH and wolfCrypt sources and settings used for the device's SSH and SFTP service.

## Native Clock

[`mintley-clock`](../src/apps/clock/src/lib.rs) registers a native app that owns its controls and view. The registered app and [Session's timing and persistence adapter](../src/os/session/clock.rs) share one Clock state. The adapter supplies the local day and minute, UTC milliseconds, and elapsed time. The shell displays due alerts and the platform schedules wake and stores the state. The [Slint surface](../src/ui/clock.slint) handles layout. Clock's only dependency is `mintley-api` with the `native` feature.

- **Settings → Time format** changes wall-clock presentation only. The X stores `clock_12h` separately from alarm state. The native simulator uses `.clock-12h` and the emulator acknowledges `~time-format 12` or `~time-format 24` with `MINTLEY TIME_FORMAT` and the saved value. Missing preferences default to 24 hours.
- Local alarms use calendar days. A stored last-fired day suppresses duplicate alerts when an hour repeats. A forward jump over a scheduled minute by up to an hour catches the alarm on the next sample. The next wake is capped at the hour boundary for time zone changes even on a fullscreen slide. Windows native simulation uses the host offset. Other native hosts default to UTC. The emulated firmware supplies the local minute in ESP mode.
- Live countdowns, snoozes and the stopwatch use elapsed time. The X combines the earliest Clock deadline with Focus Timer and scheduled work before light sleep. Clock never acquires a wake lock. One-second readings update only on a visible timer or stopwatch while the host is polling. Standby does not wake every second.
- A versioned record carries three daily alarms, the first visible world city, a paused duration, synchronized deadlines and pending alerts. Writes follow edits, synchronization or completion. The board uses the `clock_state` preference. The desktop uses a sibling `.alarms` file or the emulator's `~alarms` command. Unset UTC never expires a restored timer. A timer started before synchronization runs for this boot until a UTC anchor becomes available.
- Daily alarms request a fast clear immediately and five seconds after each displayed alert. The next request joins the sleep deadline. An elapsed-time check coalesces missed intervals without writing the alarm store. Snooze and Dismiss cancel the repeat immediately. Timer completion requests just the first clear.
- Alerts cover the current app, defer during SSH enrollment, and restore an interrupted permission prompt with its fresh-input guard. Completions arriving while another alert is visible wait their turn. Snoozing one cannot dismiss another.
- A previous `clock` startup ID resolves to the system app. A legacy `@clock` Home shortcut becomes a Clock widget unless one already exists. The installer, launcher and shell reserve the ID. Existing package and launcher files stay in place.

Run `cargo test --locked -p mintley-clock`, `cargo test --locked -p mintley-shell clock` and `cargo test --locked --test retained`. Set `MINTLEY_CAPTURE_CLOCK=1` for native-resolution PNGs in `target/`. The disposable firmware test `tests/firmware/home.py` checks record persistence and rejects malformed edits.
