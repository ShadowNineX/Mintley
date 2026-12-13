# Touchbar gestures

The three zones are **Left**, **Center**, and **Right** as seen in landscape. The simulator shows the recognized gesture in the window title. Drag along the dark bar to try swipes and flicks. The table describes the current recognizer and emulator behavior. Multi-touch reporting still needs verification on the physical TRMNL X.

## Swipes and flicks

Keep one finger down from start to finish. Motion starts counting after the finger moves one eighth of the bar width, or 234 pixels on the simulator’s 1872-pixel bar. Mintley reports the gesture on release, using the farthest zone reached in the initial direction.

| Span | Paths | Speed | Recognized gestures |
| --- | --- | --- | --- |
| One zone | Left within L, C, or R | Under 250 ms | Left flick |
| One zone | Right within L, C, or R | Under 250 ms | Right flick |
| One zone | Left within L, C, or R | 250 ms or longer | Left swipe |
| One zone | Right within L, C, or R | 250 ms or longer | Right swipe |
| Two zones | C → L or R → C | Any | Two-zone left swipe |
| Two zones | L → C or C → R | Any | Two-zone right swipe |
| Three zones | R → C → L | Any | Three-zone left swipe |
| Three zones | L → C → R | Any | Three-zone right swipe |

L, C, and R stand for Left, Center, and Right. Fast swipes across boundaries retain their two- or three-zone classification. The IQS323 reports one slider position along the strip. A second sensing axis would be needed to distinguish vertical and diagonal motion. [Azoteq IQS323 datasheet](https://www.azoteq.com/images/stories/pdf/IQS323-datasheet.pdf#page=24)

| Screen | One-zone swipe or flick | Two-zone swipe | Three-zone swipe |
| --- | --- | --- | --- |
| Home | Move one card | Move one card | Jump to first (left) or last (right) action |
| Apps | Move one card | Move one card | Previous or next page |
| Settings menu | Move one row | Move one row | Move one row |
| Wi-Fi or Bluetooth | Previous or next results page | Previous or next results page | Previous or next results page |
| Password keyboard | Previous or next key row | Previous or next key row | Previous or next key row |
| Focus Timer | Left pauses, right starts or resumes | Left pauses, right starts or resumes | Left pauses, right starts or resumes |

## Taps and holds

Tap and release. A second touch must begin in the same zone within 300 ms of the first release to make a double-tap. Every ordered pair across different zones (L → C, C → L, L → R, R → L, C → R, R → C) gives two separate taps. Tapping all three zones in any order gives three separate taps. Hold a stationary contact for at least 600 ms to register a hold.

| Gesture | Left | Center | Right |
| --- | --- | --- | --- |
| Home tap or double-tap | Previous card | Open selected card | Next card |
| Home hold | Previous card | No action | Next card |
| Apps tap or double-tap | Previous card | Open selected card | Next card |
| Apps hold | Previous card | Return to Home | Ask to remove the selected user app |
| Removal prompt tap | Cancel | Confirm removal | No action |
| Guest app tap | Return to Apps | No action | No action |
| TRMNL player tap | Return to launcher | Next slide | Playlist settings |
| Settings tap or double-tap | Previous item | Select item | Next item |
| Settings hold | Previous row or page | Back one level | Next row or page |
| Password keyboard tap or double-tap | Previous key | Select key | Next key |
| Password keyboard hold | Previous key row | Close keyboard | Next key row |
| Focus Timer tap | Start or resume | Pause | Reset |
| Focus Timer double-tap | Start or resume | Toggle start and pause | Return to the originating launcher |
| Focus Timer hold | Start or resume | Sleep or wake | Reset |

When Focus Timer sleeps, the next recognized gesture wakes it without invoking its normal action.

## Simultaneous zones

Press the zones together, then release them before repeating for a double-tap. Each pair and the three-zone press emit their own tap, double-tap, and hold events. In the simulator, tap, double-tap, or hold the matching function key. The window title shows the detected combination.

| Zones pressed together | Simulator key | Default tap action | Default hold action |
| --- | --- | --- | --- |
| Left + Center | `F1` | Up in Home, Apps, Settings, or the password keyboard | Unassigned |
| Center + Right | `F2` | Down in Home, Apps, Settings, or the password keyboard | Unassigned |
| Left + Right | `F3` or `B` | Unassigned | Reset Focus Timer |
| Left + Center + Right | `F4` | Unassigned | Unassigned |

Hold center to leave a guest app, cancel removal or go back one level in Settings. Closing playlist settings returns to the player when opened there. In the Apps grid, Up and Down move by row. An incomplete row selects the closest available card. In the password keyboard, Up and Down move a key row. In Settings they move through the individual controls and results. Swiping across two or three zones still uses one moving contact.

The Rust board-input code uses three channel flags and the continuous slider coordinate. A candidate simultaneous press must stay stable for at least 32 ms, with its initial channels arriving within 80 ms. The firmware can exercise this path with IQS323-format samples through UART. The physical board connection and the behavior of adjacent electrodes still need on-device verification. [Azoteq IQS323 user guide](https://www.azoteq.com/images/stories/pdf/iqs323ev02_quick_start_user_guide.pdf#page=16)
