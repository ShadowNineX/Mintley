# TRMNL X Gen 1 Developer Edition

Mintley has two ESP32-S3 builds. The simulator expects a host for input, time and presentation. The board build runs [the OS session, input loop and renderer](../src/os/esp/board.rs) on the S3 itself. It can start without USB, Wi-Fi or a server.

**Experimental, running on one physical TRMNL X Gen 1 Developer Edition.** This unit shipped with stock 1.8.21 (`43ee9a2`). Diagnostics showed 5 GHz and a 914-second refresh interval, but reported the panel as unknown. The ROM and boot log confirmed an ESP32-S3, 16 MiB flash and 8 MiB PSRAM. Mintley booted, mounted its files, initialized the IQS323 and FastEPD, and responded to rapid touchbar taps and the USB shell. That establishes basic operation on this unit. The exact panel revision, both bands under Mintley, radio current, repeated sleep cycles and stock-equivalent battery life remain unverified.

## Build without touching the device

Use the [Linux or WSL toolchain](../README.md#esp32-s3-emulator) from the project root. Keep separate Cargo target directories for the two configurations if you override `CARGO_TARGET_DIR`.

```bash
bash firmware/build.sh --board
gzip -t target/trmnl-x/mintley-app.bin.gz
```

The script verifies the [pinned stock source and FastEPD](../firmware/STOCK-DRIVERS.md), generates target bindings with `esp-idf-sys`, and runs `espflash save-image` offline. It produces `mintley.elf`, `partition-table.bin`, the application image `mintley-app.bin`, and a compressed copy for distribution in `target/trmnl-x/`. The board executes the uncompressed binary. The gzip file is a download artifact. There is no OTA installer in this build.

The [development partition table](../firmware/partitions.trmnl-x.csv) assumes 16 MiB flash, a 6 MiB factory slot at `0x10000` and 9 MiB of wear-leveled FAT at `0x610000`. The app checks the FAT partition geometry before starting its storage services. It only permits automatic formatting on an erased partition. The board build deliberately omits the bootloader. The original bootloader below `0x8000` remains in place. The board uses safe 512-byte wear-leveling sectors so compressed modules and launchers can occupy less space. This trades more flash operations for less slack and smaller FAT buffers. The simulator retains its 4096-byte volume format. **Neither the board app nor the merged simulator image is a stock upgrade or a recovery image.**

## Operation

- [Display](display-hardware.md) uses the upstream FastEPD TRMNL X configuration, the stock nine-pass table and a 1872×1404 four-bit frame. The OS owns drawing. Slint uses a shared signed-distance-field font atlas to avoid embedding a bitmap set for every size.
- [Touch and battery](touch-hardware.md) share I²C. The IQS323 provides a one-dimensional slider plus channel states. The fuel gauge is read without changing its calibration. Missing readings stay unknown.
- [Wi-Fi](modem.md) uses the ESP32-C5 over UART0 for 5 GHz and the ESP32-S3 for 2.4 GHz. The C5 path supports outbound requests. Use the S3 network for incoming SSH. Mintley saves the last successful connection and tries the same radio on boot when Wi-Fi is enabled. See [saved Wi-Fi](filesystem.md#wi-fi-and-bluetooth-le).
- The [clock service](../src/os/esp/services/time.rs) asks `pool.ntp.org` for UTC when the X is awake and connected to Wi-Fi. It uses [ESP-IDF SNTP](https://docs.espressif.com/projects/esp-idf/en/stable/esp32s3/api-reference/system/system_time.html) on the S3 and [ESP-AT SNTP](https://docs.espressif.com/projects/esp-at/en/latest/esp32c5/AT_Command_Set/TCP-IP_AT_Commands.html#at-cipsntpcfg) on the C5. Mintley waits six hours after success or five minutes after starting a failed attempt before trying again. It never wakes the X or starts Wi-Fi for time sync. SNTP is unauthenticated.
- The clock defaults to Stockholm time with automatic summer time. An existing fixed offset stays in effect. Run `date` or `date -u` in the shell to check local time or UTC and the time source. After a cold start the clock may remain unset until Wi-Fi or USB supplies valid time.
- For offline setup, exit the shell and send `@<Unix milliseconds> Europe/Stockholm` followed by a newline to the [USB Serial/JTAG console](../src/os/esp/board/setup.rs). Substitute a signed UTC offset in minutes for `Europe/Stockholm` to select a fixed zone. Only the zone choice persists in NVS. A later network sync corrects UTC and keeps that choice.
- After 30 seconds idle, [the scheduler](../src/os/power.rs) requests light sleep until touch or the next useful update. Only a visible, set clock needs a wake at each minute. The OS combines timer, built-in and signed guest deadlines. Eligible ongoing services can renew a separately authorized hold for up to five minutes at a time. Fullscreen slides have an hourly fallback. It waits for the bar to be released and for SSH and the USB shell to stop. While the S3 detects USB host frames, the board defers automatic light sleep. This avoids [Windows losing USB Serial/JTAG after light sleep](https://docs.espressif.com/projects/esp-idf/en/stable/esp32s3/api-guides/usb-serial-jtag-console.html). A power-only charger does not count as a host. Explicit sleep remains separate. The panel powers down, the sensor switches to event mode, and the radio service prepares for sleep. Clock, focus timer and local playlist wakes leave both Wi-Fi radios off. The status bar retains the last link indication during these short updates. Touch, USB activity or a due network check-in resumes the previously selected Wi-Fi link. Mintley gives scheduled reconnects up to 20 seconds before showing offline status. A wake touch is consumed until release. This retains RAM and uses periodic timer wakes. Stock deep sleep, wake-stub behavior and battery life remain unverified.

Bluetooth connections are released for standby once outstanding reads finish. The OS remembers the connected sensor in RAM. A later authorized read for that same address can restore the link. Turning Bluetooth off, disconnecting, starting a scan or selecting another device cancels that restoration. A display wake by itself leaves Bluetooth off. See the [sensor checks](sdk.md).

### Checking standby on battery

Disconnect the USB data cable after closing the shell. Leave Home visible for two minutes with the clock set. A crescent moon appears beside Wi-Fi when the radios are parked for standby. It stays there across display-only timer wakes. A touch, USB activity or network wake clears it. Fullscreen slides have no status bar and keep the entire image. The moon reflects Mintley's standby state, including preparation for light sleep.

Check that the minute changes, briefly touch and release a zone on the **touchbar**, then tap again to navigate. Repeat after another 40 seconds without input. Open **Device status** to check Wi-Fi reconnection and the battery reading. For explicit sleep, open Focus Timer, hold center and release it, then use a fresh touch to wake. Double-tap right to leave Focus Timer.

Record missed touches, stale time or a missing connection separately. The visible behavior alone cannot establish power consumption or prove that the processor entered light sleep. See the [candidate record](overhaul.md#hardware-observations) for completed and outstanding checks.

### Checking the Clock and navigation bar

1. Choose **Settings → Time format** on page two. Switch to 12-hour time and compare the AM or PM label on Home, in Clock and in the Settings status bar. Check that the labels below the divider line up with the three sections of the touchbar. Restore your preferred format.
2. In Clock, select **Alarms** and swipe to an unused alarm. Note the original time. Set the alarm a minute or two ahead, then return to Home. On the X the screen should flash when the alarm fires and again about every five seconds. Tap left to check a five-minute snooze or right to dismiss. After dismissal the daily alarm is still enabled. Restore the original time and hold left on the Alarms tab to turn that alarm off.
3. Start the ten-second timer and pause and resume it. Check for residual ink around the numbers and controls. The timer should flash only once at completion. Dismiss it with a right tap.

## Windows USB shell

Boot Mintley with a USB data cable. Run this from the repository root in PowerShell, replacing COM3 if Windows assigned a different port.

```powershell
$python = ".\target\esp-tools\windows\Scripts\python.exe"
& $python -B firmware/tools/usb_shell.py --port COM3
```

If the local tools were removed, rebuild the environment once with `py -3 -m venv .\target\esp-tools\windows` and `& $python -m pip install esptool==5.7.0`. The latter also installs pySerial.

The client opens the S3 USB Serial/JTAG interface at 115200 baud, 8N1 with reset lines deasserted, and sends `~shell` followed by Enter. UART0 belongs to the C5. This is a **trusted local admin console** without an SSH login. Keep physical access private. At `mintley>`, try `pwd`, `ls /` or `apps list`. The [shell](filesystem.md) accepts 255 bytes per command and up to 16 KiB of output. It closes after 120 seconds without input. Enter `~shell` again to reconnect. Use `exit` then Ctrl+] to release the port.

Mintley reserves one 32 KiB shell task before starting Wi-Fi. It waits for a connection without polling or keeping the board awake. The board and shell take turns owning the USB input. Each new session starts in `/home` with empty history. Losing the USB host ends the session once input has been idle for a second.

To check reconnections on the running X, close other serial clients and run `& $python -B tests/firmware/smoke-usb.py --port COM3`. This opens and exits three sessions, including a command pasted with the opening handshake. It leaves files and settings alone.

Add `--services` to check the catalog for one native Clock entry, the current link and station address if available, and cancellation of an empty `passwd` prompt. Use `--require-online` to run these checks and fail if either the link or station IPv4 is missing. This confirms an assigned address only. The check suppresses network details. See [the SSH setup and recovery flow](filesystem.md#changing-the-ssh-password).

Add `--ble-scan` to check that the Bluetooth scan finishes. This reports the result count without displaying names or addresses. An empty scan is valid. Connecting to a peripheral and testing its permission scope are separate checks.

Set **Hostname** in Settings to change the name Mintley uses over Wi-Fi and Bluetooth. The default on the X is **TRMNL X Mintley**. Wi-Fi uses lower-case letters and hyphens, so the default appears on the network as `trmnl-x-mintley`. The updated name is sent at the next Wi-Fi connection.

### Pairing over Bluetooth LE

Open **Settings → Bluetooth LE → Pair a device** to open a 60-second pairing window. Select the X from the other device. The phone's Bluetooth settings decide which accessories to list. If the X is missing there, use a BLE app that supports pairing. A scanner can show the X's name before either device approves pairing. Compare the six digits on both devices and choose **Pair** on each only if the codes match. The initial link carries the pairing exchange and public device metadata. Mintley reports a connection only after it authenticates the link and verifies the saved pairing. **Cancel** or a timeout closes the window. Later connections use the saved pairing during an explicitly opened window. Disconnect first, then confirm **Forget Bluetooth pairings** to remove saved Bluetooth trust. [Bluetooth LE Secure Connections Numeric Comparison](https://www.bluetooth.com/wp-content/uploads/Files/Specification/HTML/Core_v7.0/out/en/host/securitymanager-sm--specification.html)

When scanning from the X, a phone's name appears only if the phone includes it in a Bluetooth LE advertisement or scan response. The phone can initiate pairing with the X while its own name is absent from the X's scan. On Android, a BLE advertiser can send the phone's name explicitly. In [nRF Connect](https://github.com/nordicsemi/Android-nRF-Connect/blob/main/documentation/README.md#advertiser), add **Complete Local Name** to an advertising packet and start it before scanning from the X.

For offline [package installation](packages.md) close the serial client and run `& $python -B firmware/tools/usb_install.py --port COM3 demo .\demo.pkg`. This writes an app through the running OS. It does not enter the bootloader. The opt-in [signed-app test](../tests/firmware/signed-usb.py) changes the live app catalog temporarily and needs separate authorization. It creates two random fixture IDs, verifies signed updates and removes its own fixtures. Keep the board attached for cleanup.

Only one client can open COM3. Close other monitors on access errors. If the device is awake but writes time out, unplug the PC end of the data cable for five seconds and reconnect it. The shell is unavailable while the ROM loader is running.

## Updating Mintley or restoring stock

The first installation on this X replaced both stock OTA slots and stock files. Its complete original 16 MiB image was verified against the device and saved **before** installation. [The backup tool](../firmware/tools/stock_backup.py) binds the image to the chip, verifies its SHA-256 and encrypts it with Windows DPAPI for the current Windows user. Keep the private `recovery/trmnl-x-*.dpapi` file and a separate protected copy. Keep access to that Windows profile. The file is ignored by Git and lives outside `target`. Running the backup tool on Mintley cannot recreate the original stock contents.

1. At the shell, enter `reboot bootloader` and release the port with Ctrl+]. Alternatively, choose **Settings → System → Enter flash mode → Restart**, or send `~flash-mode` at the raw console after exiting the shell. If the ROM does not respond, use the [X dock gesture](https://help.trmnl.com/en/articles/11936721-put-your-trmnl-in-flashing-mode) with USB connected. Hover the flat side toward the back from bottom left to center over 2–3 seconds, then reseat it on the pins.
2. Run the desired dry run below. The [tool](../firmware/tools/device_flash.py) checks the MCU, flash size, protection state, backup identity and original bootloader. When more than one backup exists, specify the matching file with `--backup`. The dry run connects to the ROM and loads a RAM stub without writing flash.
3. For an update, use the second line only after the first succeeds. Keep the cable connected until readback verifies and the X restarts. The e-paper instructions stay static while the ROM owns the device. Live transfer progress appears in the PC terminal.

```powershell
& $python -B firmware/tools/device_flash.py update --port COM3 --usb-reset
& $python -B firmware/tools/device_flash.py update --port COM3 --usb-reset --apply
```

An update checks the installed partition table and writes only the application at `0x10000`. Before rebooting, it verifies the application readback and compares bootloader-calculated checksums of the regions before and after the entire slot. This includes settings and the 9 MiB filesystem. The tool does not log the data or these checksums. If power fails during a write, re-enter the ROM and repeat the verified update. The layout has a single app slot.

For a **stock restore dry run** use the following command separately.

```powershell
& $python -B firmware/tools/device_flash.py restore --port COM3 --usb-reset
```

Append `--apply` only to deliberately replace Mintley, its settings and files with the backed-up state. Restore writes the stock data and firmware first, the table at `0x8000` last, then checks the entire 16 MiB against the original. The round trip is tested on synthetic flash. A physical rollback has not been performed. See also [TRMNL's manual recovery guide](https://help.trmnl.com/en/articles/10271569-manually-flash-firmware).

## Evidence and recovery checklist

The host tests cover register decoding, gestures, the voltage curve, timer deadlines, sleep scheduling, display packing and redraw decisions. The [stock extraction tests](touch-hardware.md) compare register settings and waveform endpoints with the pinned sources. The emulator tests exercise ESP-IDF, the app runtime, persisted settings and virtual radios. The emulator has no physical panel, touch controller, gauge or C5.

For a new unit, before the first installation:

1. Record the exact PCB, display part, power requirements, S3 flash and PSRAM sizes, C5 firmware and stock partition layout. Check them against the [stock X configuration](https://github.com/usetrmnl/trmnl-firmware/blob/v1.8.18/platformio.ini#L456-L493) and [panel details](display-hardware.md). Stop on a mismatch.
2. Follow the X-specific [dock and boot mode guide](https://help.trmnl.com/en/articles/11936721-put-your-trmnl-in-flashing-mode). Verify ROM loader access separately from Windows detecting a serial interface. Obtain the matching official recovery image, verify its integrity, review [stock restoration](https://help.trmnl.com/en/articles/10271569-manually-flash-firmware) and confirm backup and restore coverage for device-specific data. Keep a protected copy outside the repository. Check flash protection and encryption status before planning a restore.
3. Record stock association on separate 2.4 and 5 GHz networks, plus idle and sleep current, wake behavior, battery readings and display behavior with USB disconnected. Get explicit permission for a hardware test after reviewing the restore plan and partition differences.

During an authorized bring-up, check panel rails, refresh timing, missed touch events during refresh, Wi-Fi reconnection, TLS, BLE, clock retention, heap and stack headroom under load, and repeated touch and timer wakes. Compare measurements with stock before using the device unattended.
