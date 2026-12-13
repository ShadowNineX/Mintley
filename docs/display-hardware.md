# TRMNL X display bring-up

The `trmnl-x` build gives the OS compositor a single `embedded-graphics`
`Gray4` target. Apps have no panel handle. The simulator keeps its own
presentation backend and uses the same OS screens.

## What goes into the build

- [Stock v1.8.18 board definition](https://github.com/usetrmnl/trmnl-firmware/blob/v1.8.18/platformio.ini#L456-L493)
  pins FastEPD. The
  [pinned X panel entry](https://github.com/bitbank2/FastEPD/blob/9a84c35e52849f9f22d2a7ad5231ef501be49e04/src/FastEPD.inl#L230-L231)
  selects 1872 × 1404, a 16-bit parallel bus at 26,666,666 Hz,
  X mirroring and −1100 mV VCOM. Those are source values. Verify the
  fitted panel and its electrical requirements before enabling it.
- [The IDF component](../firmware/dependencies/fastepd/CMakeLists.txt)
  compiles the pinned upstream header's C implementation once. The
  `esp-idf-sys` bindgen input uses the same includes. No Arduino core,
  hand-maintained ABI declarations or vendored driver sources are needed.
- [The driver build script](../src/drivers/esp/build.rs) extracts the
  [stock nine-pass grayscale table](https://github.com/usetrmnl/trmnl-firmware/blob/4ffa33acbe317e559aa50ee505ffa5fe4ed0272d/src/display.cpp#L100-L117)
  from the verified archive into Cargo's build directory. The X sets
  three partial and full monochrome passes and uses this separate
  calibration for 16 grays. The build rejects an unexpected table shape
  or a drive code outside the range 0–2.

## Refresh and power

[Panel](../src/drivers/esp/src/panel.rs) opens once per boot after I²C0
on GPIO39/40 is available. FastEPD owns the frame in PSRAM. Even pixels
occupy the high nibble, black is 0 and white is 15. The driver applies
mirroring at scanout. The packed frame uses 1,314,144 bytes and FastEPD
also reserves 657,072 bytes of scratch space, a DMA line buffer and
lookup tables. Mintley preallocates two sets of row checksums, 11,232 bytes
in total.

Mintley compares CRC32 values for the completed rows. Identical frames
skip refresh. A changed scene uses the whole panel. For smaller edits,
the X backend clips the grayscale waveform to the affected rows, with
a minimum of two rows. The first update and every eighth update after it
use a full slow clear. Other updates use a fast clear. FastEPD's
differential update would treat part of the 4-bit frame as a previous
plane, so this backend uses `bbepFullUpdate` with an optional rectangle.
The simulator's partial refresh effect is an approximation.

[Power control](../src/drivers/esp/src/panel/power.rs) shares FastEPD's
expander state and serializes display and ESP32-C5 operations. The
[pinned power routine](https://github.com/bitbank2/FastEPD/blob/9a84c35e52849f9f22d2a7ad5231ef501be49e04/src/FastEPD.inl#L808-L872)
waits indefinitely on expander pin 14. Mintley performs the same startup
sequence in Rust with checked register transactions and a limit of 400
polls at each power-good step. It calls the upstream shutdown path on
failure and checks the expander output latch after refresh. Light sleep
keeps the LCD peripheral and frame allocated. A latch check does not
measure the rails.

## Validation boundary

Run `cargo test -p mintley-drivers display::` for packed pixels, clipping,
refresh cadence and duplicate suppression. The ESP build script tests
also check the grayscale endpoints against the pinned source. A build or
simulator run cannot verify panel timing, pin wiring or sleep current.

After separate authorization and recovery preflight, check the physical
X with a labeled corner pattern and all 16 levels. Verify the first and
last rows, left-to-right orientation, clear cadence and ghosting after
repeated edits. Measure the panel rails after refresh, compare sleep
current with stock, and check wake, touch, gauge and C5 operation across
consecutive sleep cycles. The upstream LCD initialization still uses
IDF fatal checks. A failed board bring-up can reset the processor.
