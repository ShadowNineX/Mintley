# Mintley

Mintley is a Rust-first interactive OS project for the TRMNL X (Gen 1) Developer Edition, built on ESP-IDF and FreeRTOS. The default launcher boots ESP32-S3 firmware and opens a 1872×1404 grayscale panel with a three-zone touchbar. Home has shortcuts for Focus Timer, Settings, TRMNL, and the Apps grid. Clock comes installed as a removable user app. [App platform](docs/app-platform.md) · [TRMNL playlists and sync](docs/trmnl.md)

## Desktop simulator

Build the ESP image using the instructions below, then run from the project directory with Rust 1.95 or newer and a desktop session.

```sh
cargo run --locked
```

Use the dark touchbar below the display. The display itself is read-only, matching the TRMNL X. In Home, tap left or right to move between cards and tap the center to open the selected card. The window title shows the recognized gesture. [Complete touchbar gesture reference](docs/touchbar.md)

To open **Clock** on a fresh profile, press Left, Enter, Down, Enter. On the touchbar, tap left then center for **Apps**, tap center and right together to move down a row, then tap center to open. In a larger library, use Page Up and Page Down or a three-zone swipe to turn pages.

Once Focus Timer is open, it uses these controls.

| Gesture | Action |
| --- | --- |
| Tap left, center, or right | Start or resume, pause, or reset. Keys `1`, `2`, and `3` do the same. |
| Double-tap one zone | Center toggles start and pause. Right returns to the launcher you used. Left starts or resumes. |
| Hold a zone | Center sleeps or wakes. Left and right keep their tap actions. |
| Swipe or flick within one zone | Move right to start or resume. Move left to pause. A quick release registers as a flick. |
| Swipe across two or three zones | Each span and direction is a separate gesture. Both spans start or pause in the timer. |
| Hold both ends | Reset. Hold `F3` or `B` to simulate both contacts. |

Press `S` in Focus Timer to toggle simulated sleep. The panel holds its last frame while asleep. The first touch gesture then wakes the timer. Press `Esc` to go back one level or close the window from Home. The touchbar senses movement along one axis. In landscape that means left and right along the bar. [Azoteq IQS323 datasheet](https://www.azoteq.com/images/stories/pdf/IQS323-datasheet.pdf#page=24)

A running timer uses a saved wall-clock deadline, so elapsed time counts while the emulator is asleep or closed. A paused timer keeps its exact remaining time. The display rounds remaining time up to whole minutes and redraws when that minute or the timer status changes. The simulator shares the [X refresh policy and pixel masks](docs/display-hardware.md). Navigation uses quick monochrome changes and returns to 16 grays after 2.5 seconds of quiet, or 5 seconds on the keyboard. Timing is approximate. For a timer-only development preview, `cargo run --locked -- --native [state-file]` defaults to `.mintley/focus.state`.

## ESP32-S3 emulator

Build in Linux or WSL with the ESP Rust toolchain (`esp`), stable Rust with `rustfmt` and the `wasm32-unknown-unknown` target, `ldproxy`, `espflash`, gzip, Python, CMake, and Ninja. The build pins ESP-IDF v5.5.2. The launcher uses Espressif `esp-emu` v1.4.0 with the real ESP32-S3 ROM. [ESP Rust setup](https://docs.espressif.com/projects/rust/book/) · [Espressif emulator setup](https://github.com/espressif/esp-emulator/blob/v1.4.0/docs/guides/GETTING-STARTED.md)

From a Linux shell with a desktop session, build and launch.

```sh
bash firmware/build.sh
cargo run --locked
```

From PowerShell in this checkout, use WSL for the ESP build and emulator and keep the preview in Windows.

```powershell
wsl --exec bash firmware/build.sh
cargo run --locked
```

You can also run `bash firmware/run.sh` for the serial console. Send `1`–`3` for taps, `A`–`C` for double taps, `a`–`c` for holds, `<` and `>` for one-zone swipes, `(` and `)` for two-zone swipes, `{` and `}` for three-zone swipes, `[` and `]` for flicks, `L` for the both-ends hold, `s` for sleep, or `q` to exit. Normal exit saves emulated NVS to `.mintley/esp32s3.nvs.bin` and `/data` to the companion `.apps` file. Set `MINTLEY_ESP_STATE` to use a different pair.

The build keeps the raw boot image and writes a compressed download to `target/esp32s3/mintley.bin.gz`. The [standalone board build](docs/hardware.md) has its own output directory and partition layout.

The ESP32-S3 runs the timer, gesture actions, and persistence under ESP-IDF and FreeRTOS. The desktop supplies touch input and paints the panel from the firmware’s display updates over the emulator console. Sleep is modeled by the app. Board-specific touch timing, the FastEPD electrical interface, 5 GHz on the ESP32-C5, and actual power use require hardware verification. Espressif lists virtual 2.4 GHz Wi-Fi support and does not list 5 GHz for the C5. [Espressif emulator support matrix](https://github.com/espressif/esp-emulator/blob/v1.4.0/docs/guides/FEATURES.md)

### Wi-Fi and Bluetooth LE

**Settings → Hide navigation bar** hides the bottom labels across Mintley and keeps the physical touchbar active. Select the same switch to bring the labels back. The choice survives a restart. The [TRMNL player](docs/trmnl.md) fits the whole image between the visible bars.

**Settings → Storage & memory** shows how much space apps and files use, plus separate meters for internal RAM and PSRAM. Tap center to refresh the readings or left to return. The [device services](docs/services.md) read the X or the emulated ESP. Mintley remembers the last working Wi-Fi network in unencrypted device storage. Use **Forget saved network** or [`wifi forget`](docs/filesystem.md#wi-fi-and-bluetooth-le) to remove it.

Start `cargo run --locked`, then open **Settings** from Home or press `N`. Pick **Wi-Fi** or **Bluetooth LE**, choose **Scan**, and select a result to connect. Use **Disconnect** to end that connection. Each radio has its own persistent power switch. From **Scan**, tap left to select the switch, then center to toggle it. Enabling a radio allows it to start on demand. Stop SSH and finish transfers before turning Wi-Fi off.

| Input | Move focus | Change page or keyboard row | Activate | Back |
| --- | --- | --- | --- | --- |
| Touchbar in menus | Tap left or right | Swipe along the bar | Tap center | Hold center |
| Touchbar while typing | Tap left or right within the row | Swipe left for the previous row or right for the next | Hold center for 600 ms | Choose Cancel and hold center |
| Physical keyboard | Arrow keys or Tab | Page Up / Page Down, or Up / Down for keyboard rows | Enter | Esc |

Protected Wi-Fi networks open the masked on-screen keyboard. Brief center taps do nothing here. Hold left to erase one character without moving focus. Side taps wrap within the current row. The ESP firmware handles focus, editing, and submission. Select **US** or **Svenska** to switch layouts. The device saves that choice across restarts. The Swedish layout includes `å`, `ä`, and `ö`. Use **Shift**, **Symbols**, **Space**, and **Delete** as needed, then select **Connect**. Physical keyboard input also accepts Unicode. Mintley sends the entered UTF-8 bytes unchanged, so the access point must support its configured passphrase. [ESP-IDF station configuration](https://docs.espressif.com/projects/esp-idf/en/v5.5.2/esp32s3/api-reference/network/esp_wifi.html#_CPPv417wifi_sta_config_t)

For the US keyboard demo, run `cargo run --locked -- --esp --secure-wifi` and join `Mintley-Sim` with the public demo password `mintley-demo`. For the Swedish demo, use `--swedish-wifi` and the public demo password `mintley-åÄö`.

The firmware runs ESP-IDF Wi-Fi station code and NimBLE. Wi-Fi scanning sees the emulator’s virtual access point. BLE scanning sees devices on the selected controller. In Linux or WSL with the approved project-local Bumble package, you can start a virtual peer in a separate terminal:

```sh
PYTHONPATH="$PWD/target/esp-tools/bumble-test" target/esp-tools/venv/bin/python -B tests/firmware/smoke-settings.py --peer
```

Then launch `cargo run --locked -- --esp --ble-hci tcp:127.0.0.1:9544`. Select **Bluetooth LE** and scan for `Mintley Test Sensor`.

To start the virtual Wi-Fi link and advertise Mintley over BLE at boot:

```sh
cargo run --locked -- --esp --wifi --ble
```

- `--wifi` joins the virtual `Mintley-Sim` access point. The emulator sends guest TCP and UDP traffic through the host's network using user-mode NAT. On Windows this runs through WSL. The host can use any uplink, including 5 GHz Wi-Fi, while the firmware sees the virtual ESP32-S3 radio. [Espressif networking guide](https://github.com/espressif/esp-emulator/blob/v1.4.0/docs/guides/NETWORKING.md)
- `--wifi-port 18080` also enables a read-only HTTP probe on host loopback. Run `curl http://127.0.0.1:18080/` in Linux or WSL, or `curl.exe http://127.0.0.1:18080/` from Windows with WSL localhost forwarding. The response `Mintley` comes from the firmware.
- `--ble` advertises `Mintley` with the built-in virtual controller. `--ble-hci tcp:127.0.0.1:9544` instead connects the firmware to an HCI server such as Bumble. `--ble-hci hci0` requires an available Linux Bluetooth controller and permission to use its HCI interface. The Windows preview reaches an adapter through WSL, which must already have access to it. [Espressif BLE guide](https://github.com/espressif/esp-emulator/blob/v1.4.0/docs/guides/BLE.md)

The ESP32-S3 station and BLE stacks are the device-side paths this simulator exercises. The physical TRMNL X uses a separate ESP32-C5 modem for 5 GHz. Its stock modem path and radio behavior during real sleep remain part of hardware bring-up. [Stock driver reference](firmware/STOCK-DRIVERS.md)

### Sideloading and SSH

After building the ESP image, generate a sample app in Linux or WSL and install it from the desktop launcher.

```sh
python3 tests/firmware/smoke-apps.py --fixtures target/app-fixtures
cargo run --locked -- --esp --install-app demo=target/app-fixtures/healthy.wasm
```

Open **Apps → Demo** to run the sample. It returns `42`. Hold the right touchbar zone on an installed app card or press Delete to open the confirmation. Tap center to remove or left to cancel. Clock comes installed on first boot and can be removed or reinstalled like any other user app.

To enable SSH in the emulator, point `--ssh-key` to an OpenSSH Ed25519 or ECDSA P-256 public key. From PowerShell, give WSL the path in Linux form, for example `/mnt/c/Coding/Mintley/target/dev-key.pub`.

```sh
cargo run --locked -- --esp --ssh-port 2222 --ssh-key /path/to/id_ed25519.pub
ssh -p 2222 -i /path/to/id_ed25519 mintley@127.0.0.1
sftp -P 2222 -i /path/to/id_ed25519 mintley@127.0.0.1
```

`--ssh-port` joins virtual Wi-Fi and forwards only host loopback. Provisioning persists the authorized public key, so subsequent starts can omit `--ssh-key`. SSH and SFTP start in `/home` and share the [Unix filesystem](docs/filesystem.md). The BreezyBox shell supports commands such as `ls`, `cd`, `mkdir`, `cat`, `cp`, and `mv`, plus pipes and redirection. Use `apps list`, `apps install ID FILE`, `apps install-url ID URL`, `apps run ID`, and `apps remove ID` to manage apps. [App platform and Clock setup](docs/app-platform.md)

## Verify

```sh
cargo test --locked --workspace
cargo check --locked --no-default-features --lib
cargo clippy --locked --workspace --all-targets -- -D warnings
```

After building the ESP image, run `cargo test --locked clock_in_firmware -- --ignored` to test Apps → Clock → Apps and cancel removal through the desktop transport. It boots a fresh emulator with temporary storage and skips account provisioning.

Run `bash tests/firmware/smoke.sh` in Linux or WSL after building the emulator image. It boots Mintley twice and checks gesture dispatch, sleep, and flash persistence.

Run `python3 tests/firmware/smoke-apps.py` for Wasm app persistence and fault isolation. Pass `--ssh --clock target/factory-apps/wasm32-unknown-unknown/release/clock.wasm` to check the firmware SSH server, SFTP, and Clock reinstall from a loopback package server.

With Bumble 0.0.236 available to Python, run `python3 tests/firmware/smoke-radio.py` in Linux or WSL. The test fetches the HTTP probe through the virtual Wi-Fi link, then discovers Mintley, connects, and reads its BLE Device Name through the TCP HCI backend. Run `python3 tests/firmware/smoke-settings.py` to verify scanning, connecting, and disconnecting as a Wi-Fi station and BLE central. Repeat with `--secure-wifi` for US password entry or `--swedish-wifi` for UTF-8 password entry and layout persistence across restart. Each run also checks guest memory and storage, failed joins, automatic reconnection, Wi-Fi power and Forget across four boots. `python3 tests/firmware/smoke-apps.py --trmnl` checks local and custom playlists, offline pairing and persisted app settings using a local test server.

Run `python3 tests/firmware/smoke-console.py` in the same Bumble environment to test an interactive SSH terminal, command history, Tab completion, Wi-Fi signal reporting and scanning, protection against cutting the SSH connection, and Bluetooth power and connection commands with a virtual sensor. This uses a temporary flash image and a local test key.

## Project layout

The main `mintley` package contains the shared OS and desktop simulator. The SDK and installable Clock app are workspace members. The Xtensa firmware has a separate manifest and lockfile for its toolchain.

| Location | Responsibility |
| --- | --- |
| [`src/drivers/`](src/drivers) | IQS323 register decoding, display interface and refresh policy, plus ESP drivers under `src/drivers/esp` |
| [`src/os/`](src/os) | Portable timer, gesture and keyboard state in `src/os`, navigation and foreground state in `src/os/session`, and app management, networking, SSH, and shell services in `src/os/esp` |
| [`src/apps/`](src/apps) | Clock, Settings and TRMNL, including the TRMNL ESP service and its stored preferences |
| [`src/sdk/`](src/sdk) | Public Rust SDK and shared Wasm ABI |
| [`src/ui/`](src/ui) | Slint views, fonts and the shared Rust compositor |
| [`src/firmware/`](src/firmware) | ESP32-S3 boot entry point and Cargo configuration |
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

**Keep the emulator image off physical devices.** Its boot path expects a host clock handshake. The desktop currently runs the interactive session and Slint renderer. For USB detection, follow the TRMNL X section of [TRMNL’s dock and boot mode guide](https://help.trmnl.com/en/articles/11936721-put-your-trmnl-in-flashing-mode). A visible USB serial interface alone does not establish that the ROM loader is ready.

The upstream driver pins and retrieval command are in the [stock driver reference](firmware/STOCK-DRIVERS.md).

- Confirm the exact PCB and panel revision on this Developer Edition. The stock `TRMNL_X` profile uses `esp32s3_n16r8`, `BOARD_TRMNL_X`, a parallel EPD, and FastEPD at `9a84c35e52849f9f22d2a7ad5231ef501be49e04`. Review the `TRMNL_X_dev` flags alongside it. [Stock TRMNL X configuration](https://github.com/usetrmnl/trmnl-firmware/blob/v1.8.18/platformio.ini#L422-L459) · [Stock development profile](https://github.com/usetrmnl/trmnl-firmware/blob/v1.8.18/platformio.ini#L501-L538)
- Verify the specific device can enter stock recovery and identify the matching stock image and restore procedure. [TRMNL recovery documentation](https://help.trmnl.com/en/articles/10271569-manually-flash-firmware)
- Establish stock Wi-Fi and power baselines. Check 5 GHz via the ESP32-C5 modem, 2.4 GHz fallback via the ESP32-S3, touch and timer wake sources, and sleep current. Compare them on-device during bring-up. [TRMNL X hardware specifications](https://shop.trmnl.com/products/trmnl-x) · [Stock diagnostics](https://help.trmnl.com/en/articles/18327556-viewing-diagnostics-on-trmnl-x)
