# Mintley

[![Firmware build](https://github.com/ShadowNineX/Mintley/actions/workflows/firmware.yml/badge.svg?branch=main)](https://github.com/ShadowNineX/Mintley/actions/workflows/firmware.yml)

Mintley is a Rust operating system for the **TRMNL X Gen 1 Developer Edition**, built on ESP-IDF and FreeRTOS. It brings a customizable Home screen, a native Clock with alarms and timers, synced TRMNL playlists, and signed apps with scoped permissions to the 1872 × 1404 e-paper display.

[Download firmware](#download-firmware) · [Build from source](#build-from-source) · [Flash the X](#flash-the-x) · [Restore stock](#restore-stock-firmware) · [Try the simulator](#desktop-simulator)

<img src="docs/images/home.png" width="680" alt="Mintley Home showing the clock, calendar, TRMNL, Apps, Device status and Settings">

## Download firmware

Sign in to GitHub and open the latest successful run on `main` under [Actions → Firmware](https://github.com/ShadowNineX/Mintley/actions/workflows/firmware.yml?query=branch%3Amain+is%3Asuccess). Download **mintley-trmnl-x** from **Artifacts**. Extract the ZIP into `target/trmnl-x/` in your Mintley checkout. Both binary files should be directly inside that directory.

| File | Purpose |
| --- | --- |
| `mintley-app.bin` | Standalone firmware for the TRMNL X |
| `partition-table.bin` | Mintley’s partition table for first installation and layout verification |
| `SHA256SUMS` | SHA-256 checksums for both binaries |

Compare the output of `Get-FileHash target/trmnl-x/mintley-app.bin, target/trmnl-x/partition-table.bin` in PowerShell with `SHA256SUMS` before flashing. Use the Mintley USB tools to keep the original bootloader. The stock restore and emulator each use a different image.

## Build from source

Use Ubuntu or WSL with [Rust installed through rustup](https://www.rust-lang.org/tools/install). From a Linux shell, install the host prerequisites and the ESP32-S3 toolchain. The build downloads ESP-IDF v5.5.2 and verifies the archives for its pinned driver and runtime dependencies.

```bash
sudo apt-get update
sudo apt-get install -y bison build-essential cmake curl flex git gperf \
  libclang-dev libffi-dev libfontconfig1-dev libssl-dev libudev-dev \
  libusb-1.0-0 ninja-build pkg-config python3-venv

cargo +stable install espup --locked --version 0.19.0
espup install --targets esp32s3 --toolchain-version 1.97.0.0
source "$HOME/export-esp.sh"
cargo +stable install ldproxy --locked --version 0.3.4
cargo +stable install espflash --locked --version 4.4.0

git clone https://github.com/ShadowNineX/Mintley.git
cd Mintley
bash firmware/build.sh --board
```

The board build writes `mintley-app.bin` and `partition-table.bin` to `target/trmnl-x/`. Its additional outputs include a debug ELF and a compressed copy of the app. Use the two uncompressed `.bin` files for the USB tool. [Rust on ESP toolchain guide](https://docs.espressif.com/projects/rust/book/getting-started/toolchain.html)

## Flash the X

> [!IMPORTANT]
> Hardware verification covers the TRMNL X Gen 1 Developer Edition with an ESP32-S3 and 16 MiB flash. First installation replaces the stock layout and erases stock settings and files. Make a full stock backup before installing. [Hardware and recovery checklist](docs/hardware.md#evidence-and-recovery-checklist)

Use **Windows PowerShell** and Python 3.11 or newer for flashing and recovery. The recovery file is encrypted for the Windows user that creates it. From the repository root, set up the tools and replace `COM3` with your X’s port.

```powershell
py -3 -m venv .\target\esp-tools\windows
$python = '.\target\esp-tools\windows\Scripts\python.exe'
& $python -m pip install esptool==5.7.0
$port = 'COM3'
```

Connect the dock with a USB data cable, close serial clients, and put the X in flash mode. From Mintley, use **Settings → System → Enter flash mode → Restart**. On stock firmware or an unresponsive X, use the dock gesture. [TRMNL X flash mode guide](https://help.trmnl.com/en/articles/11936721-put-your-trmnl-in-flashing-mode)

### First install

With stock firmware still installed and the X in flash mode, make the backup and dry-run the install.

```powershell
& $python -B firmware/tools/stock_backup.py --port $port
& $python -B firmware/tools/device_flash.py install --port $port
```

Save the verified `recovery/trmnl-x-*.dpapi` file and a separate protected copy. After the dry run succeeds, apply the install and keep USB connected through readback and reboot.

```powershell
& $python -B firmware/tools/device_flash.py install --port $port --apply
```

### Update Mintley

Put the new pair of binaries in `target/trmnl-x/` and enter flash mode again. Run the first command to check the board and backup. Run the second after it succeeds. This updates only the app slot and verifies the regions that hold settings and files.

```powershell
& $python -B firmware/tools/device_flash.py update --port $port
& $python -B firmware/tools/device_flash.py update --port $port --apply
```

## Restore stock firmware

Use the original backup for this exact X and the Windows user that created it. Restoring replaces Mintley, including its settings and files, with the original flash contents. Enter flash mode and use your actual backup path. Run the second command only after the dry run succeeds.

```powershell
$backup = '.\recovery\trmnl-x-YYYYMMDDTHHMMSSZ.dpapi'
& $python -B firmware/tools/device_flash.py restore --port $port --backup $backup
& $python -B firmware/tools/device_flash.py restore --port $port --backup $backup --apply
```

The restore verifies the full flash against the backup before restarting. The round trip is tested on simulated flash. Physical rollback still needs verification. If you have no original backup, follow the vendor’s recovery instructions for your exact model. [TRMNL stock recovery guide](https://help.trmnl.com/en/articles/10271569-manually-flash-firmware)

## Desktop simulator

Use Rust 1.95 or newer on the desktop host to open the native preview without a device or firmware image.

```bash
cargo run -p mintley-simulator --locked -- --native
```

### ESP32-S3 emulator

To run the ESP firmware with virtual hardware, install Espressif’s `esp-emu` v1.4.0 and set up the ESP toolchain above. In Linux or WSL, build the emulator image from the repository root.

```bash
bash firmware/build.sh
```

Then run `cargo run -p mintley-simulator --locked` on your desktop host. On Windows, keep the desktop window in Windows and the ESP tools in WSL. The emulator image is `target/esp32s3/mintley.bin`. [Espressif emulator setup](https://github.com/espressif/esp-emulator/blob/v1.4.0/docs/guides/GETTING-STARTED.md)

## Documentation

- [Home, Clock, Wi-Fi, Bluetooth, and SSH](docs/using-mintley.md)
- [Touchbar gestures](docs/touchbar.md) and [TRMNL playlists](docs/trmnl.md)
- [Hardware, USB console, and recovery](docs/hardware.md)
- [App platform and permissions](docs/app-platform.md), [Rust SDK](docs/sdk.md), and [signed packages](docs/packages.md)
- [Development, architecture, and tests](docs/development.md)
