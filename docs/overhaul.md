# Mintley OS overhaul and verification record

Clock now runs as a protected native system app. Hardware observations are grouped by build below. The first three builds still shipped a Wasm Clock.

## Candidate, 13 December 2026

The starting point was a clean checkout of `0078288`. The candidate is the working tree identified below by release image hashes. The host uses Rust 1.100.1, the ESP toolchain uses Xtensa Rust 1.97.0-nightly (8ea53bcd7) and the project targets Rust 2024. The board and emulator have separate flash layouts. Only the standalone application belongs in the X's factory partition.

| Artifact | Starting bytes | Candidate bytes |
| --- | ---: | ---: |
| X application | 3,006,560 | 3,459,744 |
| X application gzip | 1,822,376 | 2,047,349 |
| X ELF | 5,776,016 | 7,306,064 |
| Emulator flash | 16,777,216 | 16,777,216 |
| Emulator flash gzip | 1,283,917 | 1,392,732 |
| Emulator ELF | 2,911,416 | 3,195,308 |

The standalone app fills 54.99% of its 6 MiB slot. Its gzip stream expands to exactly the same bytes. The two SHA-256 values are for uncompressed images.

| Image | SHA-256 |
| --- | --- |
| `target/trmnl-x/mintley-app.bin` | `90487f2c4ec1220b903525c7c9ea53ea052f737cdd97641f4f21512e8b6beecc` |
| `target/esp32s3/mintley.bin` | `26ab7425f67d609892148308564c36eb01760992026e4db914a0398c704f783b` |

### Identifying the working tree

The candidate includes uncommitted changes on `0078288613e48f27b78a1ccfac8d109bed3a64e7`. At build time its 333 source, build and test files had combined SHA-256 `a9e9dadd95141adcccaf125d2e932c9c9fb7b2e030aae07c160f5e602bd9d4da`. After extending the simulator and emulator tests, registering a test guest in the SDK manifest and automating the SDK checks, the 338 files have SHA-256 `fa3f195bb984da979ba4928c2f6c2509f03b10303c3febd76300a42de7054f36`. The release images are unchanged.

Run the following in Python 3.9+ from the repository root to compare paths and file contents, including new files and excluding deleted or ignored files. Use LF checkouts. Build outputs, private device data, downloaded toolchains and the verification record itself are outside these paths. Both ESP targets use `--release --locked`. The standalone build adds `--features trmnl-x`.

```python
from hashlib import sha256
from pathlib import Path
from subprocess import check_output

names = check_output(["git", "ls-files", "-z", "--cached", "--others",
                      "--exclude-standard", "--", "Cargo.toml", "Cargo.lock",
                      "src", "firmware", "tests"]).split(b"\0")
digest = sha256()
count = 0
for name in sorted(set(names)):
    path = Path(name.decode("utf-8"))
    if not name or not path.is_file():
        continue
    if path.is_symlink() or not path.resolve().is_relative_to(Path.cwd()):
        raise ValueError("Check source links before hashing")
    digest.update(name + b"\0" + sha256(path.read_bytes()).digest())
    count += 1
print(count, digest.hexdigest())
```

## Implementation map

| Milestone | What to inspect | Evidence and limits |
| --- | --- | --- |
| 0. Baseline | Original simulator, Clock, TRMNL and board | 150 host tests plus the separately run Clock integration. The initial record lacks comparable per-app heap peaks. |
| 1. Boundaries | [Crate map and injection](development.md) | Core depends only on the API. Fake storage tests cover reboot and failed writes. Platform adapters compose the actual services. |
| 2. Guest runtime | [SDK](sdk.md), [host](../src/os/esp/app_runtime/wasm.rs) | One runtime owner, two retained instances, one 64 KiB memory page per instance, 384 KiB pool and 25,000 instructions per turn. Event and async guests share requests and responses. |
| 3. Apps and shell | [Home](../DESIGN.md), [registry](../src/api/native/builtin.rs) | Focus Timer, Clock, TRMNL playback, System Settings and a test fixture use the registry. The shell retains covered apps and owns Wi-Fi handoffs, the TRMNL settings overlay and sensitive confirmations. [Native Clock](development.md#native-clock) owns its controls, time calculations and settings record. Cargo prevents direct core or HAL imports in both app crates. Native code is trusted. |
| 4. Packages | [Signed updates](packages.md) | All transports use the verifier. Alternating slots and staged records have interruption tests. A signature binds later updates to the first installed publisher. |
| 5. Consent | [Prompt and grant policy](../src/os/permissions.rs) | The OS checks app, installation, current instance and prompt token. Only the visible owner receives a prompt. Settings supports replacing a selected resource, revoking access, resetting decisions and stopping services. |
| 6. Resource access | [Network](app-network.md), [storage](shared-storage.md), [Bluetooth](sdk.md) | Internet, local network, notifications, shared storage, Bluetooth and device information are separate. One grant per resource permission can be scoped to a single folder, peer or device reading. App HTTP destinations require numeric IPv4. See [Cloud limits](trmnl.md) for trusted TRMNL URLs. |
| 7. Background work | [Supervisor](background.md), [native service coordination](services.md#register-a-service) | Short, ongoing and scheduled work, with separate background and prevent-sleep grants. The OS merges deadlines and invalidates revoked native wakes. Registrations are in RAM. A driver call already underway may finish after cancellation. |
| 8. Software checks | Tests below | Host, rendered frames, emulator and board builds are checked separately. Synthetic users and isolated flash keep authentication tests independent of the device. |
| 9. Hardware | [X guide](hardware.md) and [panel checks](display-hardware.md) | Qualification remains open. Record each observation against the image actually tested. |

## Repeat the checks

Run host checks in the workspace with the locked dependencies and the [SDK examples](sdk.md) built for Wasm. The Python tests use the esptool environment.

```sh
cargo fmt --all -- --check
cargo fmt --manifest-path src/firmware/Cargo.toml -- --check
cargo test --locked --workspace
cargo test --locked --workspace --all-features
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
cargo check --locked --no-default-features --lib
node tests/sdk/wasm_reentry.cjs
python3 -B -m unittest discover -s tests/firmware -p 'test_*.py'
```

Each host configuration passed 295 tests on this candidate with its own temporary directory. The all-features linker could not open a temporary file with nested temporary paths. A short isolated path under the build directory worked. Additional cache and refresh checks cover write bounds, interrupted publication, RAM-only slides, and the text refresh budget. Both ignored firmware tests ran separately and passed. The first opened the native Clock with an empty guest catalog, checked removal protection, ran a ten-second countdown behind Apps, woke the sleeping emulator, and snoozed back to Apps. The [second](../tests/simulator/sensor_clock.rs) kept Clock’s stopwatch in the foreground during a scheduled Bluetooth read, checked the saved sample after reopening the signed logger and stopped its service through Settings. Both Clippy runs, both formatting checks, the no-default library check, Node re-entry and sensor checks and 16 Python tests passed. The panel test can save example screens with `MINTLEY_CAPTURE_HOME=1` and `MINTLEY_CAPTURE_STORAGE=1`. Its pixel comparisons include moving focus markers and the Settings page counter. The separate [retained test](../tests/ui/retained.rs) covers first slides, text notices and standby in both presentation modes. Set `MINTLEY_CAPTURE_CLOCK=1` to save native Clock, Home and Settings views. The retained test covers a minute rollover, individual countdown updates, one timer expiration clear, the AM/PM editor and repeated daily alarm clears with identical pixels. Panel tests check horizontal and vertical alignment of the labels in the 96-pixel bar.

For the ESP runs, use Linux or WSL with the [project prerequisites](../README.md#esp32-s3-emulator) and Bumble on the Python path. Build the Linux [signer](packages.md) and [SDK examples](sdk.md#emulator-checks) first. If using separate Cargo target directories, pass the signer executable and the examples directory to `check-sdk.sh` in that order. Run the two Clock integrations from the simulator host. The logger integration launches Python through WSL on Windows and uses Bumble from `target/esp-tools/bumble-test`.

```sh
bash firmware/build.sh
cargo test --locked -p mintley-simulator guest_test:: -- --ignored --test-threads=1
bash firmware/build.sh --board
gzip -t target/trmnl-x/mintley-app.bin.gz
bash tests/firmware/smoke.sh
python3 tests/firmware/smoke-apps.py
python3 tests/firmware/smoke-apps.py --trmnl
python3 tests/firmware/smoke-apps.py --ssh
python3 tests/firmware/smoke-radio.py
python3 tests/firmware/smoke-settings.py
python3 tests/firmware/smoke-settings.py --secure-wifi
python3 tests/firmware/smoke-settings.py --swedish-wifi
python3 tests/firmware/smoke-console.py
python3 tests/firmware/home.py
bash tests/firmware/check-sdk.sh
python3 tests/firmware/ssh-settings.py
python3 tests/firmware/ssh-settings.py --auth
python3 tests/firmware/ssh-settings.py --offline
```

The [Rust scan tests](../tests/drivers/display/scan.rs) cover all 65,536 pairs of monochrome source bytes, mirrored lane order for all 16 shades, the nine-pass sequence and agreement with the simulator across every pixel in a sample frame. The retained UI test checks four forward moves on Home and two in Apps, followed by a reverse move on each page. It also checks Wi-Fi → Bluetooth LE, compact rows and the keyboard. Only inverted keys schedule a regional clean. The simulator tests cover queued input during the clean and restored grayscale. An additional temporary host harness checked 134,784 rows of a slow clear, a three-pass differential update, a calibrated regional clean and a six-scan marker move using the actual Rust scan loop with a stub LCD transport. It checked the mirrored output for all 16 shades, disjoint DMA offsets, neutral padding, gate steps, completion barriers, power-down on timeout and refusal to reuse a busy buffer. All 144 bytes of the X grayscale matrix from the verified stock source matched both the released ELF and the application image. These checks cover desired drive data. Only the X can establish how much ink remains after a refresh.

Both ESP images built. The ELF and application SHA-256 values embedded in both images were checked against the archived files. The linker emitted the ldproxy invocation as a warning on both targets. The original 16 emulator cases, including the upgrade test, passed again after the shared console helper changed. All four groups verified the base emulator image digest before and after the run. The SDK comparison, eight-permission test and SSH authentication run also passed against the same image. Both offline SSH coordinator tests passed. The Home test also changed the time format, rejected malformed input and checked the saved format across reboots. The historical memory measurements below use the first native Clock emulator image (`108ebe4f630821ba7fad59b1660fd3ddf7f512570fe9d75269aa868a3aa89da9`).

A further [upgrade test](../tests/firmware/clock_upgrade.py) used the earlier `ec6cf4cd…` emulator and disposable state. It created a legacy Clock shortcut, saved Clock as the startup destination, and installed a second app. The new firmware kept the widget, dropped the redundant shortcut, preserved startup, protected the native ID and ran the other app. Booting the old image again found the original guest Clock and ran it. To repeat, pass the previous emulator artifact directory containing `mintley.bin` and `mintley.elf` to the script. The ongoing-service fixture now starts a hold and leaves a notification waiting behind a test-only Wasm probe. After the owner reopens, consent releases the notification. The Bluetooth fixture saved a sample behind the probe and stopped the schedule. Explicit sleep released the live connection to the synthetic sensor. A denied read and a request for a different peer left it disconnected. After reauthorization the read restored the same peer. On a new boot the fixture used the radio controls to connect the sensor, reopened the logger twice, found one registration and read an updated sample.

The six-suite SDK runner passed on 14 December 2026 against `26ab7425…`. Both the merged flash image and ELF matched their starting digests after the run. The separate lifecycle command also passed with the default Wasm examples path and recovered to the same free heap after 12 guest recovery cycles.

The eighteenth emulator image had 243,851 internal bytes and 7,914,788 external bytes free both before and after 12 guest recovery cycles. The low readings were 227,879 and 7,563,532 bytes. With two guests waiting, 242,763 internal bytes remained. The service run reached 220,499 free internal bytes, 16 fewer than the sixteenth image. With TRMNL running, free internal heap went from 150,531 bytes before local playback to 149,871 after local playback, 149,027 after online frames and 147,967 after closing. The lowest free readings were 123,987 internal bytes and 8,303,908 PSRAM bytes. On the repeat run, free heap recovered to the same values after the lifecycle test. TRMNL showed 148,843 free internal bytes after online frames and the same 147,967 after closing. The repeat run’s minimum was 123,863 internal bytes. These measurements include all active services in the emulator.

The tenth emulator image (`9e9532b7…`) ran 12 cancellation and fault recovery cycles. Before and after the loop, free memory was exactly 243,867 bytes internally and 7,914,788 bytes in PSRAM. The lowest free readings during this boot were 227,895 and 7,563,532 bytes respectively. In the permission run, two pending guests left 242,779 internal bytes free. The next guest hit the expected capacity fault and both slots were later reusable. The service boot reached 220,567 free internal bytes. The sample labeled `clock` in the permission script measures a short guest probe alongside an event request. Clock itself now runs in the shell.

That same image reported 150,491 internal bytes free in the empty TRMNL player, 149,831 after local playback, 148,803 after online frames and 147,927 after closing. The lowest free readings were 123,947 internal and 8,303,908 external bytes. This measured the emulated player with a small test image. It excludes the X panel buffers and cannot establish peak RAM consumption on the board.

On the first native Clock emulator image the 12 lifecycle cycles started and ended with exactly 243,867 bytes of free internal heap and 7,914,788 external bytes. The sample used the test-only probe. On the earlier guest-Clock build, under 12 lifecycle stress cycles, the first runtime implementation lost 25,388 internal heap bytes. After replacing per-turn threads with a single WAMR owner and reusable I/O workers, free heap before and after the same test matched at 243,839 internal bytes and 7,914,788 external bytes. The earlier guest Clock and two-pending-app samples in the permission run showed 243,839 and 242,751 internal bytes free respectively. Minimum free internal heap during the service sample was 220,567 bytes.

The earlier TRMNL emulator test used a small bitmap, SSH and a local test server. Free internal heap was 135,931 bytes on the empty player, 135,263 after local playback, 134,247 after two online frames and 133,359 after closing. The lowest free readings since boot were 109,411 internal bytes and 7,546,632 external bytes. These include the other services in that run. They cannot establish the memory cost of TRMNL alone, full-size physical rendering or hardware stack margin. With background access enabled, an overdue check-in ran on wake behind the closed player. With background refresh disabled, a four-second deadline passed without another request.

The separate `ssh-settings.py --auth` check passed against both the first native Clock emulator and the eighteenth image. It rejected a mismatched confirmation, preserved the existing password on cancellation and accepted only the replacement after a successful change. The current isolated coordinator passed both `--offline` checks. `--auth` includes the cancellation test also run with `--cancel` during development. All credentials were synthetic. These covered enrollment, rejection of replay and the previous password, hidden changes, cancellation and credential races. Keep physical password changes separate.

## Hardware observations

The first app-only update on the X used SHA-256 `d5f1c2c2ac4b7e80941e711a18698eedffbc51aa06c4a7bbf03255a45fd9481f`. Readback, three USB sessions, app listing, Clock's restricted shell launch, a Wi-Fi connection and cancelling `passwd` passed. The owner confirmed Home and touch and reported a Settings divider through the page count. This preceded the layout, address and refresh changes.

The second app-only update used the 3,343,120-byte image (`2bc16e673658cc9765536c9f4ef04dd97d3fc7e50f44a89ac39099e619f6325b`). The updater validated the protected backup and partition layout, verified the written application by readback and compared checksums of the regions before and after the entire application slot. Both regions matched their pre-write values. The owner confirmed that TRMNL opened on restart and settings persisted.

- The second USB session timed out on the first attempt after boot. Two subsequent complete runs passed all three sessions each, including one run after fixture cleanup. Both runs also checked the catalog, restricted Clock launch, Wi-Fi link, station IPv4 and cancellation of the password prompt. The device's SSH password was left untouched.
- [The USB fixture test](../tests/firmware/signed-usb.py) installed a signed event app and a signed async app. The owner opened both, chose **While open** and saw both Device pages. The board rejected tampering, a publisher change and a downgrade. The same publisher's version 2 installed and reopened without a second prompt. Cleanup removed the two test apps and verified that the original app catalog was restored.
- The owner confirmed the connected address on Wi-Fi, Device status and TRMNL Device information, a clear Settings page counter, and crisp selection changes without a full flash on each move. These checks cover routine navigation, not long-term ghosting.
- On battery, the owner observed the Home clock advancing, touch responding after both idle periods, Wi-Fi returning and a plausible battery reading. The retained image stays visible. The first touchbar contact can wake the X without navigating. A separate tap moves the selection. This exercises the visible behavior without measuring actual sleep entry or current.
- The owner also confirmed navigation returned to Apps after explicit sleep and wake in Focus Timer. The screen had no sleep indicator. Re-entering TRMNL showed ghosting on the X.

The third build adds an immediate slow clear on player entry and first image, plus a status-bar crescent in standby. A test of the retained buffer found 416,760 mismatched pixels when a text notice replaced a black fullscreen slide. Invalidating the slide background fixed the mismatch. The same test now matches the original notice exactly in both display modes. The emulator image remained byte-identical. Clock, gestures, Home and TRMNL were rerun, along with both host configurations, Clippy, Python and Wasm checks.

The third authorized application write used the 3,347,856-byte image (`b79a4fc28f5f20e344628e6f18448bf1273edd63257141d9729745d712f03cf8`). The updater verified the protected backup, bootloader and partition layout, then verified the application readback and matching checksums on both sides of the slot. The owner confirmed the X was responsive and reopening TRMNL now cleared the previous screen. The moon appeared in standby but left a faint trace after wake.

**Open USB issue.** The shell was silent before the third update. Just after reboot, session one succeeded but session two timed out. Two immediate reruns also timed out. A filtered probe saw delayed shell responses and watchdog messages. A later 14-second observation found no further output. Two complete reruns passed all six reconnects, restricted Clock launches, network address validation and the cancelled password prompts. The cause of the delay has not been isolated. Keep early startup separate from steady-state USB results.

The fourth app-only update installed 3,425,664 bytes (`a466973f9987e32d4eb0e5180452dc1519765e251af6bec3316649ea07a565e6`). The updater verified the backup, bootloader, partitions, application readback and unchanged regions on both sides. The filtered 55-second startup observation saw one ready event at 8.6 seconds and two CPU 0 idle watchdog warnings at 19.7 and 27.6 seconds. The first stack included `f_write`, `ff_wl_write` and `esp_flash_erase_region`. The second was in the flash IPC task. The trace ended before the caller of `write` and does not establish which file was being saved. Three subsequent shell sessions, exactly one protected Clock entry, network address validation and the cancelled password prompt passed.

The owner confirmed the ten-second timer alert worked and the moon cleared on wake. They reported slow live digit updates. The next revision reuses the Clock glyph model and tests how many pixels are redrawn. Home retains the stronger differential erase. The fifth build paused the [TRMNL cache](../src/firmware/src/trmnl/cache.rs) writer between 4 KiB file blocks so flash operations periodically give the idle task and other filesystem clients a turn. Host tests exercise bounded writes, an out-of-space error and interruption while the only good slide is the staging file. The watchdog stays enabled.

The fifth app-only update installed 3,428,464 bytes (`27880751f6c3c6ad7fa070dae56eebc011600b696e9da45bd40a9fb539843f4a`). The backup, bootloader, partition layout, application readback and both outside-slot checks passed. The board reported ready at 7.0 seconds. The 55-second startup observation showed six CPU 0 idle watchdog warnings. The longer backtrace reached TRMNL's `Player::refresh` via `File::write_all`, FAT and wear levelling. The slide cache measured 305 KiB. Splitting writes at 4 KiB boundaries with 20 ms pauses was insufficient on this hardware. Two early USB attempts saw watchdog warnings. After a later 12-second observation without warnings, all three sessions, the native Clock catalog check, station address check and cancelled password prompt passed.

The owner verified that countdown and stopwatch digits kept up and looked clean on the fifth build. Starting the timer could still trigger a delayed full refresh. On its emulator image (`f56381a424d0119f867d9900c4c212cdda32060b5500e577cc276b9fb159f77d`), the permission, sensor and lifecycle cases also passed.

The sixth build adds manual alarm entry, 12/24-hour display, a shared navigation bar and a five-second repeat for visible daily alarms. The timer still flashes once. It limits the complete persistent Cloud record to 8 KiB and splits its writes at the X's 512-byte FAT sector boundaries. Larger Cloud slides stay in RAM through standby and require Wi-Fi again after reboot. The retained-render test exercises twenty menu transitions without scheduling a cleanup. Photos, alerts and large changes keep separate refresh paths.

The sixth authorized app-only update installed 3,440,112 bytes (`a9b4490d1e88f2932c7177c08ab2c9b7e63a4889ae2c8ab618a7aa08cd7cf11f`). The updater matched the protected backup to the connected board, checked the bootloader, verified the Mintley partition layout and application readback, and confirmed that checksums on both sides of the slot stayed the same during the update. After reboot, storage reported ready at 1.2 seconds, touch and display at 1.8 seconds and the application at 5.3 seconds. One 55-second observation recorded zero watchdog warnings. All three USB sessions passed on the first attempt. The shell listed one protected Clock, reported a Wi-Fi link and a usable station IPv4 address, and accepted cancellation of the password prompt without entering a password. Longer operation and different slide downloads still need observation.

The owner reported remnants of the previous screen when leaving Clock for Apps. In the retained test, the original and restored Apps frames matched exactly but the sixth build selected a text partial during preview. The seventh candidate requires an immediate slow clear on scene and layout changes and restricts text partials to 1/24 of the frame. The same test now checks the clear as well as the bytes. Changing Clock tabs, switching Settings pages and dismissing an alert also clean the screen. In this test sequence, timer start, pause and live ticks remained partial. The periodic cleanup limits still apply. The rebuilt emulator flash image matched the sixth image byte for byte. The host simulator uses the updated display policy. Its Clock wake and snooze integration passed again.

The seventh authorized app-only update installed 3,440,768 bytes (`2dbeff23891d2188fe3bc2ebfefd2a6cbbe8d9b8166d9d72ab5bfd421ede8c6f`). The protected backup and device identity, bootloader, partition map and dry run passed before the write. Firmware readback matched and the areas outside the app slot were unchanged at verification. Storage reported ready at 1.2 seconds, touch and display at 1.8 seconds and the application at 5.3 seconds. No watchdog warnings appeared in the 55-second startup observation. Three USB shell sessions passed on the first attempt, as did the protected Clock catalog check, usable Wi-Fi address check and cancellation of the password prompt. No credentials were changed.

The owner confirmed that Clock → Apps and returning Home cleared the old image on the seventh build. Moving focus across Home still left outlines around Apps and Device status after input stopped. The owner also saw remnants of earlier playlist frames. A further physical signed-app run was declined.

The eighth candidate uses the [Rust scan driver](display-hardware.md#refresh-and-power). Both partial and grayscale updates now use separate, padded DMA rows and checked row submissions. Small selection moves get eight differential passes, then one masked cleanup of the vacated white pixels after the last move. Changed slides get an immediate full slow clear and the X grayscale waveform, including during rapid navigation. Unchanged images do not repeat the clear.

The eighth authorized app-only update installed 3,435,648 bytes (`1f3327dce7849f1906d94637ea1b3ff668b0a4bfaa59201e30baa4a9d686cd35`). The updater verified the protected backup, board identity, bootloader and partition layout in the dry run. Application readback matched and the checksums outside the app slot were unchanged at verification. Storage reported ready at 1.2 seconds, touch and display at 1.8 seconds and the application at 5.5 seconds. The 55-second trace showed one ready event and no watchdog warnings. All three USB shell sessions passed along with a single protected Clock entry, a usable Wi-Fi address and cancellation of the password prompt. Credentials were unchanged. The USB checks do not measure ink residue.

The owner confirmed that the eighth build cleared the old TRMNL slide correctly with normal orientation and shading. Home improved considerably but faint outlines remained. The ninth candidate keeps the same playlist behavior. It expands the old outline by one pixel, excludes any current ink, then uses the two-cycle slow clean and the calibrated white endpoint only inside that mask. This takes 43 scans, so it can briefly delay navigation. The emulator image was identical to the eighth build and the separate Clock integration passed again. The simulator tests cover both local pulses, the final neutral pass and queued input.

The ninth authorized app-only update installed 3,436,304 bytes (`28102829b598ac1d59bc45326ad3dc0605d485248803b82a1f97c2b418eafa8f`). The dry run verified the protected backup, board identity, original bootloader and partition layout. Firmware readback matched. Both regions outside the slot matched their pre-write checksums. Storage reported ready at 1.2 seconds, touch and display at 1.8 seconds and the app at 5.4 seconds. The 55-second trace recorded one ready event and zero watchdog warnings. All three USB shell handoffs passed, including the follow-up catalog, protected Clock, usable station IPv4 and password-prompt cancellation checks. Credentials were unchanged.

The owner still saw faint Home outlines after the ninth build’s two local cycles had finished. The stronger localized waveform did not completely solve the physical symptom.

The close-up of Settings showed two hairlines near the old box. The tenth candidate limits dark pulses to the original outline and expands only the final white erase and white endpoint by eight pixels. It clips the margin at all four edges and protects every nonwhite pixel of the current content. The wider mask fits in existing scratch storage. The total scan count remains 43.

The tenth authorized app-only update installed 3,437,216 bytes (`9563e7785067644dd5a004835a6dde388bf0d2ec427b983a0e8f7326f63ac4bf`). The protected backup and identity checks, bootloader comparison, partition validation and dry run passed. Firmware readback matched. Checksums on both sides of the application slot matched before reboot. Storage reported ready at 1.2 seconds, touch at 1.7 seconds, display at 1.8 seconds and the application at 5.4 seconds. The 55-second startup observation showed one ready event and zero watchdog warnings. All three USB shell handoffs passed. The system catalog contained one protected Clock, Wi-Fi reported a usable station address and the password prompt was cancelled without changing credentials.

The owner observed a lighter outline in place of the dark ghosting on the tenth build. A six-pixel edge had a 22-pixel final white band. The eleventh build removes this local cleanup and the history bitmap. It sends small selection changes as partial frames and queues a single full slow clear for the end of the navigation burst. This uses the same clear sequence as a changed playlist slide. No maintenance wipe was performed.

The eleventh authorized application update installed 3,433,984 bytes (`f3edb21164cc14a8cef39bdd8d09680df15773c30278ac9b91784e80a2ace4ae`). The protected backup and board checks, partition and bootloader comparison, dry run and readback passed. Both surrounding regions were unchanged at verification. Startup reached storage at 1.2 seconds, touch and display at 1.8 seconds and the application at 5.7 seconds, with a single ready event and zero watchdog warnings over 55 seconds. Three USB handoffs passed, along with Clock protection, usable IPv4 and password cancellation. The owner confirmed quick moves and a clean screen with no remaining pale or dark borders, then requested that only affected areas flash.

The twelfth candidate keeps the same slow clean and grayscale restoration, confined to the rectangles of the controls the owner left. All phases use the same area. The retained test measured 223,008 pixels for Settings → Device status, 1,394,352 for four Home moves, and 358,456 for two Apps moves. The current focus, untouched widgets and status and navigation bars are excluded in these sequences. Retained keyboard tests check both directions, including inverted labels and adjacent Settings rows.

The twelfth authorized app-only update installed 3,436,048 bytes (`e047c6beb11786fc285d3cdd355cf1274579251bca4c59876f38ad98e846b59c`). The protected backup and board checks, bootloader comparison, partition validation and dry run passed. Firmware readback matched. Both regions outside the slot were unchanged at verification. Startup reached storage at 1.2 seconds, touch and display at 1.8 seconds and the application at 5.5 seconds. The 55-second trace contained one ready event and zero watchdog warnings. All three USB handoffs passed, with one protected Clock, usable station IPv4 and password cancellation. The owner confirmed that moving from Settings to Device status flashed only the old Settings tile. A visible outline remained. The regional test passed for coverage and failed for visual cleanup.

The owner's photo also showed the former Wi-Fi outline above the selected Bluetooth LE row. The thirteenth build replaces moving borders with solid markers on Home, Apps and Settings lists. An isolated marker move takes eight differential passes and a neutral scan, without a delayed 43-scan cleanup. The retained test measured 3,840 changed pixels for Home and for Wi-Fi → Bluetooth LE and 2,048 on Apps. The renderer painted 15,616, 13,728 and 9,312 pixels respectively. The Wi-Fi keyboard keeps its local grayscale cleanup. Page changes, app changes and changed playlist images still get full clears.

The thirteenth authorized app-only update installed 3,436,912 bytes (`0c9046e1ef19121e4bb90dee098bc0dc7e23015f2fbbf5e1b0b84384d4d79b08`). The protected backup and identity checks, bootloader comparison, partition validation and dry run passed. Firmware readback matched and both regions outside the slot were unchanged at verification. Startup reached storage at 1.2 seconds, touch at 1.7 seconds, display at 1.8 seconds and the application at 5.5 seconds. The 55-second observation had one ready event and zero watchdog warnings. Three USB handoffs passed, including the app catalog, one protected Clock, usable station IPv4 and password cancellation without changing credentials.

Six service tests initially failed in temporary storage during verification of the thirteenth build. Isolating the two configurations passed both suites. All 47 service tests then passed again in each configuration using normal temporary storage.

The owner still saw a faint mark after moving focus on the thirteenth build. Small updates avoid the large rectangle and idle flash, but a white software pixel does not guarantee that the matching part of the panel is free of residual ink. The eleventh build's full idle clear is the only approach so far that the owner confirmed removed both dark and pale traces.

The fourteenth build follows the [official X menu technique](display-hardware.md#refresh-and-power). A small two-tone arrow moves with three differential scans and one neutral scan. The Wi-Fi → Bluetooth LE test checks the actual mirrored drive bytes for the old and new arrows, with every other pixel neutral. The retained UI test measured 840 changed pixels for that move, each Home move and each native Apps move. The software renderer painted 11,580, 14,720 and 10,120 pixels respectively. The 128-move policy test leaves the periodic widget count available for live readings. No electrical parameters or dependencies changed.

The fourteenth authorized app-only update installed 3,441,152 bytes (`c08d147093bc70890d99d290a41c611bf92b7e3e0a9f9f4aaced14f8f7529f9d`). The protected backup and board checks, bootloader comparison, partition validation and dry run passed. Firmware readback matched and both regions outside the slot were unchanged at verification. Startup reached storage at 1.2 seconds, touch and display at 1.8 seconds and the application at 5.6 seconds. The 55-second trace had one ready event and zero watchdog warnings. All three USB sessions passed, including the system catalog, one listed native Clock, usable Wi-Fi station IPv4 and password cancellation without entering credentials. Removal protection was checked in the emulator.

The owner reported that the three-pass arrow looked better than the bar but still left a faint gray arrow, darker than the background. The board passed installation, startup and USB verification. The local-only approach has not met the zero-residue goal on this panel. The previous whole-panel idle clean is the verified alternative when an even white background takes priority over avoiding a flash.

The fifteenth candidate uses three mixed scans, two additional white-only scans over the old arrow and one neutral scan. The [USB diagnostic](display-hardware.md#refresh-and-power) can compare three through eight white passes without another firmware write. The integration test checks the actual mirrored drive rows on Wi-Fi → Bluetooth LE. A temporary Rust probe with a stub radio checked that an unavailable local BLE address still permits shutdown. It checked the automatic standby guard for active, expired, hidden and permission-waiting foreground requests. The recovery test exercises the real app catalog, damaged signed packages, a failed uninstall, retry and fresh identity using a temporary host filesystem. Storage tests now exclusively create a new directory and clean it up after each case, even if a process ID is reused.

The fifteenth candidate was archived without a device write. Its source digest was `cae0dd124cc406182a7442afef69234afd72e6617e96e6e60b4df2b9a68d6ec4` across 322 files. The X app (`77b6e2850e275c55ea1f35a4e84e27dc51facac5f229dd565d5ba00646c9aed9`) and emulator (`5b5e487268c0964b3653dea0361d1ff431165329d3c5ced1ba38132763a5542a`) are in `target/verified-77b6e285`.

The sixteenth candidate in `target/verified-eecc453c` retains the five-pass erase and preserves the selected count through a failed transfer. Its [native contracts](../src/api/native/mod.rs) let both app crates build without core or HAL dependencies. [Slide persistence](../src/firmware/src/trmnl/cache.rs) now runs in the firmware adapter. A [single destination policy](../src/services/network.rs) classifies numeric targets for guest apps and the TRMNL worker. Both Xtensa builds checked their dependency graphs. The standalone image is 224 bytes smaller than the fifteenth build.

The fifteenth authorized app-slot write installed the sixteenth candidate, 3,444,304 bytes (`eecc453cdab28359e181f97b4b71d8e0b200392120347573eaab9a4222f7b7da`). The protected backup and board identity matched. Bootloader, partition checks and dry run passed. Firmware readback matched and checksums outside the app slot were unchanged at verification. Startup reached storage at 1.2 seconds, touch and display at 1.8 seconds and the application at 5.8 seconds. The 55-second trace included one ready event and zero watchdog warnings. All three USB sessions passed. The device listed one native Clock, connected to Wi-Fi with a station IPv4 address and cancelled the password prompt without credential input. The USB console confirmed five white passes.

The sixteenth image used source digest `5e5425a8779e58f10468d3367c836ce997ec9967eac60131cb374ea5133de928` across 332 files and emulator digest `4aba32e8b77262cc7cde0b7e5a8f46b23530537796102f5a5d56d4e8ed69d561`. Visual verification of the five-pass arrow and reconnection after physical standby remain open.

### Seventeenth candidate

The standalone app in `target/verified-5e674a60` grew by 15,328 bytes. It keeps the same display code as the installed sixteenth image. [Settings](../src/os/session/access.rs) now offers a folder, a scanned Bluetooth peer or a device reading. It stages the selection until the user chooses the access level. The host checks both the installation and the reviewed grants before applying a change. The [store test](../tests/firmware/app-store-rig.rs) checks that a queued effect from an earlier version cannot run after a signed update.

The [guest permission suite](../tests/firmware/permissions.py) covered temporary and persistent wake holds, hiding a pending prompt, rejecting a stale answer, replacing a reading and refusing the private TRMNL scope. The [TRMNL emulator test](../tests/firmware/smoke-apps.py) exercised independent Internet and Device information prompts, dismissal on hiding, denial, reset, foreground-only address access and persistence across a restart. It used the emulator's synthetic identity and an offline pairing attempt. No live Cloud pairing was tested. Only a matching positive answer can retry the operation waiting on a prompt. The worker keeps that decision independently of the bounded command queue.

The seventeenth candidate was held back after review identified a stale retry when a queued command changed the target account or playlist source. No installation of that image took place. Its 333 files had digest `6941d5c9ba1d32211c164d2a49bca8795289706bb8ec66f7c39cc4c68b1c045e`, with X app `5e674a60c3cbd6321a91aec357de9f8b5b1ace44136abcac169cf1ddd8e3099c` and emulator `9482b49b3da8efeff34620d5087d41d38c9e78285468af4f1f72ee8d87810bc3`.

### Eighteenth candidate

The archived standalone app in `target/verified-90487f2c` grew by 112 bytes. It retains the five-pass arrow and the permission changes from the previous candidate. Changing the TRMNL account, device token, source or custom server now clears deferred actions and invalidates outstanding consent. In the emulator, a switch to local playback cancelled an open Cloud request. The late answer was ignored and a new pairing attempt requested Internet again. This test ran offline. It did not send a device address to a live endpoint.

The [SDK comparison](../tests/firmware/sdk_equivalence.py) checked event and async guests on separate disposable copies of the emulator flash. In each run another guest trapped while the first waited for permission. The returning app rejected its old token and published exactly one Device page on fresh approval. Denial, Back, revoked and stale answers and a real two-minute timeout produced no page. A late approval after timeout left the permission undecided. The [Node test](../tests/sdk/wasm_reentry.cjs) injected a trap when the host delivered the reply. Each SDK guest submitted exactly one request, published no page on that fault and completed normally in a fresh instance.

The [permission matrix](../tests/firmware/permission_matrix.py) signed identical Wasm with one publisher under two app IDs. Both had to request all eight permissions. Only the approved app reached the local HTTP server, posted a notification, accessed its selected resources and held off sleep. Revoking Prevent sleep released that hold. The Internet operation deliberately targeted the same private address and was denied even with a grant. A [host test](../tests/services/network.rs) covers a successful public response through an injected transport. The matrix made no public HTTPS request.

The owner approved an app-slot write of `90487f2c` on 14 December 2026 after the SDK checks passed. The dry run checked the X against its protected recovery backup and verified the original bootloader and installed partition table. The updater wrote 3,459,744 bytes, verified application readback, and matched the pre-write checksums of the regions on both sides of the slot, including settings and the filesystem. During the 55-second startup observation, storage reported ready at 1.2 seconds, touch at 1.8 seconds and the application at 5.6 seconds after serial observation began. There was one ready event, with zero watchdog warnings or panics observed.

All three post-write USB shell handoffs passed, including input, working directory, history and clean exit. The system catalog contained one native Clock and the TRMNL app. The X connected to Wi-Fi and reported a valid station IPv4 without logging it. The password prompt cancelled without input. The e-paper diagnostic confirmed five white erase passes. The owner reported that the old focus arrow was almost invisible after moving selection, with a faint trace still visible.

On battery, the owner confirmed that the Home clock advanced, the standby moon appeared and touch cleared it. The second idle and wake also worked, and Wi-Fi returned in Device status. These observations cover visible behavior through two idle cycles. Time spent in light sleep and current draw were unmeasured.

After the battery check, the owner compared the erase count on a freshly opened Settings page. After moving from Wi-Fi to Bluetooth LE, six passes gave a cleaner result than five, with a barely visible outline. Seven passes improved it further, and at eight passes the owner reported that the old arrow was nearly invisible. The running X was left at eight passes, the current limit. The setting lives in RAM and the firmware starts with five passes after reboot. The battery check used five passes.

A read-only USB check found a valid persisted keyboard layout. The check found no matching local playlist image and did not verify an existing user file.

The owner reported no separate band test setup, physical Bluetooth LE test sensor or power meter. A valid IPv4 address does not establish which Wi-Fi band was used. Tests with the simulated sensor do not verify a physical peripheral or revocation on the X.

Open checks include a cold boot from battery, opening retained files and verifying restored settings, both Wi-Fi bands, a physical Bluetooth peripheral and revocation, grayscale and extended ghosting, current-build permission prompts and signed SDK fixtures, grouped timer wakes, active service holds and revocation, and manual sleep. Current draw and production battery life remain unmeasured. The owner previously requested skipping the extra signed-fixture device test.

### Nineteenth candidate

The X build `439eedc3` makes eight white erase passes the default for the old focus arrow. Repeating small clock and widget updates no longer schedules a whole-panel clean. Clock changes confined to the status strip get a partial refresh even when a separate edit still needs cleanup. The Device status meters clear vacated fill to the white interior of a fixed outline.

Both host configurations passed 296 tests with strict Clippy. The retained renderer test checks a minute rollover in Settings and tests the drive lanes when a Device status meter shrinks twice and reaches zero. The driver tests also check 120 consecutive live updates and confirm that new slides still get a full erase. Both ESP targets built and passed their dependency graph checks. The archived 3,459,824-byte X app has SHA-256 `439eedc39d58253ce76f43d6d6be2973ee1135b01606614d3df81b319757eade`. The emulator image and ELF are byte-identical to the eighteenth candidate, including the image used for the six-suite SDK run. The 338 source, build and test files have combined SHA-256 `ab64da91a3cc234fde4bac4a6b55c3b62d8c573fb0ced7cccb37d8b29018662c`.

The emulator boot, gestures, sleep and persistence suite passed again. The Home suite verified startup selection and restored settings. The two native Clock integrations passed when launched with WSL access, including the signed Bluetooth logger running behind the stopwatch.

The owner separately approved writing `439eedc3` on 14 December 2026. The dry run verified the protected backup, original bootloader and partition layout. The application readback matched and the regions outside the app slot matched before reboot. In the 55-second startup observation, storage reported ready at 1.2 seconds, touch at 1.8 seconds and the application at 5.6 seconds. One ready event and zero watchdog warnings or panics were observed. All three USB shell handoffs, the system app catalog, Wi-Fi station IPv4 and password prompt cancellation passed. The persisted keyboard layout was readable after the reboot.

The owner confirmed that a minute change on Device status updated only the status-bar time, with no full-panel flash. Physical observation of shrinking meters on this build is pending.

A read-only USB diagnostic confirmed the native Clock launcher refused guest-style shell execution. The TRMNL worker reported a current Cloud slide and an updated result without requesting another slide. The owner reported `ESP_FAIL` when starting a Bluetooth scan. A USB scan reproduced it, with ESP-IDF reporting HCI and host initialization failures before discovery. The failure was recorded with Wi-Fi active.

### Twentieth candidate

The X build `17217f1b` places the NimBLE host's eligible allocations in PSRAM to relieve internal RAM pressure. The controller and allocations that require internal RAM keep their ESP-IDF defaults. The firmware now reports the largest available internal and PSRAM blocks if host initialization fails. The board build's generated ESP-IDF configuration was checked for the external allocation mode.

The standalone app is 3,460,032 bytes and has SHA-256 `17217f1b2d01215b1bab82a324adaebb8475575bf40af0f3440df8fb89782b73`. The emulator image has SHA-256 `cd265022c5035cb37c69653dd784414516ac8ec9f9e56b9feb5a0a00d498211d` and keeps the emulator's previous NimBLE memory configuration. Both releases passed the embedded digest and gzip checks. The 338 source, build and test files have combined SHA-256 `47ec0e563a816078bd4b96c44b93aacfbff311bc03f06408b3335a3a819acb46`. All 18 Python tests passed, including validation of the opt-in USB scan check without real hardware.

The emulator radio, Settings, signed sensor and six SDK suites passed. After separate approval, the updater verified the backup and installed the X image with matching readback and matching checksums outside the app slot. The X reached ready at 5.7 seconds with no watchdog or panic marker in 55 seconds. Three USB shell sessions and the Wi-Fi station check passed. The first Bluetooth scan found 11 nearby devices. Two later scans found 12 and eight, with Wi-Fi still connected afterward. The owner confirmed results appeared on the X and reported missing friendly names and repeated flashes while the list loaded. Physical sensor pairing, access and revocation remain open.

### Twenty-first candidate

The X build `3f2e5053` adds a saved hostname. The X defaults to **TRMNL X Mintley** in Bluetooth and **trmnl-x-mintley** in Wi-Fi DHCP. The Bluetooth page has a **Make discoverable** action. Scan responses can supply a readable name, and the scan publishes one result per device after discovery completes. Both wireless lists page as the cursor crosses the edge. Broadcast-only results can receive focus without initiating a connection.

Both host configurations passed 309 tests and strict Clippy. All 18 Python tests passed. Both Xtensa builds verified their dependency graphs. The archived 3,468,032-byte X app has SHA-256 `3f2e50532ce18fad5100fc3b51fb4ebaa3c788922548bb563c242acbc8929086`. The emulator image has SHA-256 `fe0da93ece883d736b0b265402199833d592a989291c0204514addec574cce30`. Both archives passed gzip and embedded image and ELF digest checks. The 341 source, build and test files have combined SHA-256 `a9a7f06640d8dfea754d0c93ae5850955084c16d7b2a16a8cf3fa42a0efe898e`.

The emulator verified a custom hostname across restarts and rejected an invalid value. A simulated phone connected over BLE, read the standard Device Name, observed a rename without losing the connection, and then found the new advertisement. A synthetic peripheral exposed a short name in its advertisement and the full name in its scan response. Settings received one connectable entry with the full name. The signed sensor test and the six-suite SDK run passed. The run matched the image and ELF digests before and after the checks. The lifecycle test recovered to 243,643 free internal bytes and 7,914,788 free PSRAM bytes after repeated faults and cancellation.

After separate approval, the updater matched the protected backup, verified the bootloader and partition layout, installed the board image and checked readback. The regions outside the app slot matched before reboot. The X reached ready at 5.6 seconds with no watchdog or panic marker in 55 seconds. The initial USB shell handoff timed out. A fresh handshake passed with 10 scan results, two advertised names and Wi-Fi connected before and after the scan. The next three-session run passed all USB handoff, catalog, station IPv4 and password-cancellation checks.

The remaining emulator checks on the same image passed for boot, the app launcher, TRMNL, native Clock migration, WPA2, Swedish keyboard input, the console, SSH key login and SFTP, SSH Settings, and offline SSH handling. Both native Clock integrations passed, including the signed simulated sensor running while the stopwatch was visible.

The isolated SSH password check also passed on this image. It verified one-time setup, replay rejection, mismatched confirmation, replacing a password, rejecting the old password and cancelling setup from both ends. The emulator image and ELF matched their starting digests after the run.

The owner confirmed readable scan names and cursor paging through a page boundary. A phone BLE scanner showed the physical X as **TRMNL X Mintley**. The phone's system Bluetooth pairing menu did not list it. The router's DHCP table has not been checked.

### Standard Bluetooth pairing candidate

Incoming Bluetooth LE connections now start in an explicit pairing window. The standard Secure Connections Numeric Comparison prompt requires a fresh input on the X. The radio checks the authenticated link and both saved bond records, closes a rejected or expired attempt, and keeps incoming phone sessions separate from the outward sensor connection used by the SDK. Settings offers Disconnect and a confirmation for forgetting saved pairings.

This candidate also routes native app commands through their injected handlers on the X and desktop. Native apps close back to their launch screen. The C5 relay now supports explicitly approved private HTTP requests and preserves the original authority and port. Its HTTPS path retains certificate and server-name checks.

Both host configurations passed 315 tests and strict Clippy. All 18 Python unit tests, formatting and the no-default library check passed. The emulator passed boot, gesture, sleep and restart checks, plus all six SDK suites. These runs used emulator image `0b6af0294c0d00e053f8d559dbd774d3ab6309fb8790826e5740204f17a74cd1`. The SDK runs covered signed sensor access, scheduled logging, sensor reconnection, all eight permission grants and event and async guest timeouts.

The live radio test used the same emulator image and matched its image and ELF digests before and after the run. A virtual phone confirmed that the X is hidden outside a pairing window, an unanswered connection times out and disconnects, a declined request ends the link, and an earlier confirmation cannot approve a new request. Both Bluetooth stacks produced the same six digits, completed authenticated encryption after approval, and reconnected using the saved bond without a second prompt. The phone also read the updated Device Name and found the new advertised name. Phone pairing and bond persistence across a physical reboot remain to be verified on the X.

The final emulator image has SHA-256 `77c026ede5f24fbb0be2e94abeca3150f3d7a2d752266bbff0baa8dfa3d671f8`. Boot, the live pairing smoke test, and the signed sensor comparison each passed on this image after restricting a board-only helper to the X build.

The final image also passed the full app, TRMNL, SSH key, Home, Settings, WPA2, Swedish input, console and six-suite SDK checks. The isolated SSH password setup, replay, replacement and cancellation tests passed. Both native Clock integrations passed, including signing and running a sensor logger behind the stopwatch. Image and ELF checksums matched before and after the runs.

The Bluetooth restart test reused the saved virtual flash with a fresh emulator and controller. The simulated phone restored authenticated encryption from its saved bond without a second comparison. After forgetting pairings on the emulator, the same phone received the Bluetooth key-missing response while still holding its old bond. A fresh comparison and explicit confirmation restored access. The test shuts down its TCP listener between runs so it can reliably attach the fresh controller.

The 3,485,744-byte standalone X image has SHA-256 `4061687cbde91035f2ad5404291c7cf6469bc790e1346da57352c8255d5a3dfa`. Image checksum, embedded ELF digest, gzip round trip and slot-size checks passed. The generated board configuration enables persistent Bluetooth bonds and keeps the NimBLE host's eligible allocations in PSRAM. The 343 source, build and test files have combined SHA-256 `b4b60f2b2090185f4adf4426c791a754bbbf5b87a2249d120ede23682f577099`. The installed image on the physical X is `3f2e5053`.

A rerun of the Bluetooth radio smoke test passed on both the archived pairing emulator (`77c026ed`) and the typed-event emulator (`5644158a`). Seven focused Settings and shell tests passed. These checks cover six-digit comparison and authenticated bond recovery. Discovery in a phone's system Bluetooth list and pairing on physical phones still need verification.

### TRMNL command dispatch

The current source passes typed player commands from TRMNL’s native presentation through the shell to the X's player. Opening Settings from playback pauses the player and reads its preferences in one worker command. The simulator and USB console keep their existing command text. Both host configurations passed 316 tests, strict Clippy and formatting passed, and both Xtensa versions compiled. These source changes follow the archived Bluetooth pairing image.

An isolated emulator image made from the new Xtensa build had SHA-256 `dc63bcbd96df859839670c4b8a6dbf665dc4144e8bf0186eb37a50d5e7323598`. The TRMNL regression passed for local files, a changed image at the same URL, scheduled holds, background refresh after wake and persisted display settings.

### Typed TRMNL results

The X now receives typed TRMNL state, settings, device information and decoded slides through a queue owned by the player. A replacement frame takes its place in emission order, and the queue retains at most one frame. The simulator validates and assembles serial image fragments before passing a decoded frame to the shell. Malformed fragments discard the incomplete frame. The raw USB status diagnostic and emulator protocol remain compatible.

Host tests passed in both configurations with 318 tests per run. Both Clippy runs, the no-default library check, formatting, 18 Python tests and the Node SDK tests passed. A host harness checked that the board queue preserves order when frames are replaced or the queue fills. The desktop integration exercised the local-network prompt and verified pixels from two different images received from the archived pairing firmware.

Both Xtensa targets compiled and passed their dependency graph checks. The 3,475,488-byte X image has SHA-256 `3ab54a39d992655b5be0fe33e04d08b2aa7fea3e2c0e0eb18559812b491edfe7`. The paired emulator image has SHA-256 `671a0ada18910468c1de1ad376993f639f0ef7791998301f1331f8cd2485067a`. The 344 source, build and test files have combined SHA-256 `5f646b67d57593d6e361b869cd33d2f0ddbd6f92bfb5d7f7416dcc5dc8f7b912`. The images are in `target/trmnl-updates.Q1ijyJ70/target`. This was a separate build for testing. The archived pairing image `4061687c` still has its original checksum.

The board verifier accepted the isolated application and partition layout, and the compressed app expanded to the same bytes. Boot, gesture, sleep, Home persistence, Wi-Fi Settings, Swedish keyboard input and console checks passed against the isolated emulator image. The TRMNL playlist regression, desktop two-slide integration and Bluetooth pairing, restart and Forget checks passed on the same image.

All six SDK emulator suites passed on that image, including eight scoped permissions, the background sensor, wake-hold revocation and the event and async guests' real 120-second timeouts. The image and ELF digests matched before and after the checks.

### Typed Settings commands and isolated qualification

The X and USB console now pass typed radio commands to the same dispatcher. The emulator decodes its existing command text first. The dispatcher owns radio power checks, Wi-Fi keyboard operations and pairing attempts. The password-bearing legacy Wi-Fi join command stays inside the firmware adapter.

The build and test scripts can select a separate artifact directory with `MINTLEY_FIRMWARE_OUTPUT`. The Clock migration test covered booting the legacy emulator, upgrading its disposable flash with a selected newer image and rolling back while retaining the original guest. The selected and default image digests matched after the test. Both host configurations passed 320 tests. Clippy, formatting, the no-default library check, Python and Node tests passed.

Both Xtensa targets compiled and passed their dependency graph checks. A build into the relative output path `target/native radio.S9rOBTJu` produced a 3,472,784-byte board application with SHA-256 `9eee9674fa253256a378d2db24f6148a8f8bdb9f22fb3e79b6849970df3e1e72` and an emulator image with SHA-256 `ed08cf8cd404163aaa985cfe0d20258c504b3315a9e5c707c55a931689fbe592`. Gzip, embedded ELF checksums and the board partition check passed. The 344 source, build and test files have combined SHA-256 `e48c965f37ddb73eab7745ba25cbaa38e8ee92e9574eec32af6b8cb5b5bb48c8`. The default image and ELF digests matched before and after the isolated build. The native Clock, signed sensor behind Clock and two-slide TRMNL desktop tests used the isolated emulator image and passed.

The same emulator passed open Wi-Fi, WPA2, UTF-8 password input with the Swedish keyboard, saved network recovery, Bluetooth pairing and Forget, and Settings and console radio controls. Boot, gesture, sleep, Home persistence, the TRMNL playlist regression and Clock migration also passed. Selecting a directory with no emulator image failed at startup. The checks matched the isolated image and ELF digests before and after.

All six SDK emulator suites passed on the isolated image. Those runs covered all eight scoped permissions, background BLE logging, revocation of a wake hold and the real 120-second request timeout in both programming models. The SDK runner verified the selected image and ELF before and after the checks.

### Typed radio reports

The Wi-Fi and Bluetooth drivers and the Wi-Fi keyboard now submit typed reports. The board consumes them in the same bounded queue as application events, then updates Settings and the console snapshot. The emulator serializes radio reports at the console boundary. Bluetooth scan labels on that wire use the normalized text shown in Settings.

Both host configurations passed 323 tests. A separate host run checked the standalone queue's overflow and ordering across text, numeric comparison and pairing completion events. Both Xtensa builds and dependency graph checks passed. The 3,466,640-byte board application has SHA-256 `76f9616f1e12d24f449b3f357e8a1c8adbfa3b77829be62918897a40a78b9a9e`, and the emulator image has SHA-256 `554e5bacf085bd315354ff91094deafb243e4028ce64a545a44681b05305f80b`. Both images are under `target/radio-reports.Cxg2u6KC`. Gzip, embedded ELF checksums and the board partition check passed. The 344 source, build and test files have combined SHA-256 `569c56852f313d97650ebd95fe1a25c518b2451fe836ca4c9b70ed7320371def`.

The isolated image passed boot, gesture, sleep, Home persistence, TRMNL playlist handling, Bluetooth numeric comparison, saved-bond reconnect and Forget. All three desktop integrations also passed, including the signed Bluetooth sensor running behind Clock. The pairing image `4061687c` still has its original checksum and awaits physical verification.

Settings passed open and WPA2 Wi-Fi, Swedish keyboard input, radio power, scan, saved-network recovery and persisted keyboard layout. Console checks covered SSH link protection, Wi-Fi and Bluetooth commands, and terminal and app operations. The isolated emulator and ELF checksums matched after the runs.

All six SDK emulator suites passed on that image, including eight scoped permissions, background BLE logging, revocation of a wake hold and real 120-second request timeouts in both SDK programming models.

### Typed firmware presentation events

The standalone X now receives app lifecycle reports, pages, toasts, permission prompts and dismissals, access summaries and SSH state as typed events. The firmware queue also carries radio updates, so reports retain their original order. The emulator serializes its reports at the console boundary. The session verifies the requesting app's scope before it presents consent.

Both host configurations passed 324 tests. The standalone queue test checked ordering under overflow, and the session test verified that installed apps cannot use TRMNL's private Cloud scope. Formatting, strict Clippy, the no-default library check, Python and Node tests passed.

Both Xtensa targets compiled and passed their dependency graph checks. The isolated 3,459,248-byte X image has SHA-256 `8c57002c6b637fabfbfcfeed41e8e97cf1abee6e3d97aa1e9e447b0412c195e2`. The emulator image has SHA-256 `5644158a2965b839b28849892ed85d4418d053cad71ee3283c583dd4c326f4cf`. Both are under `target/typed-events.sNX8AsWT`. The 344 source, build and test files had SHA-256 `d1ef99e1e69ec8bda912f9a7bd5ea91b31c2385f0637dc6793a8481a5a362d48` when the build began. The updated host-only SSH harness brought the verification checkout to `f3d82792112efe37dd86fd075afd15a8095ebbe9b58a322976797b1c4efbf518`. The default image checksums matched after the isolated build.

The board verifier accepted the isolated application, embedded ELF digest and partition layout. The isolated emulator passed boot, sleep and restart, Bluetooth pairing and Forget, Home, TRMNL and console checks. All three desktop integrations and all six SDK suites passed, including the eight scoped permissions and both 120-second request timeouts. The image and ELF digests matched before and after the checks.

The SSH host harness passed cancellation during password derivation and stale-change rejection. The same emulator passed the SSH switch and reboot-default checks, one-time setup, replay rejection, mismatched password confirmation, password replacement, rejection of the old password and cancellation from both ends.

### Guest launch ownership

The shell assigns each opening of a Wasm app its own identifier. Pages and guest results update only the matching launch, including after a quick close and reopen of the same app. Settings preserves the launch it covers. A returning app can resume a pending request and restore its last page if the installation still matches. The simulator negotiates tagged reports with current firmware. Archived firmware still works through its original serial commands and reports, which carry no launch identifier.

Both workspace configurations passed 328 host tests. Strict Clippy, formatting, the no-default library check, 18 Python tests, Node SDK tests and the board event queue check passed. All three desktop integrations passed against both the new emulator and archived `77c026ed`. The SDK examples were rebuilt with the documented 64 KiB memory limit after an initial build with default linker settings was rejected by the guest runtime.

Both Xtensa targets compiled and passed their dependency graph checks. The 3,460,896-byte standalone X image has SHA-256 `7d9be20de652b7bdf17571b0dd856f693e189bbb7322a858c725fedfd957bc44`. The emulator image has SHA-256 `ea09bf4336117d8d3edef007722bc28b9d9e7d117aa84398b977e934f0c21fd2`. Both are under `target/guest-launch-1797247801060`. The 344 source, build and test files had SHA-256 `abc00d6614ca822a07cc5eaca4bb5371175cb5d8e42676690bf05d4f8158a732`. The board verifier accepted the standalone app and partition layout. Both application checksums, embedded ELF digests and gzip round trips passed.

Review found that replacing an app under the same ID could leave its last page visible. The runtime now binds the active launch to the installed version, including during minute refreshes, and sends a close event when that version is replaced or invalidated. The X compares its current scene with the runtime after draining reports so a burst of scan results cannot hide an invalidation. Standby keeps the launch covered and pauses its requests. The emulator test resumed Notes after reopening and standby, checked that the page preceded completion and received a tagged close on package replacement.

The follow-up standalone image is 3,461,248 bytes, 55.02% of the application slot, with SHA-256 `33b928b8284321ad513c96a0c2759c97db8f90a14583ffb0cbc168d7cb4e7516`. The emulator image has SHA-256 `e3b3aa32f1d96d5361d65d2d1c025d287adb4947a32e00c5b8fffda8b1c0160e`. Both are in `target/guest-lifecycle-1797248366518`. The combined SHA-256 of the 344 source, build and test files is `d9b518c41374edf3dff7f0b1355249570e9709e68e9964c2f48a80ea2af43a83`. Both ESP builds and their dependency graph checks passed, along with image, partition, embedded ELF digest and gzip verification. The original archived pairing image and its emulator are unchanged.

Both host configurations passed 328 tests again, along with strict Clippy, formatting and the no-default library check. The three desktop integrations passed on the follow-up image. The twelve-cycle guest test started and finished with 242,551 internal bytes and 7,914,788 external bytes free. The earlier typed-event image returned to 242,711 internal bytes and the same external reading using the same fixtures.

All six SDK suites passed on the follow-up emulator, including the eight scoped permissions, the background sensor, wake holds and both real 120-second request timeouts. The image and ELF digests matched before and after the SDK checks. Boot, gesture, wake and restart, Home and settings persistence, TRMNL playback, Bluetooth pairing and Forget, and the console regression suite passed. The Wi-Fi Settings tests passed with open, WPA2 and Swedish password input. SSH key authentication, shell, SFTP and host key persistence passed, and the Wasm time probe refreshed at a minute boundary. The X still needs separate flash authorization and physical verification for this image.

The earlier `ea09bf43` emulator also passed the synthetic one-time SSH setup, replay, password replacement and cancellation checks. The host SSH harness passed cancellation during derivation and stale-change rejection.

### Focus Timer in the native registry

The Focus timer owns its countdown, controls, storage contract and presentation in `mintley-apps`. The shell registers it under the protected `focus` app ID. The app screen and optional Home widget read the same typed snapshot, and the compositor uses its timer surface. The product adapter supplies time and injected storage, handles standby and controls when to publish a new frame. The emulator serial codec is part of the product integration. Portable runtime events and the touch recognizer stay in the core.

Both host configurations passed 330 tests, strict Clippy, formatting and the headless library check. The relocated wire tests cover every gesture code and the existing Focus frame format. The three desktop integrations passed with both the new emulator and archived `77c026ed`. The Focus portion started a countdown, entered standby, woke with a right tap, paused with a separate gesture, and returned to the original Apps selection.

Both Xtensa targets compiled and passed their dependency graph checks. The 3,462,208-byte standalone X image has SHA-256 `9c1466a4ffe2d4569303fec5fffca350b52d25c0a353bc53a5987f427460d2d6`. The emulator image has SHA-256 `fd96f3d20b126a046d989b1df3cff7382e4bc2ade30550f8e976a5440525e5d4`. Both are under `target/native-focus-1797249482662`. Image, partition, embedded ELF digest and gzip verification passed. The verification checkout contains 346 source, build and test files with combined SHA-256 `7d4e230f9d7f220b4c33a3535be88ac6201f22db9f06ad0f8d1d4ae29bac5dca`.

The upgrade test wrote a paused Focus snapshot with the pre-native Clock emulator `ec6cf4cd`. The new image and rollback both restored that snapshot. The new image also kept the startup preference and normalized the legacy Clock shortcut in the saved Home layout. The boot, gesture, standby, Home, TRMNL and Bluetooth pairing checks also passed on disposable emulator flash.

All six SDK emulator suites passed on this image, including both real 120-second request timeouts. Twelve guest recovery cycles returned to the starting heap readings of 242,551 internal bytes and 7,914,788 external bytes. The SDK runner verified the image and ELF digests before and after the checks. The console, open Wi-Fi, WPA2, Swedish keyboard, SSH key authentication and SFTP checks passed. The SSH-installed Wasm time probe also refreshed at the minute boundary. Physical verification still requires separate flash authorization for this candidate.

### Clock in the native registry

Clock now supplies its foreground view, navigation and tool-level Back behavior through the native registry. The registered app and timing host share one model. Clock owns alert content and accepts Snooze or Dismiss after displaying the alert. The shell still controls alert priority and refresh, the platform owns wake scheduling and persistence, and Home and the status bar read the system time format from acknowledged Settings.

Both host configurations passed 333 tests. Formatting, both strict Clippy runs, the headless library check, Python and Node checks passed. All three desktop integrations passed on the current and archived emulators. The expanded Clock test covered Settings over World Clock, Back through both levels, and a countdown that woke the device, showed the alert over Focus, and returned to the paused Focus screen after Snooze.

Both Xtensa targets compiled and passed their dependency graph checks. The 3,462,912-byte standalone X image has SHA-256 `04de1540e7dca2e7e290df2c04538f8f8ba5f4ef281965c44eae8a1d2b07a89f`. The emulator image has SHA-256 `9ce7cb86435ac798a8465b7e9af71f49c07f7906f377b9670dd2e1c420abf3ce`. Both are under `target/native-clock-1797250325395`. Image, partition, embedded ELF digest and gzip verification passed. The 348 source, build and test files have combined SHA-256 `4bd9b6ccb8311604acbf949cf189e0f19a36e9b81fcb5e84a9df8cb1240a7ea5`.

Boot, gestures, wake and restart, legacy Clock upgrade and rollback, Home and settings persistence, TRMNL playback, Bluetooth pairing and Forget, and the console regression suite passed on the current emulator. Wi-Fi Settings passed with open, WPA2 and Swedish password input. The X still requires separate flash authorization and physical verification of this image.

All six SDK emulator suites passed on the same image, including eight scoped permissions, background work, wake holds and both real 120-second request timeouts. The image and ELF digests matched before and after the SDK checks. SSH key authentication, shell, SFTP and host key persistence passed, and the Wasm time probe refreshed at a minute boundary.

### TRMNL playback in the native registry

The registry owns one TRMNL presentation. Playback opens and closes through the common lifecycle and receives input through the registered app. The presentation emits typed player commands and borrows decoded slide pixels from the same model that supplies the settings overlay. The shell still owns the Wi-Fi and Settings handoffs and presents permission prompts. Entering the player and returning from its settings still request a clean display update.

Both host configurations passed 335 tests and strict Clippy. Formatting, the headless library check, Python and Node checks passed. The desktop regression passed with both the archived pairing emulator and the current emulator. It opened playlist Settings while retaining the app's foreground permission, returned to the same slide with a clean refresh, advanced to a distinct slide, and closed back to the same Home selection. The two other desktop integrations passed on the current emulator.

Both Xtensa targets compiled and passed their dependency graph checks. The 3,463,872-byte standalone X image has SHA-256 `887494cca5cee980308fdb02d7f82e83dded85110306ae2dc5e5d3f87cc07ab7`. The emulator image has SHA-256 `85dd8125defc0106ee686e509b43f49dd6f6fe1abd7f7f0ee16bd49fd675ba78`. Both are under `target/native-trmnl-1797251262675`. Image, partition, embedded ELF digest and gzip verification passed. The 350 source, build and test files have combined SHA-256 `460bc7331449e6128947cf6789d8875de9a903c30f4952727a67562d7141e9b9`. The preserved deployment images still match their pinned hashes. The X still needs separate flash authorization and physical verification for the candidate.

Boot, gestures, wake and restart, legacy Clock upgrade and rollback, Home and settings persistence, TRMNL playback and Bluetooth pairing passed on the current emulator. The expanded Bluetooth smoke test covered refusal on either side of Numeric Comparison, bond persistence across reboot and Forget.

Console and Wi-Fi Settings passed with open, WPA2 and Swedish password input. SSH key authentication, shell, SFTP, host key persistence and the SSH-installed Wasm time probe passed. All six SDK suites passed, including eight scoped permissions, background work, wake holds and both real 120-second request timeouts. The image and ELF digests matched before and after the SDK checks.

### System Settings in the native registry

The registry owns the System Settings model. The same app opens when selected for startup, launched from Home or Apps, or opened over another app. Requests for system actions come from the active Settings overlay. Acknowledged system state returns through typed reports. The shell still owns permission and hardware confirmations and tracks the Wi-Fi caller. Closing the Wi-Fi keyboard waits for the radio report before Back returns to the caller.

Both host configurations passed 339 tests and strict Clippy. Formatting, doc tests, the headless library check, Python and Node checks passed. The desktop regression changed the time format through Settings, waited for the firmware acknowledgment and verified it on the still-open World Clock. It passed against the archived pairing emulator and the current image. All three desktop integrations passed against the current image.

Both Xtensa targets compiled and passed their dependency graph checks. The 3,467,344-byte standalone X image has SHA-256 `e04683b8c6e046da64054294a0500c7aca4ffbfe9b81a8a59cf490b29dfe415f`. The emulator image has SHA-256 `c116ed2df26f00d78d1cb28d54b7b82e98718e88da8df7a3d052d4c09ae6bfba`. Both are under `target/native-settings-1797251981744`. Image, partition, embedded ELF digest and gzip verification passed. The 352 source, build and test files have combined SHA-256 `161b4039732baef0032c8f73840279cdee70f2b00711d97a8be69a33dbbbf5b0`. The previously pinned board and emulator images still match their recorded hashes. The X still needs separate flash authorization and physical verification for the candidate.

The current emulator passed boot, gesture, wake and restart checks, legacy Clock upgrade and rollback, Home and settings persistence, TRMNL playback, and Bluetooth pairing, rejection and bond recovery.

Console and Wi-Fi Settings regressions passed, including open networks, WPA2, Swedish password input, Bluetooth scanning and restoring radio state after restart.

All six SDK suites passed using the same emulator image and ELF. Both programming models covered the 120-second request timeout. The repeated lifecycle test returned to its starting free memory readings of 242,551 internal bytes and 7,914,788 external bytes. SSH key authentication, shell, SFTP, host key persistence and the SSH-installed Wasm time probe passed. The SSH setup tests verified password replacement, setup-code replay rejection, cancellation and reset to the off state on reboot. Both offline SSH coordinator tests passed.

The pre-flash review found a scheduling bug and an emulator coverage gap. The [board loop](../src/os/esp/board.rs) can dispatch a scheduled network job before noticing that a display-only wake crossed its deadline while Wi-Fi was parked. The [permission matrix](../tests/firmware/permission_matrix.py) proves that an Internet grant cannot reach a local-only endpoint. A successful approved Internet transfer is still missing from the emulator evidence. This build remains available for Settings regression testing while those items are addressed.

### Wi-Fi standby and Internet qualification

The board checks for a due Wi-Fi job before dispatch on a display-only wake. Network work waits during a deliberate park or reconnect. Local jobs and cleanup continue, and the execution timeout of a queued network job starts at dispatch. A guest that requests access during reconnect still receives its normal permission prompt. After approval, network I/O waits for the connection and rechecks authorization before it starts. A failed or cancelled association releases the wait early. The existing reconnect limit bounds the delay, and explicit sleep uses the radio driver's safety checks.

Both host configurations passed 340 tests and strict Clippy. Formatting, doc tests, the headless library check, Python and Node checks passed. Both Xtensa builds and their dependency graph checks passed. The 3,468,144-byte standalone X image has SHA-256 `ebfc773030df7244df78652a1ff5cfda0112f5907840b49852ac42f758c6ec24`. The emulator image has SHA-256 `3bf155cb7ab55aef68b338cd8388367f2e94090398684dfa59ca12ac67eb19d1`. Both are under `target/wifi-qualification-1797253310003`. Image, partition, embedded ELF digest and gzip verification passed. The 356 source, build and test files have combined SHA-256 `abb8af40ae3017159ed4eee34c2411d1e68eb1a610973a32dc6392cc672710b4`.

The current image passed all three desktop integrations, boot, gestures, wake and restart, legacy Clock upgrade and rollback, Home and settings persistence, TRMNL playback, and Bluetooth pairing and bond recovery. The [opt-in HTTPS test](../tests/firmware/internet_https.py) exercised certificate-verified transfers by signed event and async guests on both the archived Settings emulator and this image. Both guests rejected requests to destinations outside the selected permission, the private listener accepted zero connections, and revocation denied the public request on relaunch. The image and ELF digests matched before and after the current run. [Cloudflare DNS wire-format documentation](https://developers.cloudflare.com/1.1.1.1/encryption/dns-over-https/make-api-requests/dns-wireformat/)

### Manual sleep correction and X installation

The final board review found that a failed standby attempt could clear a manual Sleep request while the C5 was busy. The replacement keeps the request pending through that response and excludes guest wakes from the first manual sleep plan. Both targets rebuilt, all 75 core tests passed, and the standalone image, partition table, embedded ELF digest and gzip round trip verified. The emulator rebuild had identical executable segments to the tested image. The 356 source, build and test files have combined SHA-256 `9a2098ee8c47deb52648eb47ffd272e339a6cdefc15dd68bc319bececcc5484a`.

The owner separately approved `cc73f65b`. The updater verified the chip-bound recovery backup, original bootloader and installed partition layout. It installed the 3,468,224-byte app with SHA-256 `cc73f65beffc6a5dae0804ef408fc57a1516449f916bf4a3af3a5d0562835b5e` from `target/wifi-sleep-qualification-1797253973661/trmnl-x`. App readback and checksums outside the app slot matched before reboot.

The X reported storage ready at 1.4 seconds, touch and display ready at 2.1 seconds, and application ready at 5.8 seconds. The 55-second startup observation showed one ready event and zero watchdog or panic markers. Three USB shell sessions passed. The system catalog contained one protected Clock entry, Wi-Fi reported a usable station IPv4 address, and the password prompt was cancelled without entering credentials. A Bluetooth scan completed. This verification covered the install, startup and USB diagnostics.
