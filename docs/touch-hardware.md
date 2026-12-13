# TRMNL X touch and battery bring-up

The board build uses ESP-IDF's I²C master driver. Open the sensor before
FastEPD so that both use port 0 on SDA GPIO39 and SCL GPIO40. The board keeps
this bus for the whole boot. Each Rust device releases only its own handle.
The [stock pin map](https://github.com/usetrmnl/trmnl-firmware/blob/v1.8.18/include/config.h#L68-L74)
and [IQS323 task configuration](https://github.com/usetrmnl/trmnl-firmware/blob/v1.8.18/lib/trmnl_x/include/iqs323_task.h#L47-L55)
apply to the TRMNL X. Other models require their own wiring checks.

## Touch path

1. The board build reads the [pinned low-power settings](https://github.com/usetrmnl/trmnl-firmware/blob/v1.8.18/lib/IQS323/IQS323_config_LP.h)
   from the stock cache, then generates the twelve I²C packets in Cargo's
   output directory. Their order follows [IQS323::writeMM](https://github.com/usetrmnl/trmnl-firmware/blob/v1.8.18/lib/IQS323/IQS323.cpp#L1044-L1286).
   Only the setup byte at 0xe0 is written. The hardware ID is left alone.
2. The [Rust sensor](../src/drivers/esp/src/iqs323.rs) verifies product
   1106 or 1462 at 0x44, requests a software reset, applies the settings,
   acknowledges reset and waits up to five seconds for automatic tuning.
   Configuration gets at most three attempts. A retry uses the stock MCLR
   timing only after confirming the product and waiting for RDY to go high.
3. While awake, the host polls active-low RDY on GPIO3. One repeated-start
   read of six bytes at 0x10 returns status, gesture flags and the slider
   coordinate. The [shared decoder](../src/drivers/src/iqs323.rs) uses
   the three touch flags and one horizontal coordinate. A high RDY means
   no new sample. Reset or calibration flags cancel a gesture. See the
   [gesture table](touchbar.md) for chords, holds, swipes and flicks.
4. Before light sleep, the sensor switches to touch-event mode and the
   driver checks for active fingers or pending data. It enables low-level
   GPIO wake only for an idle strip. On return, including rejected sleep,
   the OS calls `resume()` to disarm the pin, capture a pending sample and
   restore streaming. This uses [ESP-IDF light sleep](https://docs.espressif.com/projects/esp-idf/en/v5.5.2/esp32s3/api-reference/system/sleep_modes.html#gpio-wakeup-light-sleep-only).
   The [stock deep-sleep wake stub](https://github.com/usetrmnl/trmnl-firmware/blob/v1.8.18/lib/trmnl_x/src/rtc_wake_stub_trmnl_x.cpp)
   runs on a different wake path. Power parity requires measurements.

## Battery

The [gauge reader](../src/drivers/esp/src/battery.rs) checks the BQ27427
battery-present flag at address 0x55 and reads millivolts. The percentage
uses the [stock voltage curve](https://github.com/usetrmnl/trmnl-firmware/blob/v1.8.18/src/battery/bq27427_battery.cpp)
selected by `BYPASS_BQ27427_SOC`, using integer millivolts. An absent pack,
failed transfer or voltage outside 2000–5000 mV returns unknown. The reader
leaves gauge configuration, calibration and charger control untouched.
It relies on an already configured gauge and cannot provision a blank one.

## Checks

Run `cargo test -p mintley-drivers iqs323` for the shared decoder. To check
the stock configuration export on a host with Rust and Bash, run from the
repository root.

```bash
paths=$(bash firmware/tools/fetch-stock.sh --paths)
export MINTLEY_STOCK_DIR="${paths%%$'\n'*}"
rustc --edition 2024 --test src/drivers/esp/build.rs -o target/check-iqs323
target/check-iqs323 stock_config_matches_slider_and_wake_protocol
```

The generated packets were compared with the pinned driver's twelve
writes, including all 149 payload bytes. Host tests cannot validate I²C
electrical timing, slider orientation, real multi-contact response or
battery accuracy.

After separate authorization and recovery preflight, check the following
on the specific unit.

- Confirm product ID and calibration with the bar untouched. Capture RDY,
  SDA and SCL while tapping each zone, crossing zones and holding two zones.
  Repeat during panel refresh and radio use to check for missed releases.
- Compare gauge voltage and percentage with stock at rest and while charging.
  Check no-pack behavior where available.
- Compare idle current with stock. Check that proximity alone stays asleep,
  a held finger prevents entry, and each zone wakes the device reliably.
  Repeat across timer wakes, checking for a repeated action or wake loop.
