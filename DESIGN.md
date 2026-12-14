# Mintley Home

The [product brief](PRODUCT.md) describes the TRMNL X and its three-zone touchbar. The owner chooses what stays visible across the desk. On this display, focus and movement must make sense in a single still frame.

## Layout

- Keep the system status line above the widgets. Keep the three touchbar hints below them, even when the owner chooses a different startup app.
- Use two columns and three rows per page. Place up to six widgets in reading order. A wide widget begins on a fresh row and takes both columns. Moving to a widget on another page reveals that page.
- A wide first row gets 434 pixels of height. Two normal rows below it get 272 each. A page beginning with a half-width widget uses 330-pixel rows throughout. Size belongs to each widget, so moving a widget preserves its width.
- The default wide Clock shows time and a Monday-first week with today marked by a dark disc. A wide Clock lower down uses a shorter date. Omit the calendar until a valid local date arrives. Never invent a date when time is unset.
- The other defaults are TRMNL, Apps, Device status and Settings. Focus Timer and installed app shortcuts are optional. An empty page offers to add a widget with the center zone.

## Ink and input

Use Atkinson Hyperlegible and the panel's sixteen grayscale levels. Use strong ink for names, a quieter tone for secondary information and open whitespace between unselected widgets. A 20 × 40 pixel black arrow points to the active widget from its left margin. Center it vertically on every widget size. Keep this strip clear so a move can turn the old arrow white and the new one black without touching the widget contents. Apps and Settings share the same arrow beside the active label.

Left and right move focus. Center activates it. Long presses retain access to Settings and Apps regardless of the configured widgets. Saved layouts take effect after storage confirms the write. Home has no hover state or animated transitions. Refresh only when the visible frame changes.

## Implementation and review

[HomeScreen](src/ui/home.slint) draws all symbols from Slint geometry. The [shell](src/ui/mod.rs) generates the two-tone cursor once and reuses it at native size. No separate image asset ships with the screen. [Layout](src/os/home.rs) owns packing and validation. The [Home session](src/os/session/home.rs) provides live data, editor actions and focus restoration. The [boot picker](src/os/session/startup.rs) selects the initial destination once.

Set `MINTLEY_CAPTURE_HOME=1` for the [panel tests](tests/ui/panel.rs) with all features enabled to generate previews under `target/`. The default, compact, empty and alternate Clock layouts were reviewed at 1872 × 1404 with the software renderer. The Impeccable review caught a missing long-press hint for custom startup apps. The footer now reserves space for both shortcuts. Check physical contrast and residual ink separately. The [display policy](docs/display-hardware.md) limits consecutive partial edits.
