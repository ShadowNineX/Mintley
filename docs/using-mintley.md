# Using Mintley

Use the three-zone touchbar beneath the display to navigate. Tap left or right to move focus and tap center to open the selected item. From Home, hold left for Settings or center for Apps. See the [touchbar guide](touchbar.md) for all gestures and simulator keys.

## Clock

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

The X can sleep between deadlines. Clock saves alarm choices, paused timers, pending alerts and synchronized deadlines. After a reboot, timers with saved deadlines wait for clock sync. Alarms need local time. An offline countdown can run before sync, but it needs sync to survive a restart. Stopwatch readings last for the current boot. [Implementation and timing](development.md#native-clock)

## Focus Timer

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

A running Focus Timer uses a saved wall-clock deadline, so elapsed time counts while the emulator is asleep or closed. A paused timer keeps its exact remaining time. The display rounds remaining time up to whole minutes and redraws when that minute or the timer status changes. The simulator shares the [X refresh policy and pixel masks](display-hardware.md). Small selection changes and text updates such as starting a countdown use differential refresh. Keyboard cleanups wait 5 seconds. Mintley also schedules a clean after 24 small text edits or 60 live widget updates. Timing is approximate. For a portable host-only preview, `cargo run -p mintley-simulator --locked -- --native [state-file]` defaults to `.mintley/focus.state`; hardware radio, app runtime and SSH services are unavailable there.

## Home and startup

In **Settings → Home screen**, add or remove widgets, reorder them, switch a widget between normal and wide, or reset the layout. Widgets span two columns and three rows per page. Moving focus reaches additional pages. Available choices include Clock, TRMNL, Apps, status, Settings, Focus Timer, and shortcuts for installed apps. The separate **Start on** setting chooses Home or an installed or built-in app for the next boot. If the selected app is absent or fails during startup, Mintley returns to Home.

**Device status** opens a read-only overview of the battery, Wi-Fi, IP address, Bluetooth, SSH, storage and memory. Left returns to Home, center refreshes the readings and right opens Settings. **Settings → Wi-Fi** and **TRMNL → Device information** also show the station IP address. These are local readings and work without a TRMNL account.

Home keeps each clock digit in place and updates changed pixels between periodic cleanups. A crescent moon beside Wi-Fi means the X is in [standby](hardware.md#checking-standby-on-battery). Tap and release the touchbar to wake it, then tap again to navigate. Fullscreen TRMNL slides stay free of status icons. Switching apps, returning to Home or Apps and changing full pages clears the panel immediately. Changed playlist images also get a full grayscale refresh. A small arrow marks the selected widget, app or Settings row. Moving it on the same page updates just the old and new arrows, with no flash after a pause. The Wi-Fi keyboard still cleans previously highlighted keys locally. Starting and pausing a timer use partial updates. Large [Cloud slides](trmnl.md#refresh-a-changed-cloud-playlist) stay in RAM through standby and reload over Wi-Fi after a restart. Local playlists stay on disk.

## Wi-Fi and Bluetooth LE

**Settings → Hide navigation bar** hides the bottom labels across Mintley and keeps the physical touchbar active. Select the same switch to bring the labels back. The choice survives a restart. The [TRMNL player](trmnl.md) fits the whole image between the visible bars.

**Settings → Storage & memory** shows how much space apps and files use, plus separate meters for internal RAM and PSRAM. Tap center to refresh the readings or left to return. The [device services](services.md) read the X or the emulated ESP. Mintley remembers the last working Wi-Fi network in unencrypted device storage. Use **Forget saved network** or [`wifi forget`](filesystem.md#wi-fi-and-bluetooth-le) to remove it.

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

The ESP32-S3 station and BLE stacks are the device-side paths this simulator exercises. The physical TRMNL X uses a separate ESP32-C5 modem for 5 GHz. Its stock modem path and radio behavior during real sleep remain part of hardware bring-up. [Stock driver reference](../firmware/STOCK-DRIVERS.md)

## Sideloading and SSH

To install a [signed package](packages.md) over USB, close the shell and run `python firmware/tools/usb_install.py --port COM3 APP_ID FILE.pkg` with the correct port. This uses the same installer as the shell. SSH can stay off.

After building the ESP image, generate a sample app in Linux or WSL and install it from the desktop launcher.

```sh
python3 tests/firmware/smoke-apps.py --fixtures target/app-fixtures
cargo run -p mintley-simulator --locked -- --esp --install-app demo=target/app-fixtures/healthy.wasm
```

Open **Apps → Demo** to run the sample. It returns `42`. Hold the right touchbar zone on an installed app card or press Delete to open the confirmation. Tap center to remove or left to cancel. Clock is a protected system app; its ID cannot be used for a guest package. An upgrade retains but ignores any earlier Clock guest package and launcher.

SSH is off by default after each boot. Enable **Remote shell (SSH)** in Settings. For first-login password setup, open the setup action on the local screen, use its short-lived one-time code to log in as `mintley`, and choose a new password when prompted. The code expires after five minutes and is cleared from the session when leaving setup or sleeping; physical e-paper repaint before sleep still needs hardware verification. Run [`passwd`](filesystem.md#changing-the-ssh-password) in an interactive console to change it later. If you forget it, stop SSH, then select **Reset SSH password**. The old password remains valid until its replacement is saved. Public keys remain unchanged. The local confirmation is required for recovery.

For public-key access in the emulator, point `--ssh-key` to an OpenSSH Ed25519 or ECDSA P-256 public key. From PowerShell, give WSL the path in Linux form, for example `/mnt/c/path/to/Mintley/target/dev-key.pub`.

```sh
cargo run -p mintley-simulator --locked -- --esp --ssh-port 2222 --ssh-key /path/to/id_ed25519.pub
ssh -p 2222 -i /path/to/id_ed25519 mintley@127.0.0.1
sftp -P 2222 -i /path/to/id_ed25519 mintley@127.0.0.1
```

`--ssh-port` joins virtual Wi-Fi, forwards only host loopback, and requests SSH for that emulator run. Provisioning persists the authorized public key, so subsequent starts can omit `--ssh-key`. SSH remains off after a device restart. SSH and SFTP start in `/home` and share the [Unix filesystem](filesystem.md). The BreezyBox shell supports commands such as `ls`, `cd`, `mkdir`, `cat`, `cp`, and `mv`, plus pipes and redirection. Use `apps list`, `apps install ID FILE`, `apps install-url ID URL`, `apps run ID`, and `apps remove ID` to manage apps. [App platform](app-platform.md)
