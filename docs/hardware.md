# TRMNL X Gen 1 Developer Edition

Mintley has two ESP32-S3 builds. The simulator expects a host for input, time and presentation. The board build runs [the OS session, input loop and renderer](../src/os/esp/board.rs) on the S3 itself. It can start without USB, Wi-Fi or a server.

**The board image is experimental. No physical unit has been flashed or validated with this build.** A successful build establishes that the drivers link together. An isolated emulator boot of the board image reached ESP-IDF, initialized PSRAM and entered the application. The emulator lacks the physical touch controller and panel.

## Build without touching the device

Use the [Linux or WSL toolchain](../README.md#esp32-s3-emulator) from the project root. Keep separate Cargo target directories for the two configurations if you override `CARGO_TARGET_DIR`.

```bash
bash firmware/build.sh --board
gzip -t target/trmnl-x/mintley-app.bin.gz
```

The script verifies the [pinned stock source and FastEPD](../firmware/STOCK-DRIVERS.md), generates target bindings with `esp-idf-sys`, and runs `espflash save-image` offline. It produces `mintley.elf`, the application image `mintley-app.bin`, and a compressed copy for distribution in `target/trmnl-x/`. The board executes the uncompressed binary. The gzip file is a download artifact. There is no OTA installer in this build.

The [development partition table](../firmware/partitions.trmnl-x.csv) assumes 16 MiB flash, a 6 MiB factory slot at `0x10000` and 9 MiB of wear-leveled FAT at `0x610000`. The app checks the FAT partition geometry before starting its storage services. It only permits automatic formatting on an erased partition. The board artifact lacks a bootloader and partition table. The board uses safe 512-byte wear-leveling sectors so compressed modules and launchers can occupy less space. This trades more flash operations for less slack and smaller FAT buffers. The simulator retains its 4096-byte volume format. **Neither the board app nor the merged simulator image is a stock upgrade or a recovery image.**

## Operation

- [Display](display-hardware.md) uses the upstream FastEPD TRMNL X configuration, the stock nine-pass table and a 1872×1404 four-bit frame. The OS owns drawing. Slint uses a shared signed-distance-field font atlas to avoid embedding a bitmap set for every size.
- [Touch and battery](touch-hardware.md) share I²C. The IQS323 provides a one-dimensional slider plus channel states. The fuel gauge is read without changing its calibration. Missing readings stay unknown.
- [Wi-Fi](modem.md) uses the ESP32-C5 over UART0 for 5 GHz and the ESP32-S3 for 2.4 GHz. The C5 path supports outbound requests. Use the S3 network for incoming SSH. Rejoin Wi-Fi after a cold boot.
- The [USB Serial/JTAG console](../src/os/esp/board/setup.rs) is optional. A line containing `@<Unix milliseconds> <signed UTC offset in minutes>` sets system time. Only the offset is stored in NVS. A cold start without valid time shows an unset clock. Set time before checking TLS, scheduled updates or timer persistence across power loss. There is no automatic timezone adjustment.
- After 30 seconds idle, [the scheduler](../src/os/power.rs) requests light sleep until touch, the next minute, or an earlier timer refresh. It waits for the bar to be released and for SSH to stop. The panel powers down, the sensor switches to event mode, and the radio service prepares for sleep. Wake restores scanning and requests reconnection of a previously selected Wi-Fi link. A wake touch is consumed until release. This retains RAM and uses periodic timer wakes. Stock deep sleep, wake-stub behavior and battery life remain unverified.

## Evidence and recovery checklist

The host tests cover register decoding, gestures, the voltage curve, timer deadlines, sleep scheduling, display packing and redraw decisions. The [stock extraction tests](touch-hardware.md) compare register settings and waveform endpoints with the pinned sources. The emulator tests exercise ESP-IDF, the app runtime, persisted settings and virtual radios. The emulator has no physical panel, touch controller, gauge or C5.

Before authorizing any write to a particular unit:

1. Record the exact PCB, display part, power requirements, S3 flash and PSRAM sizes, C5 firmware and stock partition layout. Check them against the [stock X configuration](https://github.com/usetrmnl/trmnl-firmware/blob/v1.8.18/platformio.ini#L456-L493) and [panel details](display-hardware.md). Stop on a mismatch.
2. Follow the X-specific [dock and boot mode guide](https://help.trmnl.com/en/articles/11936721-put-your-trmnl-in-flashing-mode). Verify ROM loader access separately from Windows detecting a serial interface. Obtain the matching official recovery image, verify its integrity, review [stock restoration](https://help.trmnl.com/en/articles/10271569-manually-flash-firmware) and confirm backup and restore coverage for device-specific data. Keep backups private and outside the repository. Check flash protection and encryption status before planning a restore.
3. Record stock association on separate 2.4 and 5 GHz networks, plus idle and sleep current, wake behavior, battery readings and display behavior with USB disconnected. Get explicit permission for a hardware test after reviewing the restore plan and partition differences.

During an authorized bring-up, check panel rails, refresh timing, missed touch events during refresh, Wi-Fi reconnection, TLS, BLE, clock retention, heap and stack headroom under load, and repeated touch and timer wakes. Compare measurements with stock before using the device unattended.
