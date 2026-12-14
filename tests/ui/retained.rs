//! Exercise the reused buffer used by the X, independently of Slint's
//! new-buffer renderer in the desktop panel tests.
use embedded_graphics::{pixelcolor::Gray4, prelude::*};
use mintley::{
    drivers::display::{DisplayDriver, FrameUpdate, HEIGHT, Refresh, RefreshPolicy, WIDTH, gray4},
    os::{apps::Report, display::Bitmap, session::Session, status::DeviceStatus},
    ui::{AppView, Panel, Screen},
};
use std::{convert::Infallible, time::Duration};

struct Retained {
    painted: usize,
    pixels: Vec<Gray4>,
    update: FrameUpdate,
}

impl Retained {
    fn packed(&self) -> Vec<u8> {
        self.pixels
            .as_chunks::<2>()
            .0
            .iter()
            .map(|[a, b]| a.luma() << 4 | b.luma())
            .collect()
    }
}

impl DisplayDriver for Retained {
    type Target = Self;
    type Error = Infallible;

    fn target(&mut self) -> &mut Self {
        self
    }

    fn present(&mut self, update: FrameUpdate) -> Result<bool, Self::Error> {
        self.update = update;
        Ok(update != FrameUpdate::Unchanged)
    }
}

impl OriginDimensions for Retained {
    fn size(&self) -> Size {
        Size::new(WIDTH, HEIGHT)
    }
}

impl DrawTarget for Retained {
    type Color = Gray4;
    type Error = Infallible;

    fn draw_iter<I: IntoIterator<Item = Pixel<Gray4>>>(
        &mut self,
        pixels: I,
    ) -> Result<(), Self::Error> {
        for Pixel(p, color) in pixels {
            self.painted += 1;
            self.pixels[(p.y as u32 * WIDTH + p.x as u32) as usize] = color;
        }
        Ok(())
    }
}

fn capture(display: &Retained, name: &str) {
    if std::env::var_os("MINTLEY_CAPTURE_CLOCK").is_some() {
        let file = std::fs::File::create(format!("target/clock-{name}.png")).unwrap();
        let mut png = png::Encoder::new(file, WIDTH, HEIGHT);
        png.set_color(png::ColorType::Grayscale);
        let data = display
            .pixels
            .iter()
            .map(|p| p.luma() * 17)
            .collect::<Vec<_>>();
        png.write_header().unwrap().write_image_data(&data).unwrap();
    }
}

fn changed_pixels(a: &[u8], b: &[u8]) -> usize {
    assert_eq!(a.len(), b.len());
    a.iter()
        .zip(b)
        .map(|(&a, &b)| usize::from(a >> 4 != b >> 4) + usize::from(a & 15 != b & 15))
        .sum()
}

fn navigation_idle(panel: &mut Panel, display: &mut Retained) {
    use mintley::os::{
        navigation::{NavigationBurst, Response},
        touch::{Gesture, Zone},
    };
    let mut session = Session::on_device("TRMNL X");
    let start = 1_797_120_000_000 + (21 * 60 + 7) * 60_000;
    session.status(DeviceStatus::at(start, 0, Some(100), true));
    let mut burst = NavigationBurst::default();
    let mut policy = RefreshPolicy::default();
    let mut previous = Vec::new();
    for (gesture, steps) in [(None, 4), (Some(Gesture::Hold(Zone::Center)), 2)] {
        if let Some(gesture) = gesture {
            let _ = session.gesture(gesture);
        }
        panel
            .present_frame(display, session.next_frame(Duration::ZERO).unwrap())
            .unwrap();
        let current = display.packed();
        assert_eq!(
            policy.next(&previous, &current, display.update, true),
            Some(Refresh::SlowClear)
        );
        previous = current;
        // Home through Apps and Device status to Settings, then reverse.
        // On the Apps page move between the native tiles.
        for i in 1..=steps + 1 {
            let at = i * 500 + if i > steps { 3_000 } else { 0 };
            let direction = if i <= steps { Zone::Right } else { Zone::Left };
            let _ = session.gesture(Gesture::Tap(direction));
            burst.record(at, session.navigating());
            assert_eq!(burst.response(at + 20, false, false), Response::Preview);
            display.painted = 0;
            panel
                .present_frame(
                    display,
                    session.next_frame(Duration::from_millis(at + 20)).unwrap(),
                )
                .unwrap();
            assert_eq!(display.update, FrameUpdate::Marker);
            let current = display.packed();
            let mode = policy.next(&previous, &current, display.update, true);
            assert_eq!(mode, Some(Refresh::Marker(Default::default())));
            let page = if gesture.is_none() { "home" } else { "apps" };
            let changed = changed_pixels(&previous, &current);
            println!(
                "{page} move {i} changed {changed} pixels, painted {}",
                display.painted
            );
            assert_eq!(changed, 2 * 420);
            assert!(display.painted < 20_000, "{page} invalidated its model");
            if i >= steps {
                assert_eq!(burst.response(at + 2499, false, false), Response::Preview);
                assert_eq!(burst.response(at + 2500, false, false), Response::Settle);
                assert_eq!(policy.settle(), None, "{page} flashed after movement");
                capture(display, &format!("{page}-marker-{i}"));
            }
            previous = current;
        }
    }
}

fn clock_back_to_apps(panel: &mut Panel, display: &mut Retained) {
    use mintley::os::{
        navigation::NavigationInput::{Select, Vertical},
        touch::{Gesture, Zone},
    };
    let mut session = Session::on_device("TRMNL X");
    let mut policy = RefreshPolicy::default();
    let mut previous = Vec::new();
    let mut show = |session: &mut Session| {
        let frame = session.next_frame(Duration::ZERO).unwrap();
        panel.present_frame(display, frame).unwrap();
        let current = display.packed();
        // The touch reader may still be in preview mode on release.
        let mode = policy.next(&previous, &current, display.update, true);
        assert_eq!(policy.settle(), None);
        previous = current;
        (mode, previous.clone())
    };
    let _ = session.gesture(Gesture::Hold(Zone::Center));
    let _ = session.input(Vertical(1));
    let (_, apps) = show(&mut session);
    let _ = session.input(Select);
    let (enter, clock) = show(&mut session);
    let _ = session.gesture(Gesture::Hold(Zone::Center));
    let (exit, restored) = show(&mut session);
    assert!(apps != clock);
    assert!(
        restored == apps,
        "Clock left stale pixels in the Apps framebuffer"
    );
    assert_eq!(exit, Some(Refresh::SlowClear), "Clock → Apps");
    assert_eq!(enter, Some(Refresh::SlowClear), "Apps → Clock");
    assert!(session.next_frame(Duration::ZERO).is_none());
}

fn text_navigation(panel: &mut Panel, display: &mut Retained) {
    use mintley::os::navigation::NavigationInput::{Back, Connectivity, Move, Select};
    let mut session = Session::on_device("TRMNL X");
    let start = 1_797_120_000_000 + 599 * 60_000;
    session.status(DeviceStatus::at(start, 0, Some(90), true));
    session.clock_tick(start, Duration::ZERO);
    let mut policy = RefreshPolicy::default();
    panel
        .present_frame(display, session.next_frame(Duration::ZERO).unwrap())
        .unwrap();
    let mut previous = display.packed();
    policy.next(&[], &previous, display.update, false);
    for (name, input) in [
        ("open", Select),
        ("alarms", Move(1)),
        ("timer", Move(1)),
        ("presets", Select),
        ("one-minute", Move(-1)),
        ("ten-seconds", Move(-1)),
        ("start", Select),
        ("pause", Select),
        ("extend", Move(1)),
        ("resume", Select),
        ("reset", Move(-1)),
        ("stopwatch", Move(1)),
        ("controls", Select),
        ("run", Select),
        ("lap", Move(1)),
        ("pause watch", Select),
        ("back", Back),
        ("home", Back),
        ("settings", Connectivity),
        ("move", Move(1)),
        ("page two", Move(5)),
        ("next row", Move(1)),
        ("page one", Move(-2)),
        ("leave settings", Back),
    ] {
        let _ = session.input(input);
        let frame = session.next_frame(Duration::ZERO).unwrap();
        display.painted = 0;
        panel.present_frame(display, frame).unwrap();
        let current = display.packed();
        let mode = policy.next(&previous, &current, display.update, true);
        let changed = changed_pixels(&previous, &current);
        println!(
            "{name} changed {changed} pixels {mode:?}, painted {}",
            display.painted
        );
        if matches!(
            name,
            "open"
                | "alarms"
                | "timer"
                | "stopwatch"
                | "home"
                | "settings"
                | "page two"
                | "page one"
                | "leave settings"
        ) {
            assert_eq!(display.update, FrameUpdate::Clean, "{name}");
            assert_eq!(mode, Some(Refresh::SlowClear), "{name}");
        } else if matches!(name, "move" | "next row") {
            assert_eq!(display.update, FrameUpdate::Marker, "{name}");
            assert_eq!(mode, Some(Refresh::Marker(Default::default())), "{name}");
            assert_eq!(changed, 2 * 420);
            assert!(display.painted < 20_000, "{name} repainted the list");
            if name == "move" {
                // Wi-Fi to Bluetooth LE. Leave every divider and label alone.
                use mintley::drivers::display::scan;
                let mode = mode.unwrap();
                assert_eq!(mode.partial_passes(), Some(8));
                let mut drive = vec![0xff; scan::FRAME_BYTES];
                assert!(scan::encode(&previous, &current, mode, &mut drive));
                let mut expected = vec![0u8; scan::FRAME_BYTES];
                // Mirrored 2-bit lanes. Whiten the old arrow, darken the new one.
                for (top, code) in [(245, 2), (411, 1)] {
                    for dx in 0..20 {
                        let x = 132 + dx;
                        for y in top + dx..top + 40 - dx {
                            let byte = (y + 1) * scan::ROW_BYTES - 1 - x / 4;
                            expected[byte] |= code << (2 * (x % 4));
                        }
                    }
                }
                assert!(drive == expected, "non-arrow drive on the X bus");
                for pass in 0..5 {
                    let mut row = [0xff; scan::ROW_BYTES];
                    for (y, data) in drive
                        .as_chunks::<{ scan::ROW_BYTES }>()
                        .0
                        .iter()
                        .enumerate()
                    {
                        scan::partial_row(mode, pass, data, &mut row);
                        if pass >= 3 && y >= 411 {
                            assert_eq!(row, [0; scan::ROW_BYTES]);
                        } else {
                            assert_eq!(row, *data);
                        }
                    }
                }
                capture(display, "bluetooth-marker");
            }
        } else {
            assert_eq!(display.update, FrameUpdate::Text, "{name}");
            assert!(mode.is_none_or(|m| m.partial_passes().is_some()), "{name}");
        }
        assert_eq!(
            policy.settle(),
            None,
            "unexpected delayed flash after {name}"
        );
        previous = current;
    }
}

fn keyboard_and_guest_changes(panel: &mut Panel, display: &mut Retained) {
    use mintley::ui::{Control, KeyRow, SettingsView};
    use slint::ModelRc;
    for keyboard in [false, true] {
        let controls = (0..10)
            .map(|action| Control {
                action,
                enabled: true,
                label: format!("{action}").into(),
                ..Default::default()
            })
            .collect::<Vec<_>>();
        let mut policy = RefreshPolicy::default();
        let mut previous = Vec::new();
        for focus in [0, 1, 0] {
            let screen = Screen::Settings(SettingsView {
                keyboard,
                focus,
                title: "Wi-Fi".into(),
                keys: vec![KeyRow {
                    keys: ModelRc::from(controls.as_slice()),
                }],
                controls: controls.clone(),
                ..Default::default()
            });
            let hint = if previous.is_empty() {
                FrameUpdate::Scene
            } else {
                FrameUpdate::Content
            };
            panel.present(display, Some(screen), hint).unwrap();
            let current = display.packed();
            let mode = policy.next(&previous, &current, display.update, true);
            if !previous.is_empty() {
                if keyboard {
                    assert_eq!(mode, Some(Refresh::TextPartial));
                    assert_eq!(policy.settle(), Some(Refresh::Regional));
                    let old_x = if focus == 1 { 210 } else { 370 };
                    let new_x = if focus == 1 { 370 } else { 210 };
                    assert!(policy.regions().spans(580).any(|s| s.contains(&old_x)));
                    assert!(!policy.regions().spans(580).any(|s| s.contains(&new_x)));
                } else {
                    assert_eq!(display.update, FrameUpdate::Marker);
                    assert_eq!(mode, Some(Refresh::Marker(Default::default())));
                    assert_eq!(policy.settle(), None);
                    for y in 287..407 {
                        let shade = current[y * gray4::ROW_BYTES + 66] >> 4;
                        let start = 297 + 60 * focus as usize;
                        let expected = if (start..start + 40).contains(&y) {
                            0
                        } else if (y - 287) % 60 >= 58 {
                            0xc // The light row divider stays gray.
                        } else {
                            0xf
                        };
                        assert_eq!(shade, expected, "compact row at {y}");
                    }
                }
            }
            previous = current;
        }
    }
    for (keyboard, hint) in [
        (false, FrameUpdate::Scene),
        (true, FrameUpdate::Content),
        (false, FrameUpdate::Content),
    ] {
        let screen = Screen::Settings(SettingsView {
            keyboard,
            title: "Wi-Fi".into(),
            ..Default::default()
        });
        panel.present(display, Some(screen), hint).unwrap();
        assert_eq!(display.update, FrameUpdate::Clean);
    }

    // Guest pages and system prompts share Surface::App, even when the
    // shell switches ownership. Do not lose the scene hint in that case.
    for title in ["Notes", "Permission request", "Notes"] {
        let screen = Screen::App(AppView {
            title: title.into(),
            message: "",
            bitmap: None,
            fullscreen: false,
            controls: ["", "", ""],
        });
        panel
            .present(display, Some(screen), FrameUpdate::Scene)
            .unwrap();
        assert_eq!(display.update, FrameUpdate::Clean);
    }
}

fn twelve_hour_clock(panel: &mut Panel, display: &mut Retained) {
    use mintley::os::navigation::NavigationInput::{Back, Connectivity, Move, Select};
    use mintley::os::session::Effect;
    let mut session = Session::on_device("TRMNL X");
    let start = 1_797_120_000_000 + 839 * 60_000;
    session.status(DeviceStatus::at(start, 0, Some(90), true));
    session.clock_tick(start, Duration::ZERO);
    session.enable_flash_mode();
    let _ = session.input(Connectivity);
    let _ = session.input(Move(11));
    assert_eq!(session.input(Select), Effect::SetTwelveHour(true));
    let frame = session.next_frame(Duration::ZERO).unwrap();
    assert!(!frame.time_format.twelve_hour);
    panel.present_frame(display, frame).unwrap();
    session.set_twelve_hour(true);
    let frame = session.next_frame(Duration::ZERO).unwrap();
    assert!(frame.time_format.twelve_hour);
    panel.present_frame(display, frame).unwrap();
    capture(display, "settings12");
    let _ = session.input(Back);
    for (name, actions) in [
        ("home12", &[][..]),
        ("world12", &[Select]),
        ("period12", &[Move(1), Select, Select, Select, Move(1)]),
    ] {
        for &input in actions {
            let _ = session.input(input);
        }
        let frame = session.next_frame(Duration::ZERO).unwrap();
        assert!(frame.time_format.twelve_hour);
        match &frame.screen {
            Screen::Home(v) => assert_eq!(v.entries[0].detail, "01:59 PM"),
            Screen::Clock(v) if v.tab == 0 => assert_eq!(v.digits, "01:59 PM"),
            Screen::Clock(v) => {
                assert_eq!(v.field, Some(2));
                assert_eq!(v.digits, "07:00 PM");
            }
            _ => panic!("unexpected screen"),
        }
        panel.present_frame(display, frame).unwrap();
        capture(display, name);
    }

    // A repeat uses the same framebuffer. It still must request a panel flash.
    session.restore_clock(
        mintley::apps::clock::State::parse("1,0,300,0,0,839,1,0,480,0,0,540,0,0,0,0,0,0").unwrap(),
    );
    let mut policy = RefreshPolicy::default();
    let mut previous = display.packed();
    for ms in [0, 5_000, 10_000] {
        let elapsed = Duration::from_millis(ms);
        session.clock_tick(start + ms, elapsed);
        panel
            .present_frame(display, session.next_frame(elapsed).unwrap())
            .unwrap();
        let next = display.packed();
        assert_eq!(display.update, FrameUpdate::Alert);
        assert_eq!(previous == next, ms != 0);
        assert_eq!(
            policy.next(&previous, &next, display.update, false),
            Some(Refresh::FastClear)
        );
        assert_eq!(policy.settle(), None);
        previous = next;
    }
    capture(display, "alarm12");
}

fn system_clock(panel: &mut Panel, display: &mut Retained) {
    use mintley::os::navigation::NavigationInput::{Back, Move, Select};
    use mintley::os::touch::Zone;
    let mut session = Session::on_device("TRMNL X");
    let start = 1_797_120_000_000 + 599 * 60_000;
    session.status(DeviceStatus::at(start, 0, Some(90), true));
    session.clock_tick(start, Duration::ZERO);
    let mut policy = RefreshPolicy::default();
    for (name, actions) in [
        ("world", &[Select][..]),
        ("alarms", &[Move(1)]),
        ("edit", &[Select, Select]),
        (
            "timer",
            &[Back, Move(1), Select, Move(-1), Move(-1), Select],
        ),
    ] {
        for &action in actions {
            let _ = session.input(action);
        }
        let frame = session.next_frame(Duration::ZERO).unwrap();
        assert!(matches!(frame.screen, Screen::Clock(_)));
        panel.present_frame(display, frame).unwrap();
        capture(display, name);
    }
    let mut previous = display.packed();
    for sec in 1..=10 {
        let now = Duration::from_secs(sec);
        session.clock_tick(start + sec * 1000, now);
        display.painted = 0;
        let frame = session.next_frame(now).unwrap();
        panel.present_frame(display, frame).unwrap();
        let current = display.packed();
        let refresh = policy.next(&previous, &current, display.update, false);
        if sec < 10 {
            // The first step changes two digits (10 to 09), then just one.
            let cells = if sec == 1 { 2 } else { 1 };
            assert!(
                (1..=cells * 216 * 450).contains(&display.painted),
                "second {sec} rasterized {} pixels",
                display.painted
            );
            assert_eq!(display.update, FrameUpdate::Widgets);
            assert_eq!(refresh, Some(Refresh::StrongPartial));
        } else {
            assert_eq!(display.update, FrameUpdate::Alert);
            assert_eq!(refresh, Some(Refresh::FastClear));
            assert_eq!(policy.settle(), None);
            capture(display, "alert");
            assert!(session.next_frame(now).is_none());
        }
        previous = current;
    }
    let _ = session.input(mintley::os::navigation::NavigationInput::Touch(Zone::Right));
    panel
        .present_frame(
            display,
            session.next_frame(Duration::from_secs(10)).unwrap(),
        )
        .unwrap();
    assert_eq!(display.update, FrameUpdate::Clean, "leaving the alert");
    for action in [Move(1), Select, Select] {
        let _ = session.input(action);
    }
    session.clock_tick(start + 12600, Duration::from_millis(12600));
    let _ = session.input(Move(1));
    panel
        .present_frame(
            display,
            session.next_frame(Duration::from_secs(13)).unwrap(),
        )
        .unwrap();
    capture(display, "stopwatch");
    let with_lap = display.packed();
    display.painted = 0;
    session.clock_tick(start + 13_100, Duration::from_millis(13_100));
    panel
        .present_frame(
            display,
            session.next_frame(Duration::from_millis(13_100)).unwrap(),
        )
        .unwrap();
    // Laps, heading, tabs and controls should stay in the retained buffer.
    assert!(
        (1..=216 * 450).contains(&display.painted),
        "stopwatch painted {}",
        display.painted
    );
    let next = display.packed();
    assert_eq!(
        policy.next(&with_lap, &next, display.update, false),
        Some(Refresh::StrongPartial)
    );
    for (i, (a, b)) in with_lap.iter().zip(next.iter()).enumerate() {
        if a != b {
            assert!((1476..1692).contains(&(i % gray4::ROW_BYTES * 2)));
        }
    }
}

fn clock_ticks(panel: &mut Panel, display: &mut Retained) {
    let mut home = Session::on_device("TRMNL X");
    home.app(Report::CatalogStart(0));
    home.app(Report::CatalogEnd);
    let mut policy = RefreshPolicy::default();
    let mut last = vec![];
    let mut planes = vec![0; gray4::MASK_BYTES * 2];
    // Include a four-digit rollover and the first minute after it.
    for minute in [598, 599, 600, 601] {
        home.timer_status(DeviceStatus::at(
            1_797_120_000_000 + minute * 60_000,
            0,
            Some(80),
            false,
        ));
        panel
            .present_frame(display, home.next_frame(Duration::ZERO).unwrap())
            .unwrap();
        let current = display.packed();
        let mode = policy.next(&last, &current, display.update, false).unwrap();
        if !last.is_empty() {
            assert_eq!(display.update, FrameUpdate::Widgets);
            assert_eq!(mode, Refresh::StrongPartial);
            assert!(!gray4::small_ink_change(&last, &current));
            assert!(gray4::transition(&last, &current, &mut planes, mode));
            let (before, after) = planes.split_at(gray4::MASK_BYTES);
            let flipped: u32 = before
                .iter()
                .zip(after)
                .map(|(a, b)| (a ^ b).count_ones())
                .sum();
            assert!(flipped > 1000 && flipped < WIDTH * HEIGHT / 24);
            if minute != 600 {
                // Changing just the final digit must not shift earlier glyphs.
                for (i, (&a, &b)) in last.iter().zip(&current).enumerate() {
                    if a != b {
                        assert!((756..940).contains(&(i % gray4::ROW_BYTES * 2)));
                    }
                }
            }
            println!("Home minute {minute} changes {flipped} panel pixels");
            assert_eq!(policy.settle(), None);
        }
        last = current;
    }

    // At noon the suffix changes. At midnight the calendar text changes too.
    // Both should update without flashing the entire screen.
    home.set_twelve_hour(true);
    for (boundary, reading, expected) in [
        (720, "12:00 PM", Refresh::StrongPartial),
        (1440, "12:00 AM", Refresh::TextPartial),
    ] {
        let at = 1_797_120_000_000 + boundary * 60_000;
        home.timer_status(DeviceStatus::at(at - 60_000, 0, Some(80), false));
        panel
            .present_frame(display, home.next_frame(Duration::ZERO).unwrap())
            .unwrap();
        let before = display.packed();
        home.timer_status(DeviceStatus::at(at, 0, Some(80), false));
        let frame = home.next_frame(Duration::ZERO).unwrap();
        assert!(matches!(&frame.screen, Screen::Home(v) if v.entries[0].detail == reading));
        panel.present_frame(display, frame).unwrap();
        assert_eq!(
            policy.next(&before, &display.packed(), display.update, false),
            Some(expected),
            "{reading}"
        );
        assert_eq!(policy.settle(), None);
    }
}

fn settings_status_clock_tick(panel: &mut Panel, display: &mut Retained) {
    use mintley::os::navigation::NavigationInput::Connectivity;

    let mut session = Session::on_device("TRMNL X");
    let start = 1_797_120_000_000 + 599 * 60_000;
    session.status(DeviceStatus::at(start, 0, Some(90), true));
    let _ = session.input(Connectivity);
    panel
        .present_frame(display, session.next_frame(Duration::ZERO).unwrap())
        .unwrap();
    let previous = display.packed();
    let mut policy = RefreshPolicy::default();
    assert_eq!(
        policy.next(&[], &previous, display.update, false),
        Some(Refresh::SlowClear)
    );

    session.timer_status(DeviceStatus::at(start + 60_000, 0, Some(90), true));
    panel
        .present_frame(
            display,
            session.next_frame(Duration::from_secs(60)).unwrap(),
        )
        .unwrap();
    let current = display.packed();
    assert_ne!(previous, current);
    assert!(gray4::status_only(&previous, &current));
    assert_eq!(
        policy.next(&previous, &current, display.update, false),
        Some(Refresh::TextPartial)
    );
    assert_eq!(policy.settle(), None);
}

fn shrinking_device_meter(panel: &mut Panel, display: &mut Retained) {
    use mintley::os::{
        home::{Kind, Layout},
        navigation::NavigationInput::Select,
        resources::{Capacity, Resources},
    };

    let mut session = Session::on_device("TRMNL X");
    let mut home = Layout::empty();
    assert!(home.add(Kind::Status));
    session.home_layout(home);
    let _ = session.input(Select);
    let mut policy = RefreshPolicy::default();
    let mut previous = Vec::new();
    let mut planes = vec![0; gray4::FRAME_BYTES / 2];
    for free in [1 << 20, 3 << 20, 4 << 20] {
        assert!(session.take_resource_request());
        session.resources(Resources {
            storage: Capacity {
                free,
                total: 4 << 20,
            },
            ..Resources::default()
        });
        let frame = session.next_frame(Duration::ZERO).unwrap();
        assert!(matches!(&frame.screen, Screen::DeviceStatus(..)));
        panel.present_frame(display, frame).unwrap();
        let current = display.packed();
        let mode = policy.next(&previous, &current, display.update, false);
        if !previous.is_empty() {
            assert_eq!(mode, Some(Refresh::TextPartial));
            assert!(gray4::transition(
                &previous,
                &current,
                &mut planes,
                mode.unwrap()
            ));

            let (before, after) = planes.split_at(gray4::MASK_BYTES);
            let row = 822 * gray4::ROW_BYTES;
            let mut erased = 0;
            for byte in row + 67..row + 869 {
                for shift in [4, 0] {
                    if previous[byte] >> shift & 15 < 8 {
                        let new = current[byte] >> shift & 15;
                        if new < 8 {
                            continue;
                        }
                        assert_eq!(new, 15, "vacated meter pixels should be white");
                        let pixel = 2 * byte + usize::from(shift == 0);
                        let mask = 0x80 >> (pixel % 8);
                        assert_eq!(before[pixel / 8] & mask, 0);
                        assert_ne!(after[pixel / 8] & mask, 0);
                        erased += 1;
                    }
                }
            }
            assert!(erased > 0);
            assert_eq!(policy.settle(), None);
        }
        previous = current;
        let _ = session.input(Select);
    }
}

#[test]
fn retained_clock_player_and_standby_transitions() {
    let mut panel = Panel::retained(|| Duration::ZERO).unwrap();
    let mut display = Retained {
        painted: 0,
        pixels: vec![Gray4::WHITE; (WIDTH * HEIGHT) as usize],
        update: FrameUpdate::Unchanged,
    };
    clock_ticks(&mut panel, &mut display);
    settings_status_clock_tick(&mut panel, &mut display);
    shrinking_device_meter(&mut panel, &mut display);
    navigation_idle(&mut panel, &mut display);
    clock_back_to_apps(&mut panel, &mut display);
    text_navigation(&mut panel, &mut display);
    keyboard_and_guest_changes(&mut panel, &mut display);
    system_clock(&mut panel, &mut display);
    twelve_hour_clock(&mut panel, &mut display);
    let view = |bitmap, fullscreen| {
        Some(Screen::App(AppView {
            title: "TRMNL".into(),
            message: "Connect to Wi-Fi to load your playlist.",
            bitmap,
            fullscreen,
            controls: ["Home", "Next", "Settings"],
        }))
    };
    let black = Bitmap::from_gray4(4, 3, &[0; 6]).unwrap();
    let gray = Bitmap::from_gray4(4, 3, &[0x88; 6]).unwrap();
    panel
        .present(&mut display, view(None, false), FrameUpdate::Clean)
        .unwrap();
    let notice = display.pixels.clone();
    for fullscreen in [true, false] {
        panel
            .present(
                &mut display,
                view(Some(black), fullscreen),
                FrameUpdate::Content,
            )
            .unwrap();
        assert_eq!(display.update, FrameUpdate::Clean);
        let slide = display.pixels.clone();
        assert_eq!(
            slide[(WIDTH * HEIGHT / 2 + WIDTH / 2) as usize],
            Gray4::BLACK
        );
        assert_eq!(panel.standby(&mut display, true).unwrap(), !fullscreen);
        assert_eq!(display.pixels == slide, fullscreen);
        assert_eq!(panel.standby(&mut display, false).unwrap(), !fullscreen);
        assert!(display.pixels == slide);
        panel
            .present(
                &mut display,
                view(Some(black), fullscreen),
                FrameUpdate::Content,
            )
            .unwrap();
        let mut policy = RefreshPolicy::default();
        let previous = display.packed();
        let hint = FrameUpdate::Image { fullscreen };
        assert_eq!(display.update, hint);
        assert_eq!(policy.next(&previous, &previous, hint, true), None);
        panel
            .present(
                &mut display,
                view(Some(gray), fullscreen),
                FrameUpdate::Content,
            )
            .unwrap();
        assert_eq!(display.update, hint);
        let current = display.packed();
        assert_eq!(
            policy.next(&previous, &current, display.update, true),
            Some(Refresh::SlowClear)
        );
        assert_eq!(policy.settle(), None);
        panel
            .present(&mut display, view(None, false), FrameUpdate::Content)
            .unwrap();
        assert_eq!(display.update, FrameUpdate::Clean);
        let stale = display
            .pixels
            .iter()
            .zip(&notice)
            .filter(|(a, b)| a != b)
            .count();
        assert_eq!(stale, 0, "fullscreen={fullscreen}");
    }
}
