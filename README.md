# Mintley

Mintley is a Rust-first interactive OS project for the TRMNL X (Gen 1) Developer Edition, built on ESP-IDF and FreeRTOS. The default launcher boots ESP32-S3 firmware and opens a 1872×1404 grayscale panel with a three-zone touchbar. Home has configurable widgets. The default layout includes Clock, TRMNL, Apps, Device status and Settings. Focus Timer remains available in Apps and as an optional widget. Clock is a protected native system app. [App platform](docs/app-platform.md) · [TRMNL playlists and sync](docs/trmnl.md)

## Desktop simulator

Build the ESP image using the instructions below, then run from the project directory with Rust 1.95 or newer and a desktop session.

```sh
cargo run -p mintley-simulator --locked
```

Use the dark touchbar below the display. The display itself is read-only, matching the TRMNL X. In Home, tap left or right to move between cards and tap the center to open the selected card. The window title shows the recognized gesture. [Complete touchbar gesture reference](docs/touchbar.md)

Select the Clock widget to open [Clock](#clock). Hold the left touchbar zone on Home for Settings, or hold center for Apps, even if those widgets have been removed. In Apps, move between cards and tap center to open; in a larger library, use Page Up and Page Down or a three-zone swipe to turn pages.

### Clock

Choose **Settings → Time format** on page two and press center to switch between **24-hour** (default) and **12-hour** time. The choice survives a restart and applies to Home, the status bar, local and world clocks, and alarms. Switching formats leaves alarm schedules, timer durations and stopwatch readings unchanged.

Tap left or right to switch tabs and center to open a tool. Hold center to step back. From the tabs, hold center to return to Home or Apps. Timers, alarms and the stopwatch continue when you leave Clock.

| Tab | Controls |
| --- | --- |
| Clock | Read the local date and time. Open World clock to scroll through eight fixed offsets. Center saves the view. |
| Alarms | Tap center on **Set time**. Adjust hours with left and right. Tap center to move to minutes. In 12-hour mode, tap center again and choose AM with left or PM with right. Press center to save and turn on the alarm. Swipe to change hours or minutes by ten. Hold center to cancel. |
| Timer | Select a preset from ten seconds to one hour, or choose Custom and set hours, minutes and seconds. Center starts, pauses or resumes. Left resets and right adds a minute. |
| Stopwatch | Open Controls and tap center to start or pause. Tap right while running to record a split. The last three readings stay visible. Tap left while paused to reset. |

From the **Alarms** tab, swipe to select one of three daily alarms. Hold left to turn the selected alarm on or off. In the simulator, Page Up and Page Down select an alarm. Press Enter to edit, type four digits such as `0735`, choose `A` or `P` in 12-hour mode, then press Enter to save. Setting the current minute schedules the next day.

**Daily alarms** flash the screen immediately and every five seconds until answered. **Finished timers** flash once. The alert stays on screen until a fresh left tap snoozes for five minutes or a right tap dismisses it. These controls remain visible even with navigation hidden. Use `1` or `3` in the simulator. Alerts are visual only. Repeated flashes use more battery if you leave an alarm unattended.

The X can sleep between deadlines. Clock saves alarm choices, paused timers, pending alerts and synchronized deadlines. After a reboot, timers with saved deadlines wait for clock sync. Alarms need local time. An offline countdown can run before sync, but it needs sync to survive a restart. Stopwatch readings last for the current boot. [Implementation and timing](docs/development.md#native-clock)

### Focus Timer

Focus Timer remains a separate app with its original controls.

| Gesture | Action |
| --- | --- |
| Tap left, center, or right | Start or resume, pause, or reset. Keys `1`, `2`, and `3` do the same. |
| Double-tap one zone | Center toggles start and pause. Right returns to the launcher you used. Left starts or resumes. |
| Hold a zone | Center sleeps or wakes. Left and right keep their tap actions. |
| Swipe or flick within one zone | Move right to start or resume. Move left to pause. A quick release registers as a flick. |
| Swipe across two or three zones | Each span and direction is a separate gesture. Both spans start or pause in the timer. |
| Hold both ends | Reset. Hold `F3` or `B` to simulate both contacts. |

Press `S` in Focus Timer to toggle simulated sleep. The panel holds its last frame while asleep. The first touch gesture then wakes the timer. Press `Esc` to go back one level or close the window from Home. The touchbar senses movement along one axis. In landscape that means left and right along the bar. [Azoteq IQS323 datasheet](https://www.azoteq.com/images/stories/pdf/IQS323-datasheet.pdf#page=24)

A running Focus Timer uses a saved wall-clock deadline, so elapsed time counts while the emulator is asleep or closed. A paused timer keeps its exact remaining time. The display rounds remaining time up to whole minutes and redraws when that minute or the timer status changes. The simulator shares the [X refresh policy and pixel masks](docs/display-hardware.md). Small selection changes and text updates such as starting a countdown use differential refresh. After the last focus move, the driver waits 2.5 seconds and cleans only the controls you left. Keyboard cleanups wait 5 seconds. Mintley also schedules a clean after 24 small text edits or 60 live widget updates. Timing is approximate. For a portable host-only preview, `cargo run -p mintley-simulator --locked -- --native [state-file]` defaults to `.mintley/focus.state`; hardware radio, app runtime and SSH services are unavailable there.

## ESP32-S3 emulator

Build in Linux or WSL with the ESP Rust toolchain (`esp`), stable Rust with `rustfmt` and the `wasm32-unknown-unknown` target, `ldproxy`, `espflash`, gzip, Python, CMake, and Ninja. The build pins ESP-IDF v5.5.2. The launcher uses Espressif `esp-emu` v1.4.0 with the real ESP32-S3 ROM. [ESP Rust setup](https://docs.espressif.com/projects/rust/book/) · [Espressif emulator setup](https://github.com/espressif/esp-emulator/blob/v1.4.0/docs/guides/GETTING-STARTED.md)

From a Linux shell with a desktop session, build and launch.

```sh
bash firmware/build.sh
cargo run -p mintley-simulator --locked
```

From PowerShell in this checkout, use WSL for the ESP build and emulator and keep the preview in Windows.

```powershell
wsl --exec bash firmware/build.sh
cargo run -p mintley-simulator --locked
```

You can also run `bash firmware/run.sh` for the serial console. Send `1`–`3` for taps, `A`–`C` for double taps, `a`–`c` for holds, `<` and `>` for one-zone swipes, `(` and `)` for two-zone swipes, `{` and `}` for three-zone swipes, `[` and `]` for flicks, `L` for the both-ends hold, `s` for sleep, or `q` to exit. Normal exit saves emulated NVS to `.mintley/esp32s3.nvs.bin` and `/data` to the companion `.apps` file. Set `MINTLEY_ESP_STATE` to use a different pair.

The build keeps the raw boot image and writes a compressed download to `target/esp32s3/mintley.bin.gz`. The [standalone board build](docs/hardware.md) has its own output directory and partition layout.

The ESP32-S3 runs the timer, gesture actions, and persistence under ESP-IDF and FreeRTOS. The desktop supplies touch input and paints the panel from the firmware’s display updates over the emulator console. Sleep is modeled by the app. Board-specific touch timing, the FastEPD electrical interface, 5 GHz on the ESP32-C5, and actual power use require hardware verification. Espressif lists virtual 2.4 GHz Wi-Fi support and does not list 5 GHz for the C5. [Espressif emulator support matrix](https://github.com/espressif/esp-emulator/blob/v1.4.0/docs/guides/FEATURES.md)

### Home and startup

In **Settings → Home screen**, add or remove widgets, reorder them, switch a widget between normal and wide, or reset the layout. Widgets span two columns and three rows per page; moving focus reaches additional pages. Available choices include Clock, TRMNL, Apps, status, Settings, Focus Timer, and shortcuts for installed apps. The separate **Start on** setting chooses Home or an installed or built-in app for the next boot. If the selected app is absent or fails during startup, Mintley returns to Home.

**Device status** opens a read-only overview of the battery, Wi-Fi, IP address, Bluetooth, SSH, storage and memory. Left returns to Home, center refreshes the readings and right opens Settings. **Settings → Wi-Fi** and **TRMNL → Device information** also show the station IP address. These are local readings and work without a TRMNL account.

Home keeps each clock digit in place and updates changed pixels between periodic cleanups. A crescent moon beside Wi-Fi means the X is in [standby](docs/hardware.md#checking-standby-on-battery). Tap and release the touchbar to wake it, then tap again to navigate. Fullscreen TRMNL slides stay free of status icons. Switching apps, returning to Home or Apps and changing full pages clears the panel immediately. Changed playlist images also get a full grayscale refresh. A small arrow marks the selected widget, app or Settings row. Moving it on the same page updates just the old and new arrows, with no flash after a pause. The Wi-Fi keyboard still cleans previously highlighted keys locally. Starting and pausing a timer use partial updates. Large [Cloud slides](docs/trmnl.md#refresh-a-changed-cloud-playlist) stay in RAM through standby and reload over Wi-Fi after a restart. Local playlists stay on disk.

### Wi-Fi and Bluetooth LE

**Settings → Hide navigation bar** hides the bottom labels across Mintley and keeps the physical touchbar active. Select the same switch to bring the labels back. The choice survives a restart. The [TRMNL player](docs/trmnl.md) fits the whole image between the visible bars.

**Settings → Storage & memory** shows how much space apps and files use, plus separate meters for internal RAM and PSRAM. Tap center to refresh the readings or left to return. The [device services](docs/services.md) read the X or the emulated ESP. Mintley remembers the last working Wi-Fi network in unencrypted device storage. Use **Forget saved network** or [`wifi forget`](docs/filesystem.md#wi-fi-and-bluetooth-le) to remove it.

Start `cargo run -p mintley-simulator --locked`, then open **Settings** from Home or press `N`. Pick **Wi-Fi** or **Bluetooth LE**, choose **Scan**, and select a result to connect. Use **Disconnect** to end that connection. Each radio has its own persistent power switch. From **Scan**, tap left to select the switch, then center to toggle it. Enabling a radio allows it to start on demand. Stop SSH and finish transfers before turning Wi-Fi off.

| Input | Move focus | Change page or keyboard row | Activate | Back |
| --- | --- | --- | --- | --- |
| Touchbar in menus | Tap left or right | Swipe along the bar | Tap center | Hold center |
| Touchbar while typing | Tap left or right within the row | Swipe left for the previous row or right for the next | Hold center for 600 ms | Choose Cancel and hold center |
| Physical keyboard | Arrow keys or Tab | Page Up / Page Down, or Up / Down for keyboard rows | Enter | Esc |

Protected Wi-Fi networks open the masked on-screen keyboard. Brief center taps do nothing here. Hold left to erase one character without moving focus. Side taps wrap within the current row. The ESP firmware handles focus, editing, and submission. Select **US** or **Svenska** to switch layouts. The device saves that choice across restarts. The Swedish layout includes `å`, `ä`, and `ö`. Use **Shift**, **Symbols**, **Space**, and **Delete** as needed, then select **Connect**. Physical keyboard input also accepts Unicode. Mintley sends the entered UTF-8 bytes unchanged, so the access point must support its configured passphrase. [ESP-IDF station configuration](https://docs.espressif.com/projects/esp-idf/en/v5.5.2/esp32s3/api-reference/network/esp_wifi.html#_CPPv417wifi_sta_config_t)

For the US keyboard demo, run `cargo run -p mintley-simulator --locked -- --esp --secure-wifi` and join `Mintley-Sim` with the public demo password `mintley-demo`. For the Swedish demo, use `--swedish-wifi` and the public demo password `mintley-åÄö`.

The firmware runs ESP-IDF Wi-Fi station code and NimBLE. Wi-Fi scanning sees the emulator’s virtual access point. BLE scanning sees devices on the selected controller. In Linux or WSL with the approved project-local Bumble package, you can start a virtual peer in a separate terminal:

```sh
PYTHONPATH="$PWD/target/esp-tools/bumble-test" target/esp-tools/venv/bin/python -B tests/firmware/smoke-settings.py --peer
```

Then launch `cargo run -p mintley-simulator --locked -- --esp --ble-hci tcp:127.0.0.1:9544`. Select **Bluetooth LE** and scan for `Mintley Test Sensor`.

To start the virtual Wi-Fi link and advertise Mintley over BLE at boot:

```sh
cargo run -p mintley-simulator --locked -- --esp --wifi --ble
```

- `--wifi` joins the virtual `Mintley-Sim` access point. The emulator sends guest TCP and UDP traffic through the host's network using user-mode NAT. On Windows this runs through WSL. The host can use any uplink, including 5 GHz Wi-Fi, while the firmware sees the virtual ESP32-S3 radio. [Espressif networking guide](https://github.com/espressif/esp-emulator/blob/v1.4.0/docs/guides/NETWORKING.md)
- `--wifi-port 18080` also enables a read-only HTTP probe on host loopback. Run `curl http://127.0.0.1:18080/` in Linux or WSL, or `curl.exe http://127.0.0.1:18080/` from Windows with WSL localhost forwarding. The response `Mintley` comes from the firmware.
- `--ble` advertises `Mintley` with the built-in virtual controller. `--ble-hci tcp:127.0.0.1:9544` instead connects the firmware to an HCI server such as Bumble. `--ble-hci hci0` requires an available Linux Bluetooth controller and permission to use its HCI interface. The Windows preview reaches an adapter through WSL, which must already have access to it. [Espressif BLE guide](https://github.com/espressif/esp-emulator/blob/v1.4.0/docs/guides/BLE.md)

The ESP32-S3 station and BLE stacks are the device-side paths this simulator exercises. The physical TRMNL X uses a separate ESP32-C5 modem for 5 GHz. Its stock modem path and radio behavior during real sleep remain part of hardware bring-up. [Stock driver reference](firmware/STOCK-DRIVERS.md)

### Sideloading and SSH

To install a [signed package](docs/packages.md) over USB, close the shell and run `python firmware/tools/usb_install.py --port COM3 APP_ID FILE.pkg` with the correct port. This uses the same installer as the shell. SSH can stay off.

After building the ESP image, generate a sample app in Linux or WSL and install it from the desktop launcher.

```sh
python3 tests/firmware/smoke-apps.py --fixtures target/app-fixtures
cargo run -p mintley-simulator --locked -- --esp --install-app demo=target/app-fixtures/healthy.wasm
```

Open **Apps → Demo** to run the sample. It returns `42`. Hold the right touchbar zone on an installed app card or press Delete to open the confirmation. Tap center to remove or left to cancel. Clock is a protected system app; its ID cannot be used for a guest package. An upgrade retains but ignores any earlier Clock guest package and launcher.

SSH is off by default after each boot. Enable **Remote shell (SSH)** in Settings. For first-login password setup, open the setup action on the local screen, use its short-lived one-time code to log in as `mintley`, and choose a new password when prompted. The code expires after five minutes and is cleared from the session when leaving setup or sleeping; physical e-paper repaint before sleep still needs hardware verification. Run [`passwd`](docs/filesystem.md#changing-the-ssh-password) in an interactive console to change it later. If you forget it, stop SSH, then select **Reset SSH password**. The old password remains valid until its replacement is saved. Public keys remain unchanged. The local confirmation is required for recovery.

For public-key access in the emulator, point `--ssh-key` to an OpenSSH Ed25519 or ECDSA P-256 public key. From PowerShell, give WSL the path in Linux form, for example `/mnt/c/Coding/Mintley/target/dev-key.pub`.

```sh
cargo run -p mintley-simulator --locked -- --esp --ssh-port 2222 --ssh-key /path/to/id_ed25519.pub
ssh -p 2222 -i /path/to/id_ed25519 mintley@127.0.0.1
sftp -P 2222 -i /path/to/id_ed25519 mintley@127.0.0.1
```

`--ssh-port` joins virtual Wi-Fi, forwards only host loopback, and requests SSH for that emulator run. Provisioning persists the authorized public key, so subsequent starts can omit `--ssh-key`; the listener itself is not automatically retained across device restarts. SSH and SFTP start in `/home` and share the [Unix filesystem](docs/filesystem.md). The BreezyBox shell supports commands such as `ls`, `cd`, `mkdir`, `cat`, `cp`, and `mv`, plus pipes and redirection. Use `apps list`, `apps install ID FILE`, `apps install-url ID URL`, `apps run ID`, and `apps remove ID` to manage apps. [App platform](docs/app-platform.md)

## Verify

See [the overhaul and verification record](docs/overhaul.md) for the test matrix, image sizes and remaining hardware checks.

```sh
cargo test --locked --workspace
cargo check --locked --no-default-features --lib
cargo clippy --locked --workspace --all-targets -- -D warnings
```

After building the ESP image, run `cargo test -p mintley-simulator --locked clock_in_firmware -- --ignored` to test Apps → Clock → Apps and protected removal through the desktop transport. It boots a fresh emulator with temporary storage and skips account provisioning.

Run `bash tests/firmware/smoke.sh` in Linux or WSL after building the emulator image. It boots Mintley twice and checks gesture dispatch, sleep, and flash persistence.

Run `bash tests/firmware/check-sdk.sh` for the six [SDK emulator suites](docs/sdk.md#emulator-checks). Build the Wasm examples and Linux signer first and make Bumble available to Python. The checks use temporary flash and simulated devices.

Run `python3 tests/firmware/smoke-apps.py` for Wasm app persistence and fault isolation. Pass `--ssh` to check the firmware SSH server, SFTP, and a test-only Wasm guest downloaded from a loopback package server.

With Bumble 0.0.236 available to Python, run `python3 tests/firmware/smoke-radio.py` in Linux or WSL. It checks virtual Wi-Fi and standard Bluetooth LE Numeric Comparison with a simulated phone, including matching six-digit codes, refusal, timeout, reconnecting after a restart, forgetting a bond, and the advertised device name. See [Bluetooth LE pairing on the X](docs/hardware.md#pairing-over-bluetooth-le). Run `python3 tests/firmware/smoke-settings.py` to verify scanning, connecting, and disconnecting as a Wi-Fi station and BLE central. Repeat with `--secure-wifi` for US password entry or `--swedish-wifi` for UTF-8 password entry and layout persistence across restart. Each run also checks guest memory and storage, failed joins, automatic reconnection, Wi-Fi power and Forget across four boots. `python3 tests/firmware/smoke-apps.py --trmnl` checks local and custom playlists, offline pairing and persisted app settings using a local test server.

Run `python3 tests/firmware/smoke-console.py` in the same Bumble environment to test an interactive SSH terminal, command history, Tab completion, Wi-Fi signal reporting and scanning, protection against cutting the SSH connection, and Bluetooth power and connection commands with a virtual sensor. This uses a temporary flash image and a local test key.

## Project layout

The workspace separates portable contracts, core state, platform boundaries, services, apps, shell and simulator. The root `mintley` crate re-exports these pieces for hosts. The SDK and native Clock crate are workspace members. The Xtensa firmware has a separate manifest and lockfile for its toolchain.

| Location | Responsibility |
| --- | --- |
| [`src/api/`](src/api) | Allocation-free Wasm contracts and opt-in native app interfaces |
| [`src/drivers/`](src/drivers) | Portable hardware interfaces and display policy (`mintley-hal`), plus ESP adapters |
| [`src/os/`](src/os) | Portable `mintley-core` state, supervisor and package policy; ESP integration remains under `src/os/esp` |
| [`src/services/`](src/services) | Portable services, package signing and the opt-in host signer |
| [`src/apps/`](src/apps) | Native Clock, Settings and TRMNL logic and views |
| [`src/sdk/`](src/sdk) | Public Rust SDK and shared Wasm ABI |
| [`src/ui/`](src/ui) | `mintley-shell`: session, Slint views, fonts and compositor |
| [`src/firmware/`](src/firmware) | ESP32-S3 entry point, TRMNL worker, device preferences and Cargo configuration |
| [`firmware/`](firmware) | ESP-IDF configuration and binding inputs and build tools |
| [`tests/`](tests) | Rust unit tests, UI integration tests, and firmware smoke tests |
| [`src/simulator/`](src/simulator) | Desktop window, emulated peripherals, host input, and ESP32-S3 emulator transport |

See [the OS development guide](docs/development.md) for the event flow, app boundaries and focused tests. Edit `src/ui/focus-panel.slint` to change layout, typography, and panel controls. Slint renders the preview line by line at native panel resolution. Embedded distribution has its own licensing options. [Slint](https://slint.dev/) · [Embedded licensing options](https://slint.dev/pricing)

### Rust and upstream bindings

The entry point in `src/firmware/src/main.rs` links ESP-IDF and starts Mintley's OS. The build downloads wolfSSH, wolfCrypt, BreezyBox, and WAMR by pinned commit, verifies the archive checksums, and compiles the upstream sources from the ignored `target/esp-tools` cache. Build settings, pins, and binding inputs live in `firmware/dependencies`.

`esp-idf-sys` runs bindgen during the Xtensa build. Wi-Fi and NimBLE use its existing ESP-IDF bindings. The other libraries register their directories and public headers explicitly through `extra_components` generated by `firmware/build.sh`. Bindgen generates target-specific Rust declarations for the libraries, and the Rust modules handle resource ownership, callbacks, and errors at that boundary. Use `bash firmware/build.sh` to fetch the pinned sources, generate bindings, and build the image together. [ESP-IDF build options](https://github.com/esp-rs/esp-idf-sys/blob/master/BUILD-OPTIONS.md#extra-components) · [Bindgen guide](https://rust-lang.github.io/rust-bindgen/introduction.html)

- `firmware/dependencies/wamr` uses WAMR's upstream ESP-IDF recipe and configures the interpreter and bounded allocator.
- `firmware/dependencies/breezybox` selects BreezyBox's parser and file commands. It uses the upstream headers and scopes filesystem symbol remapping to those sources. The shell session and filesystem callbacks live in Rust.
- `firmware/dependencies/wolfssh` selects the wolfSSH and wolfCrypt sources and settings used for the device's SSH and SFTP service.

## TRMNL X hardware and USB shell

With Mintley running, use PowerShell at the project root. Only one terminal can hold COM3.

```powershell
& .\target\esp-tools\windows\Scripts\python.exe -B .\firmware\tools\usb_shell.py --port COM3
```

The [USB admin console](docs/hardware.md#windows-usb-shell) requires physical access and no password. Try `help`, `ls -lah`, `wifi scan` or `bluetooth status`. Up and Down recall commands. Tab completes names and paths. Use `wifi status` to check the signal behind the icon. See [radio controls](docs/filesystem.md#wi-fi-and-bluetooth-le). Enter `reboot bootloader` and release the port with Ctrl+] before flashing. See [app-only updates and stock recovery](docs/hardware.md#updating-mintley-or-restoring-stock).

Build the standalone target with `bash firmware/build.sh --board`. Read the [hardware and recovery checklist](docs/hardware.md) first. This command only creates local artifacts.

**Keep the emulator image off physical devices.** Its boot path expects a host clock handshake. The emulator uses the desktop session and Slint renderer; the standalone board build includes its own session and renderer. For USB detection, follow the TRMNL X section of [TRMNL’s dock and boot mode guide](https://help.trmnl.com/en/articles/11936721-put-your-trmnl-in-flashing-mode). A visible USB serial interface alone does not establish that the ROM loader is ready.

The upstream driver pins and retrieval command are in the [stock driver reference](firmware/STOCK-DRIVERS.md).

- Confirm the exact PCB and panel revision on this Developer Edition. The stock `TRMNL_X` profile uses `esp32s3_n16r8`, `BOARD_TRMNL_X`, a parallel EPD, and FastEPD at `9a84c35e52849f9f22d2a7ad5231ef501be49e04`. Review the `TRMNL_X_dev` flags alongside it. [Stock TRMNL X configuration](https://github.com/usetrmnl/trmnl-firmware/blob/v1.8.18/platformio.ini#L422-L459) · [Stock development profile](https://github.com/usetrmnl/trmnl-firmware/blob/v1.8.18/platformio.ini#L501-L538)
- Verify the specific device can enter stock recovery and identify the matching stock image and restore procedure. [TRMNL recovery documentation](https://help.trmnl.com/en/articles/10271569-manually-flash-firmware)
- Establish stock Wi-Fi and power baselines. Check 5 GHz via the ESP32-C5 modem, 2.4 GHz fallback via the ESP32-S3, touch and timer wake sources, and sleep current. Compare them on-device during bring-up. [TRMNL X hardware specifications](https://shop.trmnl.com/products/trmnl-x) · [Stock diagnostics](https://help.trmnl.com/en/articles/18327556-viewing-diagnostics-on-trmnl-x)
