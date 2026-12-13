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
- [The driver build script](../src/firmware/stock.rs) extracts the
  [stock nine-pass grayscale table](https://github.com/usetrmnl/trmnl-firmware/blob/4ffa33acbe317e559aa50ee505ffa5fe4ed0272d/src/display.cpp#L100-L117)
  from the verified archive into Cargo's build directory. The X sets
  three partial and full monochrome passes and uses this separate
  calibration for 16 grays. The build rejects an unexpected table shape
  or a drive code outside the range 0–2.

## Refresh and power

[Panel](../src/drivers/esp/panel.rs) opens once per boot after I²C0
on GPIO39/40 is available. FastEPD owns the frame in PSRAM. Even pixels
occupy the high nibble, black is 0 and white is 15. The driver applies
mirroring at scanout. The packed frame uses 1,314,144 bytes and FastEPD
also reserves 657,072 bytes of scratch space, a DMA line buffer and
lookup tables. Mintley keeps the last packed frame in another 1,314,144 bytes of PSRAM.

The [refresh policy](../src/drivers/display.rs) compares completed frames byte for byte. It skips duplicates. While navigating, the [mask generator](../src/drivers/display/gray4.rs) compares the old and new frames as monochrome planes. FastEPD's `bbepPartialUpdate` scans all rows with three drive passes and a neutral pass. Only changed bits receive a transition. This avoids a visible seam where a clipped row update used to stop. A status-only tick also uses this path and does not schedule a cleanup by itself.

The [touch reader](../src/os/esp/board/touch.rs) keeps sampling during panel transfers. The [navigation scheduler](../src/os/navigation.rs) batches closely spaced input for 20 ms, up to 80 ms with active contact. After 2.5 seconds without navigation, or 5 seconds on the keyboard, one slow clear and the stock nine-pass table restore all 16 gray levels. Initial and periodic full updates also use a slow clear. Other full updates use a fast clear. This follows the [stock X menu's use of partial selection updates](https://github.com/usetrmnl/trmnl-firmware/blob/43ee9a292923acfb495c10daf73bed05442414e5/src/menu.cpp#L204-L251) with Mintley's own timed return to grayscale.

The [simulator](../src/simulator/peripherals/epaper.rs) uses the same decisions, masks and pass counts. It approximates each pass at 32 ms, keeps only the newest waiting frame and excludes the touchbar from panel flashes. It cannot predict physical ghosting or temperature-dependent response.

[Power control](../src/drivers/esp/panel/power.rs) shares FastEPD's
expander state and serializes display and ESP32-C5 operations. The
[pinned power routine](https://github.com/bitbank2/FastEPD/blob/9a84c35e52849f9f22d2a7ad5231ef501be49e04/src/FastEPD.inl#L808-L872)
waits indefinitely on expander pin 14. Mintley performs the same startup
sequence in Rust with checked register transactions and a limit of 400
polls at each power-good step. It calls the upstream shutdown path on
failure and checks the expander output latch after refresh. Light sleep
keeps the LCD peripheral and frame allocated. A latch check does not
measure the rails.

## Validation boundary

Run `cargo test display::` for packed pixels, clipping,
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
