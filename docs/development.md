# Working on Mintley

Start with the behavior you want to change. The desktop executable boots the ESP32-S3 guest by default. It provides the window, touchbar simulation and transport. The firmware runs the timer, radio, password keyboard, playlist and Wasm runtime. The emulator uses a desktop session and renderer. The standalone board runs the same Rust session and Slint renderer on the ESP32-S3.

| Change | Start here | Focused check |
| --- | --- | --- |
| What a tap, key or Back does | [Session input](../src/os/session/input.rs) | `cargo test os::session` |
| Home cards, app catalog or paging | [Launcher](../src/os/session/launcher.rs) | `cargo test os::session` |
| What redraws and when | [Frame selection](../src/os/session/frame.rs) and [compositor](../src/ui/compositor.rs) | `cargo test --test panel` |
| Wireless selection and rows | [Settings](../src/apps/settings/mod.rs) and [view](../src/apps/settings/view.rs) | `cargo test apps::settings` |
| Storage, networking and capacity | [Built-in app services](services.md) | `cargo test os::preferences` and `cargo test os::session` |
| Playlist settings | [TRMNL rows and actions](../src/apps/trmnl/presentation/settings.rs) | `cargo test trmnl` |
| Device input and sampling | [ESP event loop](../src/os/esp/mod.rs) and [service monitor](../src/os/background.rs) | `cargo test os::`, then build and boot the guest |
| A removable app | [Clock](../src/apps/clock/src/lib.rs) and the [Rust SDK](../src/sdk/src/lib.rs) | [Build and install an app](app-platform.md) |

## Following an input

1. The [desktop loop](../src/simulator/desktop.rs) polls the target and feeds gestures and keys to `Session`. The e-paper surface is read-only.
2. The session routes input to the visible layer. Its return value, `Effect`, describes work for the [platform adapter](../src/simulator/target.rs). Focus changes usually need no device command.
3. The [emulator transport](../src/simulator/emulator.rs) delivers firmware reports in order. A successful Clock run sends a page before the result. A guest that returns without a page goes back to Apps.
4. `Session::next_frame` combines pending changes. Hidden apps keep their state, and sleep defers updates. The panel still polls an in-progress e-paper refresh even if there is no new frame.

For a navigation change, add a scenario to [the session tests](../tests/os/session.rs). Feed the same inputs and reports that the platform would send, then check the effect and visible screen. Use [the opt-in guest test](../tests/simulator/guest.rs) to check the real firmware transport after rebuilding the image.

The simulator stores normal user data in `.mintley`. The guest test uses a separate directory under `target/esp32s3`. See [the README](../README.md#verify) for the full verification commands and hardware prerequisites.

## Test layout

Run `cargo test --locked --workspace` from the repository root. Tests live under `tests/` by subsystem. Private unit tests use Rust's `#[cfg(test)]` and `#[path]` so they can access their parent module without exposing internals to applications. Cargo registers the UI integration test in `Cargo.toml`. Run the scripts under `tests/firmware/` against a built emulator image.
