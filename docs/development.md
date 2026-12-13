# Working on Mintley

Start with the behavior you want to change. The desktop executable boots the ESP32-S3 guest by default. It provides the window, touchbar simulation and transport. The firmware runs the timer, radio, password keyboard, playlist and Wasm runtime. The desktop currently hosts the OS session and renderer.

| Change | Start here | Focused check |
| --- | --- | --- |
| What a tap, key or Back does | [Session input](../src/os/session/src/input.rs) | `cargo test -p mintley-session` |
| Home cards, app catalog or paging | [Launcher](../src/os/session/src/launcher.rs) | `cargo test -p mintley-session` |
| What redraws and when | [Frame selection](../src/os/session/src/frame.rs) and [compositor](../src/ui/src/compositor.rs) | `cargo test -p mintley-ui` |
| Wireless selection and rows | [Settings](../src/apps/settings/src/lib.rs) and [view](../src/apps/settings/src/view.rs) | `cargo test -p mintley-settings` |
| Playlist settings | [TRMNL rows and actions](../src/apps/trmnl/src/presentation/settings.rs) | `cargo test -p mintley-session trmnl` |
| Device input and sampling | [ESP event loop](../src/os/esp/src/lib.rs) and [service monitor](../src/os/core/src/background.rs) | `cargo test -p mintley-core`, then build and boot the guest |
| A removable app | [Clock](../src/apps/clock/src/lib.rs) and the [Rust SDK](../src/sdk/rust/src/lib.rs) | [Build and install an app](app-platform.md) |

## Following an input

1. The [desktop loop](../src/simulator/src/desktop.rs) polls the target and feeds gestures and keys to `Session`. The e-paper surface is read-only.
2. The session routes input to the visible layer. Its return value, `Effect`, describes work for the [platform adapter](../src/simulator/src/target.rs). Focus changes usually need no device command.
3. The [emulator transport](../src/simulator/src/emulator.rs) delivers firmware reports in order. A successful Clock run sends a page before the result. A guest that returns without a page goes back to Apps.
4. `Session::next_frame` combines pending changes. Hidden apps keep their state, and sleep defers updates. The panel still polls an in-progress e-paper refresh even if there is no new frame.

For a navigation change, add a scenario to [the session tests](../tests/os/session.rs). Feed the same inputs and reports that the platform would send, then check the effect and visible screen. Use [the opt-in guest test](../src/simulator/src/guest_test.rs) to check the real firmware transport after rebuilding the image.

The simulator stores normal user data in `.mintley`. The guest test uses a separate directory under `target/esp32s3`. See [the README](../README.md#verify) for the full verification commands and hardware prerequisites.

## Test layout

Run `cargo test --locked --workspace` from the repository root. Tests live under `tests/` by subsystem. Private unit tests use Rust's `#[cfg(test)]` and `#[path]` so they can access their parent module without exposing internals to applications. Cargo registers the UI integration test in `src/ui/Cargo.toml`. Run the scripts under `tests/firmware/` against a built emulator image.
