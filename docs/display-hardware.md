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
  from the verified archive into Cargo's build directory. Mintley uses
  this calibration for 16 grays. The build rejects an unexpected table shape
  or a drive code outside the range 0–2.

## Refresh and power

[Panel](../src/drivers/esp/panel.rs) opens once per boot after I²C0
on GPIO39/40 is available. FastEPD owns the frame in PSRAM. Even pixels
occupy the high nibble, black is 0 and white is 15. The driver applies
mirroring at scanout. The packed frame uses 1,314,144 bytes and FastEPD
also reserves 657,072 bytes of scratch space. Mintley keeps the last packed frame in another 1,314,144 bytes of PSRAM.

The [Rust encoder](../src/drivers/display/scan.rs) uses two bits per pixel in mirrored X order. Codes 0, 1 and 2 mean neutral, darken and lighten. A partial update writes drive bytes directly into scratch space. The [scan driver](../src/drivers/esp/panel/scanout.rs) clocks every row, including neutral rows, to keep the gate position correct. Each DMA row holds 468 data bytes and its own 44 zero padding bytes. The [LCD binding](../firmware/dependencies/fastepd/include/mintley_fastepd.h) uses the pinned gate strobes and completion callback. It checks each submission and bounds the wait for completion. The final row completes before the next gate start or power-down.

The [refresh policy](../src/drivers/display.rs) compares completed frames byte for byte and skips ordinary duplicates. For ordinary small edits the [mask generator](../src/drivers/display/gray4.rs) selects pixels for three or eight differential passes and a neutral pass. Adding ink to the status bar alone takes three passes. Removing any ink there takes eight, even if a neighboring digit darkens in the same byte. Neither schedules a later flash.

[Home](../src/ui/home.slint), Apps and Settings lists use the same [focus marker](../src/ui/theme.slint). It is a 20 × 40 monochrome arrow. Each move between otherwise unchanged items turns 420 pixels white and 420 black. Unchanged Slint models stay bound, so moving focus does not invalidate the entire list. The compositor checks for scene and page changes first. For a marker move the driver checks for at most 1,024 black-to-white or white-to-black transitions. It draws the new arrow and erases the old one together for three passes. Five extra passes drive only the 420 pixels changing from black to white. The [row encoder](../src/drivers/display/scan.rs) masks out the dark drive lanes, with no expansion into the surrounding white background. One neutral scan finishes the move. No idle refresh is scheduled and the periodic widget count stays unchanged. Gray changes or larger edits in the same frame use the live widget policy. A pending full cleanup still takes precedence.

The first three passes follow the [TRMNL X v1.8.21 menu](https://github.com/usetrmnl/trmnl-firmware/blob/v1.8.21/src/menu.cpp#L199-L269), which moves an arrow using a one-bit difference and clears between menu screens. The [X setup](https://github.com/usetrmnl/trmnl-firmware/blob/v1.8.21/src/display.cpp#L223-L238) chooses three partial passes. The [stock driver](https://github.com/bitbank2/FastEPD/blob/d0abaf078d79cfc560d1a6e550fcc17dc939a5cf/src/FastEPD.inl#L3729-L3767) follows those with one neutral scan. Mintley keeps its Gray4 framebuffer. Eight total erase passes made the old arrow nearly invisible in a physical Settings check. [Verification record](overhaul.md#eighteenth-candidate)

The Wi-Fi keyboard inverts an entire key including its label. In preview it takes eight differential passes for changes of at most 1/24 of the panel. After five seconds of quiet the driver restores each vacated key with a [regional grayscale refresh](../src/drivers/display/regions.rs). Reversing direction removes the newly selected key from the list. A page change, slide or alert consumes the queued cleanup.

The driver finds the largest continuous band of black or near-black pixels erased to white in each move. It splits at blank columns so unrelated digits and inverted key labels do not join two controls. The rectangle includes two lines above and below the control and four pixels on each side, aligned out to four-pixel bus groups. The [scan encoder](../src/drivers/display/scan.rs) fills a mirrored enable map in existing scratch storage. It applies the same map to both dark and light phases and all nine gray passes. This restores all shades inside each old control while keeping other pixels neutral. Two separated keys keep separate rectangles. As with other updates, the driver still clocks every row, so reducing the visible flash does not imply a shorter transfer.

Two masked dark/white cycles tracing only the border left hairlines on the X. Extending just the final white erase eight pixels beyond each side of the six-pixel outline left a 22-pixel light band. A whole-panel idle clean removed the residue. Applying the same 43 scans inside a single tile kept the rest of the screen steady but left a visible outline on the X. Ordinary navigation now avoids drawing the moving rectangle. In physical testing the owner saw less residual ink with the three-pass arrow than with the eight-pass bar, but a faint arrow remained. See the [board results](overhaul.md). The [stock maintenance wipe](https://github.com/usetrmnl/trmnl-firmware/blob/4ffa33acbe317e559aa50ee505ffa5fe4ed0272d/src/display.cpp#L658-L682) runs 100 slow updates on the parallel panel. Mintley never invokes this for navigation.

Home's anchored clock digits can change gray edge pixels every minute. The original black-or-white test rejected these pixels and triggered a full flash. A same-day widget tick now receives a separate hint. If at most 1/24 of the frame changed, the driver uses an eight-pass differential mask for the changed text, including its antialiased edges. Repeated small ticks never schedule a full cleanup. A larger change, a scene change or a separate edit already due for cleanup can still require a quality pass. The same rule covers visible countdown and stopwatch ticks. The panel retains the Slint model for the digits. Replacing that model every second previously rasterized 2,543,104 pixels per countdown tick before the panel diff. Updating only changed rows in the model rasterizes 97,200 pixels for one numeral or 194,400 for two. The stopwatch test also keeps a lap visible during a one-digit change. These counts measure work sent to the software draw target. The physical transfer still scans the panel. Erasing the standby moon uses the stronger mask even if the status bar gains new ink in the same update. Untouched pixels remain neutral.

Every new Clock alert requests a fast clear and cancels queued preview cleanup. Daily alarms request the same clear every five seconds until snoozed or dismissed, even with identical pixels. A finished timer stays visible after one clear. Ordinary ticks and app reports do not repaint a visible alert. After dismissal the previous screen uses its normal entry policy. The [retained test](../tests/ui/retained.rs) covers 09:59 rolling to 10:00, the AM/PM changes at noon and midnight, nine countdown steps, timer completion and repeated alarm flashes. Test the actual panel for residual ink.

The [compositor](../src/ui/mod.rs) requests an immediate slow clear and nine grayscale passes on a scene change. This includes switching apps, returning to Apps or Home, entering TRMNL and dismissing alerts. It also checks for layout changes within a shared surface, including Clock tabs, Home and Apps pages, Settings pages, entering or leaving the keyboard and changes between a notice and a slide. A sparse page may change only a small fraction of pixels. Counting those pixels alone cannot detect an app switch. A pending navigation cleanup is consumed by that clear. This explicit request takes priority over preview and duplicate suppression. If the first slide arrives after a placeholder has already been displayed, it gets its own slow clear. Every changed bitmap, including a manual playlist skip or an automatic update on the same player screen, gets two black/white cycles and the full nine-pass grayscale waveform. The player skips byte-identical repeats. In windowed mode a clock-only change above the image stays partial. Fullscreen slides own the top rows too.

The [retained panel test](../tests/ui/retained.rs) covers a separate source of stale pixels. Slint does not track the pixels painted by the bitmap compositor. When a text notice replaces a slide, the full backing rectangle must be repainted before sending the new frame. The test compares the result to the original notice byte for byte in windowed and fullscreen playback.

Within a stable text layout, the driver limits partial updates to 1/24 of the panel. Small binary edits outside focus navigation use three passes. Antialiased labels use eight passes and a screen-anchored threshold pattern that preserves light dividers. Each changed pixel is driven toward its target even if the old and new shades land on the same side of the threshold. A larger text or widget change gets an immediate slow clear. The retained test compares Apps byte for byte before and after Clock and checks that a center hold triggers the clean even during preview. Starting the ten-second preset changed 10,164 pixels at native resolution with no delayed cleanup.

The Device status meters use a stationary outline with a white interior. When a reading falls, the vacated fill receives a white erase in every changed lane. The retained test covers a shrinking bar and clearing its remaining fill at zero.

The 24th small non-selection text or ink edit queues a quality pass. An idle period runs that pass, or the next changed text, widget or scene frame can consume it immediately. These thresholds are initial tuning values. Full-width electrical scans still occur, even though unchanged pixels receive no transition.

The [touch reader](../src/os/esp/board/touch.rs) keeps sampling during panel transfers. The [navigation scheduler](../src/os/navigation.rs) batches closely spaced input for 20 ms, up to 80 ms with active contact. When a full cleanup is pending, 2.5 seconds without navigation, or 5 seconds on the keyboard, triggers one slow clear and the stock nine-pass table. Initial and periodic full updates also use a slow clear. Other full updates use a fast clear. This follows the [stock X menu's use of partial selection updates](https://github.com/usetrmnl/trmnl-firmware/blob/43ee9a292923acfb495c10daf73bed05442414e5/src/menu.cpp#L204-L251) with Mintley's own timed return to grayscale.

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

Run `cargo test --locked -p mintley-hal display::` and `cargo test --locked -p mintley --test panel --test retained --all-features` for packed pixels, clipping,
refresh cadence and duplicate suppression. The ESP build script tests
also check the grayscale endpoints against the pinned source. A build or
simulator run cannot verify panel timing, pin wiring or sleep current.

For the focus regression, move right across Home through Apps and Device
status to Settings. Pause for five seconds and then move left once. The
small black arrow should move immediately, leaving no border or delayed
flash. Repeat between app titles and from Wi-Fi to Bluetooth LE in
Settings. Verify that the thin gray rules between rows stay unchanged.
Check the old marker position for residual ink. To compare settings without
reflashing, close the shell and send `~marker-erase 5` followed by a newline
on the local X USB console. Valid counts are 3 through 8. The reply confirms
the total white pass count. Three reproduces the previous behavior. The
setting survives a panel transfer error and resets to five on reboot. Reopen
the same menu for a clean starting frame between trials. Compare three and
five under the same lighting. More white drive can leave a pale silhouette.

Opening Clock and returning to Apps should clear the entire prior page immediately.

For the playlist regression, alternate two high-contrast slides. Check a
manual skip and a scheduled update in both windowed and fullscreen modes.
Look at the margins and any pale region that replaced dark text. Expect a
full clean on a changed slide and no repeat flash on an identical report.

After separate authorization and recovery preflight, check the physical
X with a labeled corner pattern and all 16 levels. Verify the first and
last rows, left-to-right orientation, clear cadence and ghosting after
repeated edits. Measure the panel rails after refresh, compare sleep
current with stock, and check wake, touch, gauge and C5 operation across
consecutive sleep cycles. The upstream LCD initialization still uses
IDF fatal checks. A failed board bring-up can reset the processor.
