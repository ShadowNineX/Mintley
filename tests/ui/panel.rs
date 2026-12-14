use std::{convert::Infallible, time::Duration};

use embedded_graphics::{
    pixelcolor::{Gray4, GrayColor},
    prelude::*,
};
use mintley::drivers::display::{DisplayDriver, FrameUpdate, HEIGHT, WIDTH};
use mintley::os::{
    display::{Bitmap, Rotation},
    status::DeviceStatus,
    timer::View,
};
use mintley::ui::{
    AppCard, AppCardKind, AppTile, AppView, AppsView, Control, HomeView, KeyRow, Panel,
    SettingsView,
};
use slint::ModelRc;

#[derive(Default)]
struct PanelProbe {
    update: Option<FrameUpdate>,
    capture: Option<Vec<u8>>,
    drawn: usize,
    card_backgrounds: [Option<Gray4>; 5],
    levels: [usize; 16],
    first_key_pixels: Vec<Gray4>,
    footer_labels: [Option<(i32, i32)>; 3],
    footer_rows: [Option<(i32, i32)>; 3],
    status_divider_pixels: u32,
    wifi_ink: u32,
    percent_pixels: Vec<Gray4>,
    top_center: Option<Gray4>,
    center: Option<Gray4>,
    toast_sample: Option<Gray4>,
}

impl DisplayDriver for PanelProbe {
    type Target = Self;
    type Error = Infallible;
    fn target(&mut self) -> &mut Self {
        self
    }
    fn present(&mut self, update: FrameUpdate) -> Result<bool, Infallible> {
        self.update = Some(update);
        Ok(update != FrameUpdate::Unchanged)
    }
}

impl OriginDimensions for PanelProbe {
    fn size(&self) -> Size {
        Size::new(WIDTH, HEIGHT)
    }
}

impl DrawTarget for PanelProbe {
    type Color = Gray4;
    type Error = Infallible;

    fn draw_iter<I>(&mut self, pixels: I) -> Result<(), Infallible>
    where
        I: IntoIterator<Item = Pixel<Gray4>>,
    {
        for Pixel(point, color) in pixels {
            if let Some(frame) = &mut self.capture {
                frame[point.y as usize * WIDTH as usize + point.x as usize] = color.luma() * 17;
            }
            self.levels[usize::from(color.luma())] += 1;
            self.drawn += 1;
            // Sample inside each Home card, away from borders and glyphs.
            let card = match (point.x, point.y) {
                (156, 342) => Some(0),
                (156, 622) => Some(1),
                (1000, 622) => Some(2),
                (156, 902) => Some(3),
                (1000, 902) => Some(4),
                _ => None,
            };
            if let Some(index) = card {
                self.card_backgrounds[index] = Some(color);
            }
            if point.y == 67 && color == Gray4::new(12) {
                self.status_divider_pixels += 1;
            }
            if point.y < 66
                && ((WIDTH as i32 - 290)..(WIDTH as i32 - 220)).contains(&point.x)
                && color.luma() < 8
            {
                self.wifi_ink += 1;
            }
            if point.y < 66 && ((WIDTH as i32 - 52)..(WIDTH as i32 - 32)).contains(&point.x) {
                self.percent_pixels.push(color);
            }
            if point.x == WIDTH as i32 / 2 {
                match point.y {
                    1 => self.top_center = Some(color),
                    700 => self.center = Some(color),
                    1220 => self.toast_sample = Some(color),
                    _ => {}
                }
            }
            // Stay inside the first key's text area, clear of its border.
            if (880..992).contains(&point.x) && (551..624).contains(&point.y) {
                self.first_key_pixels.push(color);
            }
            if point.y >= 1311 && color.luma() < 12 {
                let zone = point.x as usize / (WIDTH as usize / 3);
                let bounds = &mut self.footer_labels[zone];
                *bounds = Some(bounds.map_or((point.x, point.x), |(left, right)| {
                    (left.min(point.x), right.max(point.x))
                }));
                let rows = &mut self.footer_rows[zone];
                *rows = Some(rows.map_or((point.y, point.y), |(top, bottom)| {
                    (top.min(point.y), bottom.max(point.y))
                }));
            }
        }
        Ok(())
    }
}

fn assert_footer_alignment(probe: &PanelProbe, screen: &str) {
    for (zone, bounds) in probe.footer_labels.iter().enumerate() {
        let (left, right) = bounds.expect("touch zone must have a label");
        let (top, bottom) = probe.footer_rows[zone].unwrap();
        // The 96px footer includes the 3px divider. Allow for descenders.
        assert!(
            ((top + bottom) / 2 - 1357).abs() <= 7,
            "{screen} zone {zone} label spans rows {top} to {bottom}"
        );
        let actual_center = (left + right) / 2;
        let zone_center = (zone as i32 * 2 + 1) * WIDTH as i32 / 6;
        // Glyph side bearings can shift the visible bounds slightly.
        assert!(
            (actual_center - zone_center).abs() <= 8,
            "{screen} zone {zone} label centered at {actual_center}, expected near {zone_center}",
        );
    }
}

fn assert_runtime_keyboard_labels(panel: &mut Panel) {
    let mut render_key = |label: &str| {
        let view = SettingsView {
            keyboard: true,
            focus: -1,
            keys: vec![KeyRow {
                keys: ModelRc::from(
                    &[Control {
                        label: label.into(),
                        detail: Default::default(),
                        enabled: true,
                        action: 0,
                        ..Control::default()
                    }][..],
                ),
            }],
            ..SettingsView::default()
        };
        let mut probe = PanelProbe::default();
        assert!(panel.render_settings(&mut probe, view).unwrap());
        probe.first_key_pixels
    };
    let missing = render_key("\u{10ffff}");
    assert!(!missing.is_empty());
    for label in ["Å", "Ä", "Ö", "å", "ä", "ö", "`", "’", "…", "°"] {
        assert!(render_key(label) != missing, "missing glyph for {label}");
    }
}

#[test]
fn panel_renders_focus_and_keyboard_text() {
    let mut panel = Panel::new(|| Duration::ZERO).unwrap();
    let mut ready = PanelProbe::default();
    assert!(panel.render(&mut ready, View::Ready).unwrap());
    assert_eq!(ready.drawn, (WIDTH * HEIGHT) as usize);
    assert!(ready.levels[15] > 1_000_000);
    assert!(ready.levels[1] > 10_000);
    assert!(ready.levels.iter().filter(|&&count| count > 0).count() > 5);

    let mut paused = PanelProbe::default();
    assert!(panel.render(&mut paused, View::Paused(15)).unwrap());
    assert_ne!(paused.levels, ready.levels);

    panel.set_status(
        DeviceStatus::at(1_797_120_000_000 + 581 * 60_000, 0, Some(80), true)
            .with_wifi_rssi(Some(-60)),
    );
    let mut home = PanelProbe {
        capture: Some(vec![255; (WIDTH * HEIGHT) as usize]),
        ..PanelProbe::default()
    };
    let entries = [
        AppCard {
            label: "Clock".into(),
            detail: "09:41".into(),
            kind: AppCardKind::Clock,
            action: 0,
            row: 0,
            column: 0,
            wide: true,
        },
        AppCard {
            label: "TRMNL".into(),
            detail: "Your playlist".into(),
            kind: AppCardKind::Trmnl,
            action: 1,
            row: 1,
            column: 0,
            wide: false,
        },
        AppCard {
            label: "Apps".into(),
            detail: "4 apps".into(),
            kind: AppCardKind::Apps,
            action: 2,
            row: 1,
            column: 1,
            wide: false,
        },
        AppCard {
            label: "Device status".into(),
            detail: "Battery 80%".into(),
            kind: AppCardKind::Status,
            action: 3,
            row: 2,
            column: 0,
            wide: false,
        },
        AppCard {
            label: "Settings".into(),
            detail: "Connected".into(),
            kind: AppCardKind::Settings,
            action: 4,
            row: 2,
            column: 1,
            wide: false,
        },
    ];
    assert!(
        panel
            .render_home(
                &mut home,
                HomeView {
                    status: "",
                    focus: 0,
                    entries: entries.clone().into(),
                    app_count: 4,
                    can_open: true,
                    startup: "Home".into(),
                    page: 1,
                    pages: 1,
                }
            )
            .unwrap()
    );
    assert_footer_alignment(&home, "Home");
    assert_eq!(home.card_backgrounds, [Some(Gray4::WHITE); 5]);
    // Keep the entire original framebuffer across both status-only updates.
    // Only the crescent next to Wi-Fi should change, even on a full Slint draw.
    let mut standby = home;
    let awake = standby.capture.clone().unwrap();
    // Both sides of the colon need clear space even beside a wide numeral.
    for row in awake
        .as_chunks::<{ WIDTH as usize }>()
        .0
        .iter()
        .skip(240)
        .take(210)
    {
        assert!(row[495..518].iter().all(|&pixel| pixel == 255));
        assert!(row[577..593].iter().all(|&pixel| pixel == 255));
    }
    assert!(panel.standby(&mut standby, true).unwrap());
    assert_eq!(standby.update, Some(FrameUpdate::Content));
    assert!(!panel.standby(&mut standby, true).unwrap());
    let asleep = standby.capture.as_ref().unwrap();
    let mut changed = 0;
    for (i, (a, b)) in awake.iter().zip(asleep).enumerate() {
        if a != b {
            assert!((1535..1569).contains(&(i % WIDTH as usize)), "pixel {i}");
            assert!((17..51).contains(&(i / WIDTH as usize)), "pixel {i}");
            changed += 1;
        }
    }
    assert!(changed > 200);
    if std::env::var_os("MINTLEY_CAPTURE_HOME").is_some() {
        for (name, data) in [("home-screen", &awake), ("home-standby", asleep)] {
            let output = std::fs::File::create(format!("target/{name}.png")).unwrap();
            let mut png = png::Encoder::new(output, WIDTH, HEIGHT);
            png.set_color(png::ColorType::Grayscale);
            png.write_header().unwrap().write_image_data(data).unwrap();
        }
    }
    assert!(panel.standby(&mut standby, false).unwrap());
    assert_eq!(standby.update, Some(FrameUpdate::EraseIndicator));
    assert!(
        standby.capture.as_ref().unwrap() == &awake,
        "wake left residual ink"
    );
    // The first item can be compact. Moving a large clock below it must
    // preserve its size, without covering the next row or the touchbar.
    let mut compact = entries.clone();
    compact.swap(0, 1);
    compact.swap(1, 2);
    for (i, entry) in compact.iter_mut().enumerate() {
        entry.row = [0, 0, 1, 2, 2][i];
        entry.column = [0, 1, 0, 0, 1][i];
        entry.action = i as i32;
    }
    for (name, widgets) in [
        ("compact", compact.to_vec()),
        ("empty", vec![]),
        ("clock", vec![entries[0].clone()]),
    ] {
        let empty = widgets.is_empty();
        let mut frame = PanelProbe {
            capture: std::env::var_os("MINTLEY_CAPTURE_HOME")
                .map(|_| vec![255; (WIDTH * HEIGHT) as usize]),
            ..PanelProbe::default()
        };
        panel
            .render_home(
                &mut frame,
                HomeView {
                    status: "",
                    focus: i32::from(widgets.len() > 1),
                    entries: widgets,
                    app_count: 4,
                    can_open: !empty,
                    startup: "TRMNL".into(),
                    page: 1,
                    pages: if name == "compact" { 2 } else { 1 },
                },
            )
            .unwrap();
        assert_footer_alignment(&frame, name);
        if let Some(data) = frame.capture {
            let file = std::fs::File::create(format!("target/home-{name}.png")).unwrap();
            let mut png = png::Encoder::new(file, WIDTH, HEIGHT);
            png.set_color(png::ColorType::Grayscale);
            png.write_header().unwrap().write_image_data(&data).unwrap();
        }
    }
    let mut apps = PanelProbe::default();
    let entries = [
        AppTile {
            label: "Settings".into(),
            system: true,
            action: 1,
        },
        AppTile {
            label: "Clock".into(),
            system: false,
            action: 2,
        },
    ];
    assert!(
        panel
            .render_apps(
                &mut apps,
                AppsView {
                    entries: entries.into(),
                    status: "",
                    focus: 2,
                    page: 1,
                    pages: 2,
                    can_open: true,
                    can_remove: true,
                },
            )
            .unwrap()
    );
    assert_footer_alignment(&apps, "Apps");
    assert_footer_alignment(&ready, "Focus timer");
    assert_footer_alignment(&paused, "Paused timer");

    let mut settings = PanelProbe::default();
    assert!(
        panel
            .render_settings(&mut settings, SettingsView::default())
            .unwrap()
    );
    assert_footer_alignment(&settings, "Settings");
    assert_eq!(settings.status_divider_pixels, WIDTH);
    let mut menu = PanelProbe {
        capture: Some(vec![255; (WIDTH * HEIGHT) as usize]),
        ..PanelProbe::default()
    };
    use mintley::os::{navigation::NavigationInput, session::Session, wire};
    let mut session = Session::default();
    let _ = session.input(NavigationInput::Connectivity);
    let wire::Report::Resources(snapshot) =
        wire::decode_report("MINTLEY RESOURCES 131072 262144 5242880 8388608 6291456 9437184")
            .unwrap()
    else {
        panic!()
    };
    session.resources(snapshot);
    let mintley::ui::Screen::Settings(view) = session.next_frame(Duration::ZERO).unwrap().screen
    else {
        panic!()
    };
    panel.render_settings(&mut menu, view).unwrap();
    let frame = menu.capture.unwrap();
    let row = &frame[265 * WIDTH as usize..266 * WIDTH as usize];
    assert!(row[136] < 48);
    assert!(row[930..942].iter().all(|&pixel| pixel > 160));

    let _ = session.input(NavigationInput::Move(3));
    let _ = session.input(NavigationInput::Select);
    let mintley::ui::Screen::Settings(detail) = session.next_frame(Duration::ZERO).unwrap().screen
    else {
        panic!()
    };
    let mut storage = PanelProbe {
        capture: Some(vec![255; (WIDTH * HEIGHT) as usize]),
        ..PanelProbe::default()
    };
    panel.render_settings(&mut storage, detail).unwrap();
    let pixels = storage.capture.unwrap();
    if std::env::var_os("MINTLEY_CAPTURE_STORAGE").is_some() {
        for (name, data) in [("settings", &frame), ("storage", &pixels)] {
            let output = std::fs::File::create(format!("target/{name}.png")).unwrap();
            let mut png = png::Encoder::new(output, WIDTH, HEIGHT);
            png.set_color(png::ColorType::Grayscale);
            png.write_header().unwrap().write_image_data(data).unwrap();
        }
    }

    for (y, used_width) in [(460, 536), (788, 804), (1097, 603)] {
        let start = y * WIDTH as usize + 132;
        assert!(pixels[start + 25] < 48);
        assert!(pixels[start + used_width - 25] < 48);
        assert!((190..240).contains(&pixels[start + used_width + 25]));
    }
    let mut capture_session = |session: &mut Session, name: &str| {
        let mut probe = PanelProbe {
            capture: Some(vec![255; (WIDTH * HEIGHT) as usize]),
            ..Default::default()
        };
        panel
            .present_frame(&mut probe, session.next_frame(Duration::ZERO).unwrap())
            .unwrap();
        assert_footer_alignment(&probe, name);
        let data = probe.capture.unwrap();
        if std::env::var_os("MINTLEY_CAPTURE_STORAGE").is_some() {
            let file = std::fs::File::create(format!("target/{name}.png")).unwrap();
            let mut png = png::Encoder::new(file, WIDTH, HEIGHT);
            png.set_color(png::ColorType::Grayscale);
            png.write_header().unwrap().write_image_data(&data).unwrap();
        }
        data
    };
    let mut device = Session::on_device("TRMNL X");
    use mintley::os::apps::{Report, UserAppId};
    device.app(Report::CatalogStart(1));
    device.app(Report::CatalogEntry(UserAppId::parse("notes").unwrap()));
    device.app(Report::CatalogEnd);
    let focus_only = |a: &[u8], b: &[u8]| {
        use mintley::drivers::display::{Refresh, RefreshPolicy};
        let pack = |p: &[u8]| {
            p.as_chunks::<2>()
                .0
                .iter()
                .map(|p| (p[0] & 0xf0) | (p[1] >> 4))
                .collect::<Vec<_>>()
        };
        if let Some((index, colors)) = a
            .iter()
            .zip(b)
            .enumerate()
            .find(|(_, (a, b))| a != b && !matches!((**a, **b), (0, 255) | (255, 0)))
        {
            panic!(
                "Unexpected gray focus change at {}, {}: {colors:?}",
                index % WIDTH as usize,
                index / WIDTH as usize
            );
        }
        let mut policy = RefreshPolicy::default();
        assert_eq!(
            policy.next(&pack(a), &pack(b), FrameUpdate::Marker, true),
            Some(Refresh::Marker(Default::default()))
        );
        assert_eq!(a.iter().zip(b).filter(|(a, b)| a != b).count(), 2 * 420);
        assert_eq!(policy.settle(), None);
    };
    device.enable_flash_mode();
    let connected = || {
        mintley::apps::settings::Report::from_line("MINTLEY RADIO WIFI STATE connected 192.0.2.14")
            .unwrap()
    };
    device.status(DeviceStatus::at(0, 0, Some(100), true));
    device.radio(connected());
    device.resources(snapshot);
    let first = capture_session(&mut device, "home-first");
    let _ = device.input(NavigationInput::Move(1));
    let second = capture_session(&mut device, "home-next");
    focus_only(&first, &second);
    for _ in 0..2 {
        let _ = device.input(NavigationInput::Move(1));
    }
    let _ = device.input(NavigationInput::Select);
    let overview = capture_session(&mut device, "device-status");
    for top in [732, 892, 1052] {
        let line = |y: usize| &overview[y * WIDTH as usize..(y + 1) * WIDTH as usize];
        assert!((top..top + 60).any(|y| line(y)[132..450].iter().any(|&v| v < 60)));
        assert!((top + 64..top + 80).all(|y| line(y).iter().all(|&v| v > 240)));
        assert!(line(top + 90)[136] < 48);
    }
    let _ = device.input(NavigationInput::Connectivity);
    device.startup(Some(mintley::os::apps::AppId::Trmnl));
    for _ in 0..7 {
        let _ = device.input(NavigationInput::Move(1));
    }
    let page = capture_session(&mut device, "settings-page-two");
    let _ = device.input(NavigationInput::Move(1));
    let following = capture_session(&mut device, "settings-focus");
    focus_only(&page, &following);
    let rows = |y: usize| &page[y * WIDTH as usize..(y + 1) * WIDTH as usize];
    assert!((105..170).any(|y| rows(y)[1340..1740].iter().any(|&v| v < 150)));
    // The title and page counter must both clear the horizontal rule.
    for y in 179..198 {
        assert!(
            rows(y)[132..1740].iter().all(|&v| v > 240),
            "header overlaps divider at {y}"
        );
    }
    let mut trmnl = Session::on_device("TRMNL X");
    trmnl.status(DeviceStatus::at(0, 0, Some(83), true));
    trmnl.radio(connected());
    let _ = trmnl.input(NavigationInput::Move(1));
    let _ = trmnl.input(NavigationInput::Select);
    let _ = trmnl.input(NavigationInput::Connectivity);
    use mintley::apps::trmnl::{
        PlayerUpdate,
        wire::{AccountStatus, Source},
    };
    trmnl.trmnl(PlayerUpdate::Preferences {
        source: Source::Cloud,
        seconds: 900,
        fullscreen: false,
    });
    for _ in 0..6 {
        let _ = trmnl.input(NavigationInput::Vertical(1));
    }
    let _ = trmnl.input(NavigationInput::Select);
    trmnl.trmnl(PlayerUpdate::Account(AccountStatus::Setup));
    capture_session(&mut trmnl, "trmnl-device");
    let mut wifi = Session::on_device("TRMNL X");
    wifi.status(DeviceStatus::at(0, 0, Some(83), true));
    wifi.radio(connected());
    let _ = wifi.input(NavigationInput::Connectivity);
    let _ = wifi.input(NavigationInput::Select);
    capture_session(&mut wifi, "wifi-address");

    let mut render_indicators = |percent, online, rssi| {
        panel.set_status(DeviceStatus::at(0, 0, Some(percent), online).with_wifi_rssi(rssi));
        let mut probe = PanelProbe::default();
        assert!(
            panel
                .render_settings(&mut probe, SettingsView::default())
                .unwrap()
        );
        probe
    };
    let offline = render_indicators(0, false, None);
    let unknown = render_indicators(100, true, None);
    let weak = render_indicators(100, true, Some(-90));
    let fair = render_indicators(100, true, Some(-72));
    let strong = render_indicators(100, true, Some(-50));
    let levels = [
        offline.wifi_ink,
        unknown.wifi_ink,
        weak.wifi_ink,
        fair.wifi_ink,
        strong.wifi_ink,
    ];
    assert!(
        levels.windows(2).all(|pair| pair[0] < pair[1]),
        "{levels:?}"
    );
    assert!(strong.percent_pixels.iter().any(|pixel| pixel.luma() < 8));
    assert_eq!(strong.percent_pixels, offline.percent_pixels);

    let bitmap = Bitmap::from_gray4(4, 3, &[0; 6]).unwrap();
    // A black slide makes both stretching and stale margins easy to detect.
    for (slide, fullscreen, left, top, width, height) in [
        (bitmap, false, 109, 68, 1653, 1240),
        (bitmap, true, 0, 0, 1872, 1404),
        (
            bitmap.rotated(Rotation::Clockwise),
            false,
            471,
            68,
            930,
            1240,
        ),
        (
            Bitmap::from_gray4(16, 9, &[0; 72]).unwrap(),
            false,
            0,
            161,
            1872,
            1053,
        ),
    ] {
        let mut surface = PanelProbe {
            capture: Some(vec![127; (WIDTH * HEIGHT) as usize]),
            ..Default::default()
        };
        // Each probe starts with a fresh buffer, including the status bar.
        panel.set_status(DeviceStatus::at(width as u64 * 60_000, 0, Some(100), true));
        panel
            .render_app(
                &mut surface,
                AppView {
                    title: "Test app".into(),
                    message: "",
                    bitmap: Some(slide),
                    fullscreen,
                    controls: ["Home", "Next", "Settings"],
                },
            )
            .unwrap();
        let expected_top = if fullscreen {
            Gray4::BLACK
        } else {
            Gray4::WHITE
        };
        assert_eq!(surface.top_center, Some(expected_top));
        assert_eq!(surface.center, Some(Gray4::BLACK));
        let frame = surface.capture.as_ref().unwrap();
        let rows = if fullscreen { 0..1404 } else { 68..1308 };
        for y in rows {
            let row = &frame[y * WIDTH as usize..(y + 1) * WIDTH as usize];
            if (top..top + height).contains(&y) {
                assert!(row[..left].iter().all(|&p| p == 255), "left edge at {y}");
                assert!(
                    row[left..left + width].iter().all(|&p| p == 0),
                    "image at {y}"
                );
                assert!(
                    row[left + width..].iter().all(|&p| p == 255),
                    "right edge at {y}"
                );
            } else {
                assert!(row.iter().all(|&p| p == 255), "horizontal margin at {y}");
            }
        }
        if !fullscreen {
            assert_eq!(surface.status_divider_pixels, WIDTH);
            assert_footer_alignment(&surface, "TRMNL playback");
        } else {
            assert!(!panel.standby(&mut surface, true).unwrap());
            assert!(!panel.standby(&mut surface, false).unwrap());
        }
    }

    // Hide the labels globally, keeping the clock and touchbar. The four
    // source corners must all survive downscaling to 1781 x 1336.
    panel.set_navigation_hidden(true);
    let mut menu = PanelProbe::default();
    panel
        .render_settings(&mut menu, SettingsView::default())
        .unwrap();
    assert_eq!(menu.footer_labels, [None; 3]);
    assert_eq!(menu.status_divider_pixels, WIDTH);
    let mut pixels = vec![0; (WIDTH * HEIGHT / 2) as usize];
    let end = pixels.len() - 1;
    pixels[0] = 1;
    pixels[(WIDTH / 2 - 1) as usize] = 0x20;
    pixels[end + 1 - WIDTH as usize / 2] = 3;
    pixels[end] = 0x40;
    let mut surface = PanelProbe {
        capture: Some(vec![127; (WIDTH * HEIGHT) as usize]),
        ..Default::default()
    };
    let app_frame = |minute, status_only| mintley::os::session::Frame {
        time_format: Default::default(),
        screen: mintley::ui::Screen::App(AppView {
            title: "TRMNL".into(),
            message: "",
            bitmap: Bitmap::from_gray4(WIDTH, HEIGHT, &pixels),
            fullscreen: false,
            controls: ["Home", "Next", "Settings"],
        }),
        navigation_hidden: true,
        status_only,
        update: FrameUpdate::Content,
        status: DeviceStatus::at(minute, 0, Some(100), true),
        toast: "",
    };
    panel
        .present_frame(&mut surface, app_frame(0, false))
        .unwrap();
    assert_eq!(surface.update, Some(FrameUpdate::Clean));
    let frame = surface.capture.as_ref().unwrap();
    let pixel = |x: usize, y: usize| frame[y * WIDTH as usize + x];
    assert_eq!(
        [
            pixel(45, 68),
            pixel(1825, 68),
            pixel(45, 1403),
            pixel(1825, 1403)
        ],
        [17, 34, 51, 68]
    );
    assert_eq!([pixel(44, 700), pixel(1826, 700)], [255; 2]);
    let mut clock = PanelProbe::default();
    panel
        .present_frame(&mut clock, app_frame(60_000, true))
        .unwrap();
    assert!(clock.drawn > 0 && clock.drawn <= WIDTH as usize * 68);
    assert!(clock.center.is_none());
    assert_eq!(clock.update, Some(FrameUpdate::Content));
    panel.set_navigation_hidden(false);
    panel.set_toast("Notes ready");
    let mut surface = PanelProbe::default();
    panel
        .render_app(
            &mut surface,
            AppView {
                title: "Test app".into(),
                message: "",
                bitmap: Some(Bitmap::from_gray4(4, 3, &[0xff; 6]).unwrap()),
                fullscreen: false,
                controls: ["Home", "Next", "Settings"],
            },
        )
        .unwrap();
    assert!(surface.toast_sample.unwrap().luma() < 8);
    assert_footer_alignment(&surface, "App with toast");
    panel.set_toast("");

    assert_runtime_keyboard_labels(&mut panel);

    let mut flash = PanelProbe {
        capture: Some(vec![255; (WIDTH * HEIGHT) as usize]),
        ..Default::default()
    };
    assert!(
        panel
            .present(
                &mut flash,
                Some(mintley::ui::Screen::Flash),
                FrameUpdate::Scene
            )
            .unwrap()
    );
    assert_eq!(flash.status_divider_pixels, 0);
    assert_eq!(flash.footer_labels, [None; 3]);
    assert!(flash.levels[1] > 10000);
    if std::env::var_os("MINTLEY_CAPTURE_FLASH").is_some() {
        let output = std::fs::File::create("target/flash-screen.png").unwrap();
        let mut png = png::Encoder::new(output, WIDTH, HEIGHT);
        png.set_color(png::ColorType::Grayscale);
        png.write_header()
            .unwrap()
            .write_image_data(&flash.capture.unwrap())
            .unwrap();
    }
}
