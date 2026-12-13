use std::{convert::Infallible, time::Duration};

use embedded_graphics::{
    pixelcolor::{Gray4, GrayColor},
    prelude::*,
};
use mintley::drivers::display::{DisplayDriver, FrameUpdate, HEIGHT, WIDTH};
use mintley::os::{display::Bitmap, status::DeviceStatus, timer::View};
use mintley::ui::{
    AppCard, AppCardKind, AppTile, AppView, AppsView, Control, HomeView, KeyRow, Panel,
    SettingsView,
};
use slint::ModelRc;

#[derive(Default)]
struct PanelProbe {
    capture: Option<Vec<u8>>,
    drawn: usize,
    card_backgrounds: [Option<Gray4>; 4],
    levels: [usize; 16],
    first_key_pixels: Vec<Gray4>,
    footer_labels: [Option<(i32, i32)>; 3],
    status_divider_pixels: u32,
    wifi_ink: u32,
    percent_pixels: Vec<Gray4>,
    app_corners: [Option<Gray4>; 4],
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
                (1144, 342) => Some(1),
                (1144, 689) => Some(2),
                (1144, 915) => Some(3),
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
            if matches!(point.y, 68 | 1287) && (point.x == 0 || point.x == WIDTH as i32 - 1) {
                let row = usize::from(point.y == 1287);
                let column = usize::from(point.x != 0);
                self.app_corners[row * 2 + column] = Some(color);
            }
            if point.x == WIDTH as i32 / 2 {
                match point.y {
                    1 => self.top_center = Some(color),
                    700 => self.center = Some(color),
                    1198 => self.toast_sample = Some(color),
                    _ => {}
                }
            }
            // Stay inside the first key's text area, clear of its border.
            if (880..992).contains(&point.x) && (551..624).contains(&point.y) {
                self.first_key_pixels.push(color);
            }
            if point.y >= 1288 && color.luma() < 12 {
                let zone = point.x as usize / (WIDTH as usize / 3);
                let bounds = &mut self.footer_labels[zone];
                *bounds = Some(bounds.map_or((point.x, point.x), |(left, right)| {
                    (left.min(point.x), right.max(point.x))
                }));
            }
        }
        Ok(())
    }
}

fn assert_footer_alignment(probe: &PanelProbe, screen: &str) {
    for (zone, bounds) in probe.footer_labels.iter().enumerate() {
        let (left, right) = bounds.expect("touch zone must have a label");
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

    let mut home = PanelProbe::default();
    let entries = [
        AppCard {
            label: "Focus timer".into(),
            kind: AppCardKind::Timer,
            action: 0,
        },
        AppCard {
            label: "Settings".into(),
            kind: AppCardKind::Settings,
            action: 1,
        },
        AppCard {
            label: "TRMNL".into(),
            kind: AppCardKind::Trmnl,
            action: 2,
        },
        AppCard {
            label: "Apps".into(),
            kind: AppCardKind::Apps,
            action: 3,
        },
    ];
    assert!(
        panel
            .render_home(
                &mut home,
                HomeView {
                    status: "",
                    focus: 0,
                    entries: entries.into(),
                    timer: View::Running(23),
                    app_count: 4,
                    can_open: true,
                    wifi: "Connected".into(),
                    bluetooth: "Disconnected".into(),
                }
            )
            .unwrap()
    );
    assert_footer_alignment(&home, "Home");
    assert_eq!(home.card_backgrounds[0], Some(Gray4::new(14)));
    assert_eq!(home.card_backgrounds[1..], [Some(Gray4::WHITE); 3]);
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
    let row = &frame[320 * WIDTH as usize..321 * WIDTH as usize];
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
    for (fullscreen, expected_top) in [(false, Gray4::WHITE), (true, Gray4::BLACK)] {
        let mut surface = PanelProbe::default();
        panel
            .render_app(
                &mut surface,
                AppView {
                    title: "Test app".into(),
                    message: "",
                    bitmap: Some(bitmap),
                    fullscreen,
                    controls: ["Home", "Next", "Settings"],
                },
            )
            .unwrap();
        assert_eq!(surface.top_center, Some(expected_top));
        assert_eq!(surface.center, Some(Gray4::BLACK));
        assert_eq!(surface.app_corners, [Some(Gray4::BLACK); 4]);
        if !fullscreen {
            assert_eq!(surface.status_divider_pixels, WIDTH);
            assert_footer_alignment(&surface, "TRMNL playback");
        }
    }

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
            .present(&mut flash, Some(mintley::ui::Screen::Flash), true)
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
