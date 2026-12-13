//! Standalone TRMNL X runtime. This task alone owns Slint, input and the panel.
mod setup;
mod suspend;
mod touch;

use super::{
    app_runtime::{AppHost, BundledApp},
    services::{radio::Radio, reboot, shell, ssh},
    storage::{FlashStorage, NavigationSettings},
};
use crate::{
    drivers::{battery, iqs323::Sensor, panel::Panel, reports, wifi},
    trmnl,
};
use mintley::{
    apps::settings,
    os::{
        app_ui,
        apps::{self, AppId, Command, Report},
        background::ServiceMonitor,
        navigation::{NavigationBurst, Response},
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
    clock: super::services::time::Clock,
    standby: suspend::Standby,
    flash_requested: bool,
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
                self.radio.observe(&report);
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
        if shell::take_apps_changed() {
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

    fn dispatch(&mut self, effect: Effect, now: u64, elapsed: Duration) -> io::Result<()> {
        match effect {
            Effect::None | Effect::Exit => {}
            Effect::EnterFlashMode => self.flash_requested = true,
            Effect::HideNavigation(hidden) => {
                if NavigationSettings::save(hidden).is_ok() {
                    self.session.set_navigation_hidden(hidden);
                } else {
                    self.session.toast(
                        Box::new(app_ui::Toast::new("Could not save navigation setting.").unwrap()),
                        elapsed,
                    );
                }
            }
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

    fn update(&mut self, now: u64, elapsed: Duration) -> io::Result<()> {
        self.event(now, Event::Tick)?;
        let awake = !self.device.is_asleep();
        let system = self.monitor.update(
            elapsed.as_millis() as u64,
            awake,
            self.radio.wifi_online(),
            battery::reading,
            wifi::rssi,
        );
        super::services::radio::console::signal(system.wifi_rssi);
        self.clock.poll(elapsed, awake && system.wifi_online);
        let retaining_link = self.standby.parked || self.standby.joining();
        if !retaining_link {
            self.player.set_system(system);
        }
        if awake {
            let offset = self.clock.offset_minutes(now);
            let mut status =
                DeviceStatus::at(now, offset, system.battery.percent, system.wifi_online)
                    .with_wifi_rssi(system.wifi_rssi);
            if !mintley::os::clock::valid_time(now) {
                status.minute = None;
            }
            if retaining_link {
                self.session.timer_status(status);
            } else {
                self.session.status(status);
            }
            if let Some(minute) = status.minute {
                self.apps.tick(minute);
            }
        }
        self.reports(elapsed);
        if self.session.take_resource_request() {
            self.session.resources(super::services::resources());
        }
        Ok(())
    }
}

pub fn run(bundled_apps: &[BundledApp<'_>]) -> Result<(), Box<dyn Error>> {
    let device = Device::boot(FlashStorage::open()?)?;
    println!("MINTLEY X storage layout verified");
    let apps = AppHost::open(bundled_apps);
    println!(
        "MINTLEY X storage ready, {} installed apps",
        apps.installed()
            .map_err(|e| io::Error::other(e.message()))?
            .len()
    );
    crate::drivers::i2c::init()?;
    println!("MINTLEY X probing IQS323");
    let sensor = Sensor::open()?;
    println!("MINTLEY X touch ready, initializing FastEPD");
    let mut panel = Panel::open()?;
    println!("MINTLEY X display ready");
    let start = Instant::now();
    let mut ui = ui::Panel::retained(move || start.elapsed())
        .map_err(|error| io::Error::other(error.to_string()))?;
    let mut board = Board {
        device,
        session: Session::default(),
        radio: Radio::open(),
        apps,
        player: trmnl::App::start(),
        monitor: ServiceMonitor::default(),
        clock: super::services::time::Clock::open(),
        standby: suspend::Standby::default(),
        flash_requested: false,
    };
    board.session.enable_flash_mode();
    board
        .session
        .set_navigation_hidden(NavigationSettings::hidden());
    board.catalog();
    let mut setup = setup::Setup::open();
    let input = touch::Reader::start(sensor, start)?;
    let mut batch = Vec::with_capacity(32);
    let mut burst = NavigationBurst::default();
    let mut idle = Idle::default();
    idle.activity(0);
    let mut first_frame = true;
    loop {
        let elapsed = start.elapsed();
        let ms = elapsed.as_millis() as u64;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        let touching = {
            let mut reader = input.lock().unwrap();
            std::mem::swap(&mut reader.events, &mut batch);
            !reader.stream.idle()
        };
        let host = crate::drivers::usb::host_connected();
        if touching || !batch.is_empty() || host {
            board.standby.resume(&mut board.player);
            idle.activity(ms);
        }
        board.radio.poll_console();
        if setup.poll(&mut board) {
            board.standby.resume(&mut board.player);
            idle.activity(ms);
        }
        for (at, gesture) in batch.drain(..) {
            let effect = board.session.gesture(gesture);
            burst.record(at, board.session.navigating());
            board.dispatch(effect, now, elapsed)?;
        }
        board.update(now, elapsed)?;
        let requested = reboot::pending();
        if requested.is_some() || std::mem::take(&mut board.flash_requested) {
            // Never interrupt an SSH upload or a playlist cache commit.
            if !ssh::active()
                && !setup.shell_active()
                && let Ok(_pause) = trmnl::WORK.try_lock()
                && let Ok(_transfers) = wifi::TRANSFERS.try_write()
            {
                if requested == Some(reboot::Mode::Normal) {
                    panel.power_down()?;
                    thread::sleep(Duration::from_millis(100));
                    reboot::restart()
                }
                board.session.set_asleep(false);
                board.session.flash_mode_feedback(true);
                if let Some(frame) = board.session.next_frame(elapsed) {
                    panel.preview(false);
                    ui.set_toast("");
                    ui.present(&mut panel, Some(frame.screen), true)?;
                }
                panel.power_down()?;
                println!("MINTLEY X restarting into ROM download mode");
                thread::sleep(Duration::from_millis(100));
                crate::drivers::usb::enter_flash_mode();
            }
            if requested.is_some() {
                // The requesting shell and any in-flight transfer finish first.
                thread::sleep(Duration::from_millis(10));
                continue;
            }
            board.session.flash_mode_feedback(false);
            let message = "Close the USB shell, stop SSH and wait for playlist updates.";
            println!("MINTLEY X {message}");
            board
                .session
                .toast(Box::new(app_ui::Toast::new(message).unwrap()), elapsed);
        }
        {
            let mut reader = input.lock().unwrap();
            reader.navigating = board.session.navigating();
            reader.typing = board.session.typing();
            if !reader.events.is_empty() {
                continue;
            }
        }
        let response = burst.response(ms, touching, board.session.typing());
        if response == Response::Wait {
            thread::sleep(Duration::from_millis(10));
            continue;
        }
        panel.preview(response == Response::Preview && board.session.navigating());
        if let Some(frame) = board.session.next_frame(elapsed) {
            ui.present_frame(&mut panel, frame)?;
            if first_frame {
                first_frame = false;
                println!("MINTLEY X READY");
            }
            // A queued tap takes precedence over a delayed quality pass.
            continue;
        }
        if response != Response::Preview {
            panel.settle()?;
        }
        let explicit = board.device.is_asleep();
        if !touching
            && !ssh::active()
            && !setup.shell_active()
            && !board.standby.joining()
            && let Ok(work) = trmnl::WORK.try_lock()
        {
            // A display update can straddle the next scheduled network job.
            if board.standby.parked && work.is_some_and(|job| job.network && job.at_ms <= now + 500)
            {
                board.standby.resume_for_job(&mut board.player);
                idle.defer(ms);
                continue;
            }
            if let Some(plan) = idle.plan(
                ms,
                now,
                board.device.next_refresh_at_ms(),
                explicit,
                board.session.clock_visible(),
                *work,
            ) {
                let mut reader = input.lock().unwrap();
                if !reader.events.is_empty() || !reader.stream.idle() {
                    continue;
                }
                let wake = board.standby.sleep(
                    &mut reader.sensor,
                    &mut panel,
                    &mut board.radio,
                    plan.delay_ms,
                );
                let woke_ms = start.elapsed().as_millis() as u64;
                match wake {
                    Ok(suspend::Wake::Touch) => {
                        reader.stream.wait_for_release();
                        idle.activity(woke_ms);
                        board.standby.resume(&mut board.player);
                    }
                    Ok(suspend::Wake::Timer) if plan.resume_wifi => {
                        board.standby.resume_for_job(&mut board.player);
                        idle.defer(woke_ms);
                    }
                    Ok(suspend::Wake::Timer) => {}
                    Err(error) => {
                        eprintln!("Sleep deferred ({error})");
                        board.standby.resume(&mut board.player);
                        idle.defer(woke_ms);
                    }
                }
                if explicit {
                    board.event(now, Event::ToggleSleep)?;
                }
            }
        }
        thread::sleep(Duration::from_millis(10));
    }
}
