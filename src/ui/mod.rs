extern crate alloc;

mod compositor;

use alloc::{boxed::Box, format, rc::Rc, string::String, vec, vec::Vec};
use core::{ops::Range, time::Duration};

use crate::drivers::display::{DisplayDriver, FrameUpdate, HEIGHT, WIDTH};
use crate::os::{
    display::Bitmap,
    status::DeviceStatus,
    timer::{SESSION_MINUTES, View},
};
use embedded_graphics::{pixelcolor::Gray4, prelude::*, primitives::Rectangle};
use slint::{
    ComponentHandle, ModelRc, PhysicalSize, PlatformError, SharedString,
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

pub struct HomeView<'a> {
    pub status: &'a str,
    pub focus: i32,
    pub entries: Vec<AppCard>,
    pub app_count: usize,
    pub can_open: bool,
    pub timer: View,
    pub wifi: String,
    pub bluetooth: String,
}

pub struct AppView<'a> {
    pub title: String,
    pub message: &'a str,
    pub bitmap: Option<Bitmap<'a>>,
    pub fullscreen: bool,
    pub controls: [&'a str; 3],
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
    Home(HomeView<'a>),
    Timer(View),
    Settings(SettingsView),
    App(AppView<'a>),
    Apps(AppsView<'a>),
}

pub struct Panel {
    component: FocusPanel,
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
        component.set_toast_width(compositor::TOAST_WIDTH as f32);
        component.set_toast_height(compositor::TOAST_HEIGHT as f32);
        component.set_toast_windowed_top(compositor::toast_top(false) as f32);
        component.set_toast_fullscreen_top(compositor::toast_top(true) as f32);
        window.set_size(PhysicalSize::new(WIDTH, HEIGHT));
        component.show()?;
        Ok(Self {
            component,
            window,
            scanline: vec![Rgb565Pixel(0); WIDTH as usize].into_boxed_slice(),
        })
    }

    pub fn set_status(&self, status: DeviceStatus) {
        let clock = status.minute.map_or_else(
            || "--:--".into(),
            |minute| format!("{:02}:{:02}", minute / 60, minute % 60),
        );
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

    pub fn present_frame<D: DisplayDriver>(
        &mut self,
        driver: &mut D,
        frame: crate::os::session::Frame<'_>,
    ) -> Result<bool, D::Error>
    where
        D::Target: DrawTarget<Color = Gray4, Error = D::Error>,
    {
        self.set_status(frame.status);
        self.set_navigation_hidden(frame.navigation_hidden);
        self.set_toast(frame.toast);
        if frame.status_only {
            // Both display drivers retain the previous bitmap. Protect it
            // even if Slint asks to repaint more than the changed labels.
            let bar = Rectangle::new(
                Point::zero(),
                Size::new(WIDTH, crate::drivers::display::STATUS_HEIGHT),
            );
            let drawn = self.draw(&mut driver.target().clipped(&bar))?;
            return driver.present(if drawn {
                FrameUpdate::Content
            } else {
                FrameUpdate::Unchanged
            });
        }
        self.present(driver, Some(frame.screen), frame.scene_changed)
    }

    pub fn present<D>(
        &mut self,
        driver: &mut D,
        screen: Option<Screen<'_>>,
        scene_changed: bool,
    ) -> Result<bool, D::Error>
    where
        D: DisplayDriver,
        D::Target: DrawTarget<Color = Gray4, Error = D::Error>,
    {
        let frame = driver.target();
        let rendered = match screen {
            Some(Screen::Flash) => {
                self.component.set_surface(Surface::Flash);
                self.draw(frame)?
            }
            Some(Screen::Home(view)) => self.render_home(frame, view)?,
            Some(Screen::Timer(view)) => self.render(frame, view)?,
            Some(Screen::Settings(view)) => self.render_settings(frame, view)?,
            Some(Screen::App(view)) => self.render_app(frame, view)?,
            Some(Screen::Apps(view)) => self.render_apps(frame, view)?,
            None => false,
        };
        let update = match (scene_changed, rendered) {
            (true, _) => FrameUpdate::Scene,
            (false, true) => FrameUpdate::Content,
            (false, false) => FrameUpdate::Unchanged,
        };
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
        self.component
            .set_usage(ModelRc::from(view.usage.as_slice()));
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
        self.component
            .set_network_controls(ModelRc::from(view.controls.as_slice()));
        self.component
            .set_network_entries(ModelRc::from(view.entries.as_slice()));
        self.component
            .set_key_rows(ModelRc::from(view.keys.as_slice()));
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
        self.component.set_app_count(view.app_count as i32);
        self.component.set_home_can_open(view.can_open);
        self.component
            .set_home_entries(ModelRc::from(view.entries.as_slice()));
        self.component.set_home_wifi(view.wifi.into());
        self.component.set_home_bluetooth(view.bluetooth.into());
        self.update_timer(view.timer);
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
        self.component
            .set_apps_entries(ModelRc::from(view.entries.as_slice()));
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
