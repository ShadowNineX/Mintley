//! Standalone TRMNL X runtime. This task alone owns Slint, input and the panel.
mod setup;
mod suspend;

use super::{
    app_runtime::{AppHost, BundledApp, store},
    services::{radio::Radio, ssh},
    storage::FlashStorage,
};
use crate::{
    drivers::{battery, iqs323::Sensor, panel::Panel, reports, wifi},
    trmnl,
};
use mintley::{
    apps::settings,
    drivers::iqs323::TouchStream,
    os::{
        app_ui,
        apps::{self, AppId, Command, Report},
        background::ServiceMonitor,
        power::Idle,
        runtime::{Device, Event},
        session::{Effect, Session},
        status::DeviceStatus,
    },
    ui,
};
use std::{
    error::Error,
    io, thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

struct Board {
    device: Device<FlashStorage>,
    session: Session,
    apps: AppHost,
    radio: Radio,
    player: trmnl::App,
    monitor: ServiceMonitor,
}

impl Board {
    fn catalog(&mut self) {
        match self.apps.installed() {
            Ok(ids) => {
                self.session.app(Report::CatalogStart(ids.len()));
                for id in ids {
                    self.session.app(Report::CatalogEntry(id));
                }
                self.session.app(Report::CatalogEnd);
            }
            Err(error) => self.session.app(Report::Rejected(error)),
        }
    }

    fn reports(&mut self, elapsed: Duration) {
        for line in reports::drain() {
            if let Some(report) = settings::Report::from_line(&line) {
                self.session.radio(report);
            } else if let Some(report) = apps::decode_report(&line) {
                self.session.app(report);
            } else if let Some(report) = mintley::apps::trmnl::wire::Report::decode(&line) {
                self.session.trmnl(report);
            } else if let Some(page) = app_ui::decode_page(&line) {
                self.session.page(Box::new(page));
            } else if let Some(toast) = app_ui::decode_toast(&line) {
                self.session.toast(Box::new(toast), elapsed);
            }
        }
        if let Some(frame) = trmnl::take_frame() {
            self.session.trmnl_frame(frame);
        }
        if ssh::take_apps_changed() {
            self.catalog();
        }
    }

    fn event(&mut self, now: u64, event: Event) -> io::Result<()> {
        if let Some(view) = self.device.handle(now, event)? {
            self.session.timer(view);
        }
        self.session.set_asleep(self.device.is_asleep());
        Ok(())
    }

    fn dispatch(&mut self, effect: Effect, now: u64) -> io::Result<()> {
        match effect {
            Effect::None | Effect::Exit => {}
            Effect::Device(event) => self.event(now, event)?,
            Effect::Radio(command) => {
                let line = command.encode();
                if let Some(payload) = line.trim_end().strip_prefix('!') {
                    self.radio.command(payload.as_bytes());
                }
            }
            Effect::Trmnl(command) => {
                for byte in command.bytes() {
                    self.player.handle(byte);
                }
            }
            Effect::Run(id) => self.apps.dispatch(Command::Run(id), false),
            Effect::Close => self.apps.dispatch(Command::Close, false),
            Effect::Remove(id) => {
                self.apps
                    .dispatch(Command::Uninstall(AppId::User(id)), false);
                self.catalog();
            }
        }
        Ok(())
    }

    fn update(&mut self, now: u64, elapsed: Duration, offset: i16) -> io::Result<()> {
        self.event(now, Event::Tick)?;
        let awake = !self.device.is_asleep();
        let system = self.monitor.update(
            elapsed.as_millis() as u64,
            awake,
            self.radio.wifi_online(),
            || (battery::reading(), wifi::rssi()),
        );
        self.player.set_system(system);
        if awake {
            let mut status =
                DeviceStatus::at(now, offset, system.battery.percent, system.wifi_online)
                    .with_wifi_rssi(system.wifi_rssi);
            if now < setup::MIN_EPOCH_MS {
                status.minute = None;
            }
            self.session.status(status);
            if let Some(minute) = status.minute {
                self.apps.tick(minute);
            }
        }
        self.reports(elapsed);
        Ok(())
    }
}

pub fn run(bundled_apps: &[BundledApp<'_>]) -> Result<(), Box<dyn Error>> {
    // Refuse to initialize NVS or format storage with a stock or emulator layout.
    if store::data_partition()?.address != 0x610000 {
        return Err(io::Error::other("expected Mintley TRMNL X data partition").into());
    }
    let mut sensor = Sensor::open()?;
    let mut panel = Panel::open()?;
    let start = Instant::now();
    let mut ui = ui::Panel::new(move || start.elapsed())
        .map_err(|error| io::Error::other(error.to_string()))?;
    let mut board = Board {
        device: Device::boot(FlashStorage::open()?)?,
        session: Session::default(),
        radio: Radio::open(),
        apps: AppHost::open(bundled_apps),
        player: trmnl::App::start(),
        monitor: ServiceMonitor::default(),
    };
    board.catalog();
    let mut setup = setup::Setup::open();
    let mut input = TouchStream::default();
    let mut idle = Idle::default();
    idle.activity(0);
    loop {
        let elapsed = start.elapsed();
        let ms = elapsed.as_millis() as u64;
        if setup.poll(&mut board) {
            idle.activity(ms);
        }
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        let sample = match sensor.poll() {
            Ok(sample) => sample,
            Err(error) => {
                input.wait_for_release();
                eprintln!("Touch input unavailable ({error})");
                thread::sleep(Duration::from_millis(250));
                None
            }
        };
        for gesture in input.sample(ms, sample).into_iter().flatten() {
            let effect = board.session.gesture(gesture);
            board.dispatch(effect, now)?;
            idle.activity(ms);
        }
        if !input.idle() {
            idle.activity(ms);
        }
        board.update(now, elapsed, setup.offset())?;
        if let Some(frame) = board.session.next_frame(elapsed) {
            ui.set_status(frame.status);
            ui.set_toast(frame.toast);
            ui.present(&mut panel, Some(frame.screen), frame.scene_changed)?;
            continue; // Poll the bar again after a blocking e-paper refresh.
        }
        let explicit = board.device.is_asleep();
        if input.idle()
            && !ssh::active()
            && let Some(delay) = idle.sleep_ms(ms, now, board.device.next_refresh_at_ms(), explicit)
        {
            match suspend::sleep(&mut sensor, &mut panel, &mut board.radio, delay) {
                Ok(suspend::Wake::Touch) => {
                    input.wait_for_release();
                    idle.activity(start.elapsed().as_millis() as u64);
                }
                Ok(suspend::Wake::Timer) => {}
                Err(error) => {
                    eprintln!("Sleep deferred ({error})");
                    idle.activity(ms);
                }
            }
            if explicit {
                board.event(now, Event::ToggleSleep)?;
            }
        }
        thread::sleep(Duration::from_millis(10));
    }
}
