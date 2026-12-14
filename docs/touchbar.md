# Touchbar gestures

The three zones are **Left**, **Center**, and **Right** as seen in landscape. The simulator shows the recognized gesture in the window title. Drag along the dark bar to try swipes and flicks. The table describes the current recognizer and emulator behavior. Multi-touch reporting still needs verification on the physical TRMNL X.

## Wi-Fi keyboard

Slide one finger **along the black strip immediately below the screen**. Start below Select, slide toward Next and release for the row below. Slide toward Previous for the row above. A short flick also changes one row if it travels far enough. The first and last rows wrap. Tapping either side stays in that row. For example, going right from US or Svenska wraps to Shift. Hold center for 600 ms to select one key. A center tap does nothing. Hold left to erase one character without moving focus. To go back, select Cancel and hold center. The display itself ignores touch.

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
| Alarms tab | Previous or next alarm | Previous or next alarm | Previous or next alarm |
| Clock hours or minutes | Adjust by ten | Adjust by ten | Adjust by ten |
| Focus Timer | Left pauses, right starts or resumes | Left pauses, right starts or resumes | Left pauses, right starts or resumes |

## Taps and holds

Hold center to leave a Clock tool, then hold center on its tabs to return to the launcher. In 12-hour mode, advance past minutes with center, tap left for AM or right for PM, then center to save. Daily alarms flash every five seconds. Finished timers flash once. While the alert is visible, tap left to snooze for five minutes or right to dismiss. See [Clock](using-mintley.md#clock) for presets and alarm controls.

Tap and release. On Home, in Apps and in Settings, each side release moves one step immediately, including rapid repeats. The Wi-Fi keyboard ignores center taps and double taps. For actions that distinguish double taps, a second touch must begin in the same zone within 300 ms of the first release to make a double-tap. Every ordered pair across different zones (L → C, C → L, L → R, R → L, C → R, R → C) gives two separate taps. Tapping all three zones in any order gives three separate taps. Hold a stationary contact for at least 600 ms to register a hold.

| Gesture | Left | Center | Right |
| --- | --- | --- | --- |
| Home tap | Previous card | Open selected card | Next card |
| Home hold | Settings | Apps | Next card |
| Clock tabs | Previous tab | Open tool | Next tab |
| Alarms tab hold | Turn selected alarm on or off | Return to launcher | Next alarm |
| Clock time editor | Decrease | Next field, then save or start | Increase |
| Clock countdown | Reset | Pause or resume | Add a minute |
| Clock stopwatch | Reset when paused | Start, pause or resume | Record lap when running |
| Clock alert | Snooze five minutes | No action | Dismiss |
| Apps tap | Previous card | Open selected card | Next card |
| Apps hold | Previous card | Return to Home | Ask to remove the selected user app |
| Removal prompt tap | Cancel | Confirm removal | No action |
| Guest app tap | Return to Apps | No action | No action |
| TRMNL player tap | Return to launcher | Next slide, Retry, Configure or Connect to Wi-Fi | Playlist settings and [Cloud actions](trmnl.md#use-trmnl-cloud-special-functions) |
| Storage & memory tap | Back to Settings | Refresh readings | No action |
| Settings tap | Previous item | Select item | Next item |
| Settings hold | Previous row or page | Back one level | Next row or page |
| Password keyboard tap | Previous key | No action | Next key |
| Password keyboard hold | Delete one character | Select key | No action |
| Focus Timer tap | Start or resume | Pause | Reset |
| Focus Timer double-tap | Start or resume | Toggle start and pause | Return to the originating launcher |
| Focus Timer hold | Start or resume | Sleep or wake | Reset |

When Focus Timer sleeps, the next recognized gesture wakes it without invoking its normal action.

## Simultaneous zones

Press the zones together, then release them before repeating for a double-tap. Each pair and the three-zone press emit their own tap, double-tap, and hold events. In the simulator, tap, double-tap, or hold the matching function key. The window title shows the detected combination.

| Zones pressed together | Simulator key | Default tap action | Default hold action |
| --- | --- | --- | --- |
| Left + Center | `F1` | Up in Home, Apps or Settings outside the keyboard | Unassigned |
| Center + Right | `F2` | Down in Home, Apps or Settings outside the keyboard | Unassigned |
| Left + Right | `F3` or `B` | Unassigned | Reset Focus Timer |
| Left + Center + Right | `F4` | Unassigned | Unassigned |

Hold center to leave a guest app, cancel removal or go back one level in Settings. Closing playlist settings returns to the player when opened there. In the Apps grid, Up and Down move by row. An incomplete row selects the closest available card. On the password keyboard, chord presses are ignored so brushing an adjacent zone cannot change rows. Only swipes and flicks move between rows on the strip. Desktop Up and Down arrow keys also change rows. In Settings they move through the individual controls and results. Swiping across two or three zones still uses one moving contact.

The Rust board-input code uses three channel flags and the continuous slider coordinate. A candidate simultaneous press must stay stable for at least 32 ms, with its initial channels arriving within 80 ms. The firmware can exercise this path with IQS323-format samples through UART. The physical board connection and the behavior of adjacent electrodes still need on-device verification. [Azoteq IQS323 user guide](https://www.azoteq.com/images/stories/pdf/iqs323ev02_quick_start_user_guide.pdf#page=16)
