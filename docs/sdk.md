# Mintley app SDK

The SDK targets `wasm32-unknown-unknown`. The host calls `mintley_main() -> i32` in bounded turns. A normal result completes the app; `mintley_sdk::PENDING` reserves `i32::MIN` for a waiting request. An app has one outstanding request at a time. The host copies request and response bytes, and never keeps pointers into guest memory. Requests and responses are limited to 256 bytes. Cancellation, denial, unsupported services and capacity exhaustion are explicit results.

Mintley delivers a page or completion to the launch that produced it. If you reopen the same installed version while a request is still pending, the host can resume that request and restore its last page before showing a renewed permission prompt or reporting the result. Standby pauses the guest, and the host checks its request deadline when it becomes visible again. Replacing the installed version closes the old launch.

For an event-driven app, call `submit(permission, payload)`, retain its `RequestId` in guest state, return `PENDING`, and call `poll(id)` on a later turn. `None` means still pending. A response consumes the request; `cancel(id)` releases an outstanding request. See [events.rs](../src/sdk/examples/events.rs).

For async code, `request_async(permission, payload).await` and the named functions `internet`, `local_network`, `notifications`, `shared_storage`, `bluetooth`, `device_information`, `background_execution`, and `prevent_sleep` provide the same request flow. `async_main!(app)` exports an `async fn app() -> i32`; it retains and pins one future across turns. The future must fit in 2048 bytes with alignment at most 16. The host schedules a new turn when a response arrives. See [async_app.rs](../src/sdk/examples/async_app.rs). These are request/completion turns, not a general app lifecycle event subscription API.

Permission requests are checked against the installed package, resource scope and the user's grants. Declaring a permission does not grant it. Notification requests use raw UTF-8 bytes; internet and local-network requests use a UTF-8 URL; device information uses `id` or `battery`. The OS exposes one selected folder, Bluetooth peer and reading per installation. The user can replace each selection in Settings. A different scope requires a fresh decision. The TRMNL station address is unavailable to guest apps. A request can be denied, cancelled, deferred or rejected for capacity. Do not assume a background request can display a consent prompt. See [background services](background.md).

App fetches currently require a canonical numeric IPv4 URL. Internet fetches use HTTPS and a public address; local-network fetches use private RFC 1918 addresses with HTTP or HTTPS. DNS names, IPv6, loopback and link-local destinations are not supported. Redirects are checked again without switching destination class, and TLS certificates must validate for the numeric address. Responses are limited to 256 bytes. This policy applies to app fetches, not necessarily TRMNL or the installer.

Shared storage selects `documents` or `downloads` in the request payload and offers bounded `list`, `read` and `save` operations. Names are single lowercase ASCII segments; paths and symlinks are rejected. Access is scoped to the selected folder and limited to 16 files, 256 bytes per file and 4096 bytes total. The request size limit also bounds save payloads. Some operations may return `Unsupported`; consult the firmware service contract before depending on an operation.

`show_page`, `toast` and `local_time` remain available for existing apps. Toast publication is subject to notification policy. The host enforces a one-page linear-memory limit and an instruction budget on every turn. A pending app consumes one of the two runtime instance slots until it completes or is cancelled; the host can report capacity exhaustion.

The [ongoing service example](../src/sdk/examples/ongoing.rs) registers services 0 and 1. It requests a 15-second wake hold separately, then a short job asks for its first notification. The permission suite opens a test-only Wasm probe while that job waits, reopens its owner to handle consent and then stops the services.

Build the examples from the repository root.

```sh
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS="-C link-arg=-zstack-size=4096 -C link-arg=--max-memory=65536 -C strip=symbols" \
  cargo build --locked --release -p mintley-sdk --examples --target wasm32-unknown-unknown
node tests/sdk/wasm_reentry.cjs
cargo test --locked -p mintley-sdk
```

The Node check exercises guest re-entry against a test host, including running another instance while the first waits. It also injects a reply trap in both SDK examples, discards the failed instance and runs the same code again. The ESP/WAMR emulator checks the runtime separately. Signed package creation is described in [packages.md](packages.md).

## Emulator checks

Build the [emulator firmware](../README.md#esp32-s3-emulator) and the Wasm examples above. From Linux or WSL with Bumble available to Python 3.11 or newer, run the following from the repository root.

```sh
cargo build --locked -p mintley-services --features tooling --bin mintley-sign
PYTHONPATH="$PWD/target/esp-tools/bumble-test" bash tests/firmware/check-sdk.sh
```

The [runner](../tests/firmware/check-sdk.sh) exercises Notes, guest recovery, signed updates and permissions, the eight-permission test, a simulated sensor and both programming models. Each uses disposable flash. The runner compares the emulator image and ELF hashes before and after the six suites. To use different build directories, pass the signer executable as the first argument and the directory containing the Wasm examples as the second.

Run `python3 tests/firmware/permissions.py` for the permission test alone. It signs synthetic fixtures using a temporary random key, checks two retained SDK guests, runs a test-only Wasm probe while one waits, and tests both approved and denied notification delivery.

Run `python3 tests/firmware/sdk_equivalence.py` to compare permission handling in the event and async examples. Each uses a separate flash copy. Allow just over two minutes for the real request deadline. Both styles must ignore late replies.

With Bumble on the Python path, run `python3 tests/firmware/permission_matrix.py` to test all eight permissions together. The [test guest](../tests/sdk/permission_matrix.rs) needs the fixture to supply a local port before signing. The fixture installs two copies with distinct IDs and one signer, grants one app access and denies the other. It checks that Internet cannot reach the private test URL and that revoking Prevent sleep releases the approved app’s hold. Use `--signer` and `--examples` for nonstandard build directories.

To check the signed logger behind the native stopwatch, place Bumble in `target/esp-tools/bumble-test` and run `cargo test --locked -p mintley-simulator sensor_behind_native_clock -- --ignored` from the simulator host. This test connects a simulated Bluetooth peer, grants the logger access, checks the stored sample and stops the logger from Settings.

Bluetooth reads use an eight-byte payload: the selected peer's six address bytes in display order, followed by its raw ATT characteristic value handle as a little-endian `u16`. Select and connect the sensor in Settings first. Standby releases the connection. A later read can restore only the peer connected at standby, using its original address and address type. Mintley rechecks the installation and peer grant before restoring it. No read can enable a disabled radio, scan for another device or discover handles. Explicit disconnect, a fresh scan, another selection or reboot clears the saved link. If the peripheral rotates its private address during standby, select it again in Settings. A single ATT read is limited to 256 bytes and five seconds; an unavailable device, disconnect, busy slot, invalid handle, or failed read returns an error. A basic ATT read can return only what fits in the negotiated ATT response; this is not a long-characteristic read. The separate `python3 tests/firmware/sensor.py` smoke test uses Bumble and the ESP emulator. It checks a synthetic peer, peer mismatch, denial, sleep, permission-gated reconnect and explicit disconnect. The [logger](../src/sdk/examples/sensor_logger.rs) saves a sample to Documents behind a test-only Wasm probe. Reopening displays the sample and repeats the same registration. An active schedule keeps its worker and deadline. After a stop or reboot, reopening registers it again. The fixture reconnects the peer after reboot and verifies that a new reading replaces the old one.
