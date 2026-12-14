extern crate alloc;

pub use crate as ui;
pub use mintley_apps as apps;
pub use mintley_core as os;
pub use mintley_hal as drivers;
#[path = "../os/session/mod.rs"]
pub mod session;
pub use mintley_api::native::views::AppView;

mod compositor;

use alloc::{boxed::Box, format, rc::Rc, string::String, vec, vec::Vec};
use core::{ops::Range, time::Duration};

use crate::drivers::display::{DisplayDriver, FrameUpdate, HEIGHT, WIDTH};
use crate::os::status::DeviceStatus;
use embedded_graphics::{pixelcolor::Gray4, prelude::*, primitives::Rectangle};
use mintley_api::native::focus::{SESSION_MINUTES, View};
use slint::{
    ComponentHandle, Model, ModelRc, PhysicalSize, PlatformError, SharedString, VecModel,
    platform::{
        Platform, WindowAdapter, set_platform,
        software_renderer::{
            LineBufferProvider, MinimalSoftwareWindow, RepaintBufferType, Rgb565Pixel,
        },
    },
};

slint::include_modules!();

#[derive(Default)]
pub struct SettingsView {
    pub title: SharedString,
    pub status: SharedString,
    pub label: SharedString,
    pub empty: SharedString,
    pub page: SharedString,
    pub mask: SharedString,
    pub focus: i32,
    pub keyboard: bool,
    pub menu: bool,
    pub compact: bool,
    pub controls: Vec<Control>,
    pub entries: Vec<Control>,
    pub keys: Vec<KeyRow>,
    pub usage: Vec<Usage>,
}

impl From<apps::views::SettingsView> for SettingsView {
    fn from(view: apps::views::SettingsView) -> Self {
        fn control(value: apps::views::Control) -> Control {
            Control {
                label: value.label.into(),
                detail: value.detail.into(),
                enabled: value.enabled,
                toggle: value.toggle,
                checked: value.checked,
                action: value.action,
            }
        }
        Self {
            title: view.title.into(),
            status: view.status.into(),
            label: view.label.into(),
            empty: view.empty.into(),
            page: view.page.into(),
            mask: view.mask.into(),
            focus: view.focus,
            keyboard: view.keyboard,
            menu: view.menu,
            compact: view.compact,
            controls: view.controls.into_iter().map(control).collect(),
            entries: view.entries.into_iter().map(control).collect(),
            keys: view
                .keys
                .into_iter()
                .map(|row| KeyRow {
                    keys: ModelRc::from(
                        row.keys
                            .into_iter()
                            .map(control)
                            .collect::<Vec<_>>()
                            .as_slice(),
                    ),
                })
                .collect(),
            usage: view
                .usage
                .into_iter()
                .map(|value| Usage {
                    amount: value.amount.into(),
                    remaining: value.remaining.into(),
                    percent: value.percent.into(),
                    fraction: value.fraction,
                })
                .collect(),
        }
    }
}
pub struct HomeView<'a> {
    pub status: &'a str,
    pub focus: i32,
    pub entries: Vec<AppCard>,
    pub app_count: usize,
    pub can_open: bool,
    pub startup: String,
    pub page: i32,
    pub pages: i32,
}

pub struct AppsView<'a> {
    pub entries: Vec<AppTile>,
    pub status: &'a str,
    pub focus: i32,
    pub page: i32,
    pub pages: i32,
    pub can_open: bool,
    pub can_remove: bool,
}

pub enum Screen<'a> {
    Flash,
    DeviceStatus(DeviceDetails, Vec<Usage>),
    SshSetup(&'a str),
    Home(HomeView<'a>),
    Clock(crate::apps::clock::View),
    Timer(View),
    Settings(SettingsView),
    App(AppView<'a>),
    Apps(AppsView<'a>),
}

pub struct Panel {
    component: FocusPanel,
    clock_glyphs: Rc<VecModel<SharedString>>,
    calendar_day: core::cell::Cell<Option<u32>>,
    window: Rc<MinimalSoftwareWindow>,
    scanline: Box<[Rgb565Pixel]>,
}

impl Panel {
    /// Create the panel on the thread that will render it.
    pub fn new(clock: impl Fn() -> Duration + 'static) -> Result<Self, PlatformError> {
        Self::with_buffer(clock, RepaintBufferType::NewBuffer)
    }

    /// The physical driver retains its four-bit source through every update.
    pub fn retained(clock: impl Fn() -> Duration + 'static) -> Result<Self, PlatformError> {
        Self::with_buffer(clock, RepaintBufferType::ReusedBuffer)
    }

    fn with_buffer(
        clock: impl Fn() -> Duration + 'static,
        buffer: RepaintBufferType,
    ) -> Result<Self, PlatformError> {
        let window = MinimalSoftwareWindow::new(buffer);
        set_platform(Box::new(PanelPlatform {
            window: window.clone(),
            clock: Box::new(clock),
        }))
        .map_err(|error| PlatformError::from(format!("{error:?}")))?;
        let component = FocusPanel::new()?;
        component
            .global::<Navigation>()
            .set_focus_arrow(focus_arrow());
        component
            .global::<Navigation>()
            .set_bar_height(compositor::FOOTER_HEIGHT as f32);
        component.set_toast_width(compositor::TOAST_WIDTH as f32);
        component.set_toast_height(compositor::TOAST_HEIGHT as f32);
        component.set_toast_windowed_top(compositor::toast_top(false) as f32);
        component.set_toast_fullscreen_top(compositor::toast_top(true) as f32);
        window.set_size(PhysicalSize::new(WIDTH, HEIGHT));
        component.show()?;
        Ok(Self {
            component,
            clock_glyphs: Rc::new(VecModel::default()),
            calendar_day: core::cell::Cell::new(None),
            window,
            scanline: vec![Rgb565Pixel(0); WIDTH as usize].into_boxed_slice(),
        })
    }

    pub fn set_status(&self, status: DeviceStatus) {
        self.set_status_formatted(status, Default::default());
    }

    fn set_status_formatted(&self, status: DeviceStatus, format: crate::os::clock::TimeFormat) {
        if self.calendar_day.replace(status.local_day) != status.local_day {
            if let Some(week) = status.local_day.and_then(crate::os::clock::week) {
                let names = [
                    "Monday",
                    "Tuesday",
                    "Wednesday",
                    "Thursday",
                    "Friday",
                    "Saturday",
                    "Sunday",
                ];
                let label = format!(
                    "{}, {} {}",
                    names[week.weekday], week.days[week.weekday], week.month
                );
                let days: [CalendarDay; 7] = core::array::from_fn(|i| CalendarDay {
                    initial: names[i][..1].into(),
                    date: i32::from(week.days[i]),
                    today: i == week.weekday,
                });
                self.component.set_date_label(label.into());
                self.component.set_week(ModelRc::from(days.as_slice()));
            } else {
                self.component.set_week(ModelRc::default());
                self.component.set_date_label(SharedString::default());
            }
        }
        let clock = status
            .minute
            .map_or_else(|| "--:--".into(), |minute| format.format(minute));
        self.component.set_clock_label(clock.into());
        self.component.set_wifi_bars(i32::from(status.wifi_bars));
        self.component
            .set_battery(status.battery.map(i32::from).unwrap_or(-1));
    }

    pub fn set_toast(&self, message: &str) {
        self.component.set_toast_label(message.into());
    }

    pub fn set_navigation_hidden(&self, hidden: bool) {
        self.component.global::<Navigation>().set_hidden(hidden);
    }

    /// Standby is a property of the retained status bar. It must not
    /// overwrite the app bitmap or draw on a fullscreen slide.
    pub fn standby<D: DisplayDriver>(
        &mut self,
        driver: &mut D,
        enabled: bool,
    ) -> Result<bool, D::Error>
    where
        D::Target: DrawTarget<Color = Gray4, Error = D::Error>,
    {
        if self.component.get_standby() == enabled {
            return Ok(false);
        }
        self.component.set_standby(enabled);
        if self.component.get_surface() == Surface::Flash
            || (self.component.get_surface() == Surface::App && self.component.get_app_fullscreen())
        {
            return Ok(false);
        }
        self.present_status(
            driver,
            if enabled {
                FrameUpdate::Content
            } else {
                FrameUpdate::EraseIndicator
            },
        )
    }

    fn present_status<D: DisplayDriver>(
        &mut self,
        driver: &mut D,
        update: FrameUpdate,
    ) -> Result<bool, D::Error>
    where
        D::Target: DrawTarget<Color = Gray4, Error = D::Error>,
    {
        // Both drivers retain the bitmap. Protect it even if Slint asks
        // to repaint more than the changed labels.
        let bar = Rectangle::new(
            Point::zero(),
            Size::new(WIDTH, crate::drivers::display::STATUS_HEIGHT),
        );
        let drawn = self.draw(&mut driver.target().clipped(&bar))?;
        driver.present(if drawn {
            update
        } else {
            FrameUpdate::Unchanged
        })
    }

    pub fn present_frame<D: DisplayDriver>(
        &mut self,
        driver: &mut D,
        frame: crate::session::Frame<'_>,
    ) -> Result<bool, D::Error>
    where
        D::Target: DrawTarget<Color = Gray4, Error = D::Error>,
    {
        self.set_status_formatted(frame.status, frame.time_format);
        self.set_navigation_hidden(frame.navigation_hidden);
        self.set_toast(frame.toast);
        if frame.status_only {
            return self.present_status(driver, FrameUpdate::Content);
        }
        self.present(driver, Some(frame.screen), frame.update)
    }

    /// Some destinations share a Slint surface. Compare the layout before
    /// binding new data so a page turn cannot look like a small text edit.
    fn layout_changed(&self, screen: &Screen<'_>) -> bool {
        let panel = &self.component;
        match screen {
            Screen::Home(view) => panel.get_home_page() != view.page,
            Screen::Apps(view) => panel.get_apps_page() != view.page,
            Screen::Settings(view) => {
                panel.get_network_title() != view.title
                    || panel.get_keyboard_visible() != view.keyboard
                    || panel.get_settings_menu_visible() != view.menu
                    || (view.menu && panel.get_network_status() != view.status)
                    || panel.get_page_label() != view.page
            }
            Screen::Clock(view) => {
                let old = panel.get_clock_face();
                old.alert != view.alert || old.tab != view.tab as i32
            }
            Screen::App(view) => {
                panel.get_app_has_image() != view.bitmap.is_some()
                    || panel.get_app_fullscreen() != view.fullscreen
            }
            Screen::Timer(_) | Screen::DeviceStatus(..) | Screen::Flash | Screen::SshSetup(_) => {
                false
            }
        }
    }

    fn selection_changed(&self, screen: &Screen<'_>) -> bool {
        match screen {
            Screen::Home(view) => self.component.get_home_focus() != view.focus,
            Screen::Apps(view) => self.component.get_apps_focus() != view.focus,
            Screen::Settings(view) => self.component.get_focused_action() != view.focus,
            _ => false,
        }
    }

    pub fn present<D>(
        &mut self,
        driver: &mut D,
        screen: Option<Screen<'_>>,
        mut update: FrameUpdate,
    ) -> Result<bool, D::Error>
    where
        D: DisplayDriver,
        D::Target: DrawTarget<Color = Gray4, Error = D::Error>,
    {
        if !matches!(&screen, Some(Screen::SshSetup(_))) {
            self.component.set_ssh_code(ModelRc::default());
        }
        let previous = self.component.get_surface();
        let layout_changed = matches!(update, FrameUpdate::Content | FrameUpdate::Widgets)
            && screen
                .as_ref()
                .is_some_and(|screen| self.layout_changed(screen));
        let selection_changed = update == FrameUpdate::Content
            && screen
                .as_ref()
                .is_some_and(|screen| self.selection_changed(screen));
        let frame = driver.target();
        let rendered = match screen {
            Some(Screen::SshSetup(code)) => {
                self.component.set_surface(Surface::SshSetup);
                let glyphs: Vec<SharedString> =
                    code.chars().map(|ch| ch.to_string().into()).collect();
                self.component
                    .set_ssh_code(ModelRc::from(glyphs.as_slice()));
                self.draw(frame)?
            }
            Some(Screen::Flash) => {
                self.component.set_surface(Surface::Flash);
                self.draw(frame)?
            }
            Some(Screen::DeviceStatus(details, usage)) => {
                self.component.set_surface(Surface::Overview);
                self.component.set_details(details);
                if !same_rows(&self.component.get_usage(), &usage) {
                    self.component.set_usage(ModelRc::from(usage.as_slice()));
                }
                self.draw(frame)?
            }
            Some(Screen::Home(view)) => self.render_home(frame, view)?,
            Some(Screen::Clock(view)) => self.render_clock(frame, view)?,
            Some(Screen::Timer(view)) => self.render(frame, view)?,
            Some(Screen::Settings(view)) => self.render_settings(frame, view)?,
            Some(Screen::App(view)) => self.render_app(frame, view)?,
            Some(Screen::Apps(view)) => self.render_apps(frame, view)?,
            None => false,
        };
        // A sparse page can replace the whole screen while changing very
        // little ink. Never downgrade a scene change, even during preview.
        let current = self.component.get_surface();
        if update == FrameUpdate::Scene
            || layout_changed
            || (previous != current
                && matches!(update, FrameUpdate::Content | FrameUpdate::Widgets))
        {
            update = FrameUpdate::Clean;
        } else if update == FrameUpdate::Content
            && current == Surface::App
            && self.component.get_app_has_image()
        {
            update = FrameUpdate::Image {
                fullscreen: self.component.get_app_fullscreen(),
            };
        } else if rendered && selection_changed {
            update = if current == Surface::Settings && self.component.get_keyboard_visible() {
                FrameUpdate::Selection
            } else {
                FrameUpdate::Marker
            };
        } else if rendered
            && update == FrameUpdate::Content
            && matches!(
                current,
                Surface::Clock
                    | Surface::Home
                    | Surface::Apps
                    | Surface::Settings
                    | Surface::Overview
                    | Surface::Timer
            )
        {
            update = FrameUpdate::Text;
        } else if !rendered && update == FrameUpdate::Content {
            update = FrameUpdate::Unchanged;
        }
        driver.present(update)
    }

    pub fn render_app<T: DrawTarget<Color = Gray4>>(
        &mut self,
        target: &mut T,
        view: AppView<'_>,
    ) -> Result<bool, T::Error> {
        self.component.set_surface(Surface::App);
        self.component.set_app_fullscreen(view.fullscreen);
        self.component.set_app_has_image(view.bitmap.is_some());
        self.component.set_app_title(view.title.into());
        self.component.set_app_message(view.message.into());
        self.component.set_app_left(view.controls[0].into());
        self.component.set_app_center(view.controls[1].into());
        self.component.set_app_right(view.controls[2].into());
        let drawn = self.draw(target)?;
        if let Some(bitmap) = view.bitmap {
            compositor::compose(
                target,
                bitmap,
                view.fullscreen,
                self.component.global::<Navigation>().get_hidden(),
                !self.component.get_toast_label().is_empty(),
            )?;
            Ok(true)
        } else {
            Ok(drawn)
        }
    }

    pub fn render_settings<T: DrawTarget<Color = Gray4>>(
        &mut self,
        target: &mut T,
        view: SettingsView,
    ) -> Result<bool, T::Error> {
        self.component.set_surface(Surface::Settings);
        if !same_rows(&self.component.get_usage(), &view.usage) {
            self.component
                .set_usage(ModelRc::from(view.usage.as_slice()));
        }
        self.component.set_keyboard_visible(view.keyboard);
        self.component.set_settings_menu_visible(view.menu);
        self.component.set_settings_compact(view.compact);
        self.component.set_network_title(view.title);
        self.component.set_network_status(view.status);
        self.component.set_network_label(view.label);
        self.component.set_network_empty(view.empty);
        self.component.set_page_label(view.page);
        self.component.set_password_mask(view.mask);
        self.component.set_focused_action(view.focus);
        if !same_rows(&self.component.get_network_controls(), &view.controls) {
            self.component
                .set_network_controls(ModelRc::from(view.controls.as_slice()));
        }
        if !same_rows(&self.component.get_network_entries(), &view.entries) {
            self.component
                .set_network_entries(ModelRc::from(view.entries.as_slice()));
        }
        if !view.keys.is_empty() || self.component.get_key_rows().row_count() != 0 {
            self.component
                .set_key_rows(ModelRc::from(view.keys.as_slice()));
        }
        self.draw(target)
    }

    pub fn render_home<T: DrawTarget<Color = Gray4>>(
        &mut self,
        target: &mut T,
        view: HomeView<'_>,
    ) -> Result<bool, T::Error> {
        self.component.set_surface(Surface::Home);
        self.component.set_home_status(view.status.into());
        self.component.set_home_focus(view.focus);
        self.component.set_home_can_open(view.can_open);
        if !same_rows(&self.component.get_home_entries(), &view.entries) {
            let clock = view.entries.iter().find(|e| e.kind == AppCardKind::Clock);
            self.component.set_home_shows_time(clock.is_some());
            if let Some(clock) = clock {
                let (digits, period) = split_period(&clock.detail);
                self.component.set_home_clock(clock_digits(digits));
                self.component.set_home_period(period.into());
            }
            self.component
                .set_home_entries(ModelRc::from(view.entries.as_slice()));
        }
        self.component.set_home_startup(view.startup.into());
        self.component.set_home_page(view.page);
        self.component.set_home_pages(view.pages);
        self.draw(target)
    }

    pub fn render_clock<T: DrawTarget<Color = Gray4>>(
        &mut self,
        target: &mut T,
        view: crate::apps::clock::View,
    ) -> Result<bool, T::Error> {
        let rows: Vec<_> = view
            .rows
            .into_iter()
            .filter(|(label, value)| !label.is_empty() || !value.is_empty())
            .map(|(label, value)| ClockRow {
                label: label.into(),
                value: value.into(),
            })
            .collect();
        let [left, center, right] = view.controls;
        self.component.set_surface(Surface::Clock);
        // A new model invalidates the entire Clock screen on Slint's reused
        // buffer. Update individual repeater rows for live seconds instead.
        let (digits, period) = split_period(&view.digits);
        let glyphs = &self.clock_glyphs;
        if glyphs.row_count() != digits.chars().count() {
            glyphs.set_vec(
                digits
                    .chars()
                    .map(|c| c.to_string().into())
                    .collect::<Vec<_>>(),
            );
        } else {
            for (i, c) in digits.chars().enumerate() {
                if glyphs.row_data(i).is_none_or(|old| !old.starts_with(c)) {
                    glyphs.set_row_data(i, c.to_string().into());
                }
            }
        }
        let previous = self.component.get_clock_face();
        let next = ClockFace {
            tab: view.tab as i32,
            alert: view.alert,
            heading: view.title.into(),
            digits: glyphs.clone().into(),
            period: period.into(),
            field: view.field.map_or(-1, |field| field as i32),
            detail: view.detail.into(),
            rows: if same_rows(&previous.rows, &rows) {
                previous.rows.clone()
            } else {
                ModelRc::from(rows.as_slice())
            },
            left: left.into(),
            center: center.into(),
            right: right.into(),
        };
        if previous != next {
            self.component.set_clock_face(next);
        }
        self.draw(target)
    }

    pub fn render<T: DrawTarget<Color = Gray4>>(
        &mut self,
        target: &mut T,
        view: View,
    ) -> Result<bool, T::Error> {
        self.component.set_surface(Surface::Timer);
        self.update_timer(view);
        self.draw(target)
    }

    pub fn render_apps<T: DrawTarget<Color = Gray4>>(
        &mut self,
        target: &mut T,
        view: AppsView<'_>,
    ) -> Result<bool, T::Error> {
        self.component.set_surface(Surface::Apps);
        if !same_rows(&self.component.get_apps_entries(), &view.entries) {
            self.component
                .set_apps_entries(ModelRc::from(view.entries.as_slice()));
        }
        self.component.set_apps_focus(view.focus);
        self.component.set_apps_page(view.page);
        self.component.set_apps_pages(view.pages);
        self.component.set_apps_status(view.status.into());
        self.component.set_apps_can_open(view.can_open);
        self.component.set_apps_can_remove(view.can_remove);
        self.draw(target)
    }

    fn update_timer(&self, view: View) {
        let (status, minutes) = match view {
            View::Ready => (FocusStatus::Ready, SESSION_MINUTES),
            View::Running(minutes) => (FocusStatus::Running, minutes),
            View::Paused(minutes) => (FocusStatus::Paused, minutes),
            View::Finished => (FocusStatus::Complete, 0),
        };
        self.component.set_status(status);
        self.component.set_digits(format!("{minutes:02}").into());
        self.component.set_elapsed(
            f32::from(SESSION_MINUTES.saturating_sub(minutes)) / f32::from(SESSION_MINUTES),
        );
    }

    fn draw<T: DrawTarget<Color = Gray4>>(&mut self, target: &mut T) -> Result<bool, T::Error> {
        slint::platform::update_timers_and_animations();
        let mut error = None;
        let drawn = self.window.draw_if_needed(|renderer| {
            renderer.render_by_line(Scanlines {
                target,
                buffer: &mut self.scanline,
                error: &mut error,
            });
        });
        match error {
            Some(error) => Err(error),
            None => Ok(drawn),
        }
    }
}

// Share one small binary cursor across all rows. Antialiasing the diagonal
// would turn a simple three-pass move into an eight-pass grayscale edit.
fn focus_arrow() -> slint::Image {
    let mut image = slint::SharedPixelBuffer::<slint::Rgb8Pixel>::new(20, 40);
    let (rows, _) = image.make_mut_slice().as_chunks_mut::<20>();
    for (y, row) in rows.iter_mut().enumerate() {
        let width = (y + 1).min(40 - y);
        row[width..].fill(slint::Rgb8Pixel::new(255, 255, 255));
    }
    slint::Image::from_rgb8(image)
}

// Replacing a Slint model invalidates the entire repeater on the X.
// Retain equal rows so a focus move only invalidates the markers.
fn same_rows<T: Clone + PartialEq + 'static>(model: &ModelRc<T>, rows: &[T]) -> bool {
    model.row_count() == rows.len() && model.iter().eq(rows.iter().cloned())
}

fn split_period(reading: &str) -> (&str, &str) {
    reading.split_once(' ').unwrap_or((reading, ""))
}

fn clock_digits(text: &str) -> ModelRc<SharedString> {
    let digits: Vec<SharedString> = text.chars().map(|ch| ch.to_string().into()).collect();
    ModelRc::from(digits.as_slice())
}

struct PanelPlatform {
    window: Rc<MinimalSoftwareWindow>,
    clock: Box<dyn Fn() -> Duration>,
}

impl Platform for PanelPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.window.clone())
    }

    fn duration_since_start(&self) -> Duration {
        (self.clock)()
    }
}

struct Scanlines<'a, T: DrawTarget> {
    target: &'a mut T,
    buffer: &'a mut [Rgb565Pixel],
    error: &'a mut Option<T::Error>,
}

impl<T: DrawTarget<Color = Gray4>> LineBufferProvider for Scanlines<'_, T> {
    type TargetPixel = Rgb565Pixel;

    fn process_line(
        &mut self,
        line: usize,
        range: Range<usize>,
        render: impl FnOnce(&mut [Rgb565Pixel]),
    ) {
        let bounds = Rectangle::new(
            Point::new(range.start as i32, line as i32),
            Size::new(range.len() as u32, 1),
        );
        let pixels = &mut self.buffer[range];
        render(pixels);
        if self.error.is_none() {
            // The panel theme is grayscale. Use the high four bits of the red channel.
            let grays = pixels.iter().map(|pixel| Gray4::new((pixel.0 >> 12) as u8));
            *self.error = self.target.fill_contiguous(&bounds, grays).err();
        }
    }
}
