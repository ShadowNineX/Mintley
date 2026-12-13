# TRMNL X hardware drivers

`bash firmware/tools/fetch-stock.sh` retrieves the upstream files into `target/stock`. The pins are TRMNL firmware v1.8.18 at `4ffa33acbe317e559aa50ee505ffa5fe4ed0272d` and its FastEPD pin `9a84c35e52849f9f22d2a7ad5231ef501be49e04`. The emulator executable currently uses UART for input and panel updates. The standalone target uses the pinned FastEPD driver, panel waveform and IQS323 register configuration. See the [board build and validation plan](../docs/hardware.md). [TRMNL X configuration](https://github.com/usetrmnl/trmnl-firmware/blob/v1.8.18/platformio.ini#L422-L459) · [FastEPD source](https://github.com/bitbank2/FastEPD/tree/9a84c35e52849f9f22d2a7ad5231ef501be49e04)

| Hardware | Stock code to carry forward |
| --- | --- |
| E-paper | The `TRMNL_X` parallel EPD configuration and pinned FastEPD. Bind the verified panel and refresh functions to the grayscale renderer. |
| Touchbar | Use the stock IQS323 board configuration, ready-line timing, and RTC wake path for board bring-up. Mintley decodes sensor snapshots and recognizes gestures in Rust. |
| Wi-Fi | `lib/trmnl_x/src/modem.cpp` and the stock connection code. Use the C5 modem path for 5 GHz and retain the S3 fallback. |
| Power | TRMNL X wake-stub code, stock board power routines, and the stock fuel-gauge driver. Compare actual wake sources and current on the device. |

The pinned profile maps channels 0, 1, and 2 to left, center, and right and configures the slider range as 0–2048. Mintley owns gesture timing and combination recognition in `mintley::os::touch`. Its `iqs323::Touchbar` takes the six bytes from the System Status, Gesture Status, and Slider Position registers starting at `0x10`. The emulator console replays captures as `&`, a 32-bit little-endian elapsed millisecond timestamp and the six register bytes encoded together in hex, then newline. Include a released sample at least 300 ms after the last tap to resolve it. [Stock touch task](https://github.com/usetrmnl/trmnl-firmware/blob/v1.8.18/lib/trmnl_x/src/iqs323_task.cpp) · [Stock IQS323 configuration](https://github.com/usetrmnl/trmnl-firmware/blob/v1.8.18/lib/IQS323/IQS323_config_LP.h)

The [physical I²C driver](../src/drivers/esp/iqs323.rs) reads the registers during one ready window and feeds the same Rust input path. Check the stock event-mode wake sequence and take traces of a single finger crossing a boundary and of simultaneous presses before enabling the chords on hardware. [Stock IQS323 driver](https://github.com/usetrmnl/trmnl-firmware/blob/v1.8.18/lib/IQS323/IQS323.cpp) · [Azoteq IQS323 register map](https://www.azoteq.com/images/stories/pdf/IQS323-datasheet.pdf#page=34)

The fetched source directories preserve the upstream license files. TRMNL’s upstream tree includes GPLv3. [Stock license](https://github.com/usetrmnl/trmnl-firmware/blob/4ffa33acbe317e559aa50ee505ffa5fe4ed0272d/LICENSE)
