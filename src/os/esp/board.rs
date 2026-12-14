//! Standalone TRMNL X runtime. This task alone owns Slint, input and the panel.
mod setup;
mod suspend;
mod touch;

use super::{
    app_runtime::AppHost,
    services::{radio::Radio, reboot, shell, ssh},
    storage::{FlashStorage, NavigationSettings},
};
use crate::{
    drivers::{battery, iqs323::Sensor, panel::Panel, wifi},
    reports, trmnl,
};
use mintley::{
    os::{
        app_ui,
        apps::{self, AppId, Command, GuestReport, Report},
        background::ServiceMonitor,
        navigation::{NavigationBurst, Response},
        permissions::Choice,
        power::{Idle, ServicePower, ServiceWakes},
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
        for event in reports::drain() {
            match event {
                reports::Event::Radio(report) => {
                    self.radio.observe(&report);
                    self.session.radio(report);
                }
                reports::Event::App(report) => self.session.app(report),
                reports::Event::GuestReport(launch, report) => {
                    self.session.guest_report(launch, report);
                }
                reports::Event::Permission(prompt) => {
                    if !self.session.permission(prompt) {
                        self.apps.answer(prompt.token, Choice::Back);
                    }
                }
                reports::Event::DismissPermission(token) => self.session.dismiss_permission(token),
                reports::Event::Access(summary) => {
                    self.session.access(*summary);
                }
                reports::Event::GuestPage(launch, page) => self.session.guest_page(launch, page),
                reports::Event::Toast(toast) => self.session.toast(toast, elapsed),
                reports::Event::SshState(state) => self.session.ssh_status(state),
                reports::Event::SshSetupDone => {
                    self.session.dismiss_ssh_setup();
                }
            }
        }
        for update in self.player.take_updates() {
            self.session.trmnl(update);
        }
        if shell::take_apps_changed() {
            self.apps.packages_changed();
            self.catalog();
        }
        // A burst of radio results can evict a queued close notification.
        if let Some(launch) = self.session.guest_launch()
            && self.apps.active_launch() != Some(launch)
        {
            self.session.guest_report(launch, GuestReport::Closed);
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
        self.player.set_foreground(self.session.trmnl_foreground());
        self.apps
            .set_guest_foreground(self.session.guest_foreground());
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
            Effect::SetTwelveHour(enabled) => {
                if super::storage::TimeFormatSettings::save(enabled).is_ok() {
                    self.session.set_twelve_hour(enabled);
                } else {
                    self.session.toast(
                        Box::new(app_ui::Toast::new("Could not save time format.").unwrap()),
                        elapsed,
                    );
                }
            }
            Effect::SetHostname(name) => {
                if super::storage::save_hostname(name.clone()).is_ok() {
                    self.radio.set_hostname(&name);
                    self.session.hostname_saved(name);
                } else {
                    self.session.hostname_save_failed();
                }
            }
            Effect::Device(event) => self.event(now, event)?,
            Effect::SetSsh(enabled) => ssh::set_enabled(enabled, self.device.is_asleep()),
            Effect::SetupSsh => {
                if self.session.ssh_setup_visible()
                    && let Ok(random) = ssh::password::random()
                {
                    let code = mintley::os::password::code(random);
                    if ssh::password::begin(mintley::os::password::digest(code.as_bytes())) {
                        self.session.ssh_setup(code.to_string());
                        ssh::set_enabled(true, false);
                    } else {
                        self.session.ssh_status(mintley::os::ssh::State::Failed);
                    }
                } else {
                    self.session.ssh_status(mintley::os::ssh::State::Failed);
                }
            }
            Effect::Answer(token, choice) => self.apps.answer(token, choice),
            Effect::InspectAccess(app) => self.apps.inspect(app),
            Effect::StopService(token) => self.apps.stop_service(token),
            Effect::ChangeAccess(token, permission, choice) => {
                self.apps.change(token, permission, None, choice)
            }
            Effect::ChangeScopedAccess(token, permission, scope, choice) => {
                self.apps
                    .change(token, permission, Some(scope), Some(choice))
            }
            Effect::BuiltinCommand(id, command) => {
                self.session.dispatch_builtin(id, command);
            }
            Effect::SetHome(layout) => {
                if super::storage::save_home(layout).is_ok() {
                    self.session.home_layout(layout);
                } else {
                    self.session.home_layout(super::storage::home_layout());
                    self.session.toast(
                        Box::new(app_ui::Toast::new("Could not save Home layout.").unwrap()),
                        elapsed,
                    );
                }
            }
            Effect::SetStartup(app) => {
                if super::storage::save_startup(apps::Startup(app)).is_ok() {
                    self.session.startup(app);
                } else {
                    self.session.toast(
                        Box::new(app_ui::Toast::new("Could not save startup app.").unwrap()),
                        elapsed,
                    );
                }
            }
            Effect::Radio(command) => self.radio.command(command),
            Effect::Trmnl(command) => self.player.control(command),
            Effect::Run(launch) => self.apps.dispatch(Command::Launch(launch), false),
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
        ssh::password::poll_setup();
        if !self.session.ssh_setup_visible() {
            ssh::cancel_setup();
        }
        self.player.set_foreground(self.session.trmnl_foreground());
        self.apps
            .set_guest_foreground(self.session.guest_foreground());
        // A display-only wake can cross a service deadline. Start association
        // before polling, while the due job still advertises its need for Wi-Fi.
        if awake
            && self.standby.parked
            && self
                .apps
                .wake(now)
                .next
                .is_some_and(|job| job.network && job.at_ms <= now)
        {
            self.standby.resume(&mut self.player);
        }
        let retaining_link = self.standby.parked || self.standby.joining();
        self.apps.poll(!awake, !retaining_link, &mut self.radio);
        let system = self.monitor.update(
            elapsed.as_millis() as u64,
            awake,
            self.radio.wifi_online(),
            battery::reading,
            wifi::rssi,
        );
        super::services::radio::console::signal(system.wifi_rssi);
        self.clock.poll(elapsed, awake && system.wifi_online);
        if !retaining_link {
            self.player.set_system(system);
        }
        let offset = self.clock.offset_minutes(now);
        let mut status = DeviceStatus::at(now, offset, system.battery.percent, system.wifi_online)
            .with_wifi_rssi(system.wifi_rssi);
        if !mintley::os::clock::valid_time(now) {
            status.minute = None;
        }
        if retaining_link || !awake {
            self.session.timer_status(status);
        } else {
            self.session.status(status);
        }
        if awake {
            if let Some(minute) = status.minute {
                self.apps.tick(minute);
            }
        }
        if self.session.clock_tick(now, elapsed) && self.device.is_asleep() {
            self.event(now, Event::ToggleSleep)?;
        }
        self.save_clock();
        self.reports(elapsed);
        // A terminal report or Clock alert can change the visible owner
        // without an input event. Release its temporary hold before standby.
        self.player.set_foreground(self.session.trmnl_foreground());
        self.apps
            .set_guest_foreground(self.session.guest_foreground());
        if self.session.take_resource_request() {
            self.session.resources(super::services::resources());
        }
        Ok(())
    }

    fn save_clock(&mut self) {
        if let Some(state) = self.session.take_clock_save()
            && super::storage::save_clock(state).is_err()
        {
            self.session.clock_save_failed();
        }
    }
}

pub fn run() -> Result<(), Box<dyn Error>> {
    let device = Device::boot(FlashStorage::open()?)?;
    println!("MINTLEY X storage layout verified");
    let apps = AppHost::open();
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
    let mut setup = setup::Setup::open();
    let mut wakes = ServiceWakes::default();
    let mut board = Board {
        device,
        session: Session::on_device("TRMNL X"),
        radio: Radio::open(),
        apps,
        player: trmnl::App::start(wakes.register()),
        monitor: ServiceMonitor::default(),
        clock: super::services::time::Clock::open(),
        standby: suspend::Standby::default(),
        flash_requested: false,
    };
    board.session.enable_flash_mode();
    board.session.hostname_saved(super::storage::hostname());
    board.session.ssh_status(ssh::state());
    board
        .session
        .set_navigation_hidden(NavigationSettings::hidden());
    board
        .session
        .set_twelve_hour(super::storage::TimeFormatSettings::twelve_hour());
    board.catalog();
    board.session.home_layout(super::storage::home_layout());
    board.session.restore_clock(super::storage::clock_state());
    board.session.startup(super::storage::startup().0);
    let launch = board.session.boot();
    board.dispatch(
        launch,
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64,
        start.elapsed(),
    )?;
    let input = touch::Reader::start(sensor, start)?;
    let mut batch = Vec::with_capacity(32);
    let mut burst = NavigationBurst::default();
    let mut idle = Idle::default();
    idle.activity(0);
    let mut first_frame = true;
    let mut setup_on_panel = false;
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
        if setup.poll(&mut board, &mut panel) {
            board.standby.resume(&mut board.player);
            idle.activity(ms);
        }
        // Refresh wall and monotonic Clock time before acting on a touch that
        // may have woken the device after a long sleep.
        board.update(now, elapsed)?;
        if !board.standby.parked {
            ui.standby(&mut panel, false)?;
        }
        for (at, gesture) in batch.drain(..) {
            let effect = board.session.gesture(gesture);
            burst.record(at, board.session.navigating());
            board.dispatch(effect, now, elapsed)?;
        }
        // Persist edits before this turn is allowed to enter light sleep.
        board.save_clock();
        let requested = reboot::pending();
        // E-paper retains a frame even with panel power removed. If a batch
        // dismissed enrollment and then put the device to sleep, the ordinary
        // sleeping frame path would never overwrite the code.
        if setup_on_panel && (requested.is_some() || !board.session.ssh_setup_visible()) {
            board.session.dismiss_ssh_setup();
            ssh::cancel_setup();
            board.session.set_asleep(false);
            panel.preview(false);
            if let Some(frame) = board.session.next_frame(elapsed) {
                ui.present_frame(&mut panel, frame)?;
            }
            panel.settle()?;
            board.session.set_asleep(board.device.is_asleep());
            setup_on_panel = false;
        }
        if requested.is_some() || std::mem::take(&mut board.flash_requested) {
            // Let app I/O, SSH uploads and playlist cache commits finish.
            if !ssh::active()
                && !setup.shell_active()
                && board.apps.io_idle()
                && let Some(_pause) = wakes.try_pause()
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
                    ui.present(&mut panel, Some(frame.screen), frame.update)?;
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
            let message = "Close the USB shell, stop SSH and wait for app transfers.";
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
        let confirmation = board.session.requires_fresh_input();
        if let Some(frame) = board.session.next_frame(elapsed) {
            setup_on_panel = matches!(&frame.screen, ui::Screen::SshSetup(_));
            ui.present_frame(&mut panel, frame)?;
            if confirmation {
                let mut reader = input.lock().unwrap();
                reader.events.clear();
                reader.stream.after_confirmation_draw();
            }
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
            && !setup_on_panel
            && !ssh::active()
            && !setup.shell_active()
            && !wifi::suspend_busy()
            && (explicit || !board.standby.joining())
            && board.apps.io_idle()
            && (explicit || !board.radio.pairing_active())
            && (explicit || !board.apps.sensor_pending())
            && let Some(paused) = wakes.try_pause()
        {
            // The input batch can enter manual sleep after the last guest poll.
            // Do not carry that poll's guest wake or hold into manual sleep.
            let guests = if explicit {
                ServicePower::default()
            } else {
                board.apps.wake(now)
            };
            let services = paused.plan(guests);
            // A display update can straddle the next scheduled network job.
            if board.standby.parked
                && !explicit
                && services
                    .next
                    .is_some_and(|job| job.network && job.at_ms <= now.saturating_add(500))
            {
                board.standby.resume(&mut board.player);
                idle.defer(ms);
                continue;
            }
            if let Some(plan) = idle.plan_with_holds(
                ms,
                now,
                match (
                    board.device.next_refresh_at_ms(),
                    board.session.clock_deadline(),
                ) {
                    (Some(a), Some(b)) => Some(a.min(b)),
                    (a, b) => a.or(b),
                },
                explicit,
                board.session.clock_visible(),
                services,
            ) {
                let wake = board.standby.sleep(
                    &input,
                    &mut panel,
                    &mut ui,
                    &mut board.radio,
                    plan.delay_ms,
                );
                let woke_ms = start.elapsed().as_millis() as u64;
                let woke = matches!(wake, Ok(Some(_)));
                match wake {
                    Ok(None) => continue, // Activity during preparation is still queued.
                    Ok(Some(suspend::Wake::Touch)) => {
                        idle.activity(woke_ms);
                        board.standby.resume(&mut board.player);
                    }
                    Ok(Some(suspend::Wake::Timer)) if plan.resume_wifi => {
                        board.standby.resume(&mut board.player);
                        idle.defer(woke_ms);
                    }
                    Ok(Some(suspend::Wake::Timer)) => {}
                    Err(error) => {
                        eprintln!("Sleep deferred ({error})");
                        board.standby.resume(&mut board.player);
                        idle.defer(woke_ms);
                    }
                }
                if explicit && woke {
                    board.event(now, Event::ToggleSleep)?;
                }
            }
        }
        thread::sleep(Duration::from_millis(10));
    }
}
