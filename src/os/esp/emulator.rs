use super::{app_runtime, input, services, storage};
use std::{error::Error, io};

use crate::drivers::{battery, clock, uart, wifi};
use crate::{reports, trmnl};
use mintley::os::{
    apps::GUEST_LAUNCH_V1,
    background::ServiceMonitor,
    runtime::{Device, Event},
    touch::Gesture,
    wire::{self, Report},
};
use services::{radio, reboot, shell, ssh};

pub fn run() -> Result<(), Box<dyn Error>> {
    let console = uart::Console::open()?;
    let clock = clock::Clock::start(&console)?;
    services::time::set_offset(clock.offset_minutes);
    let mut device = Device::boot(storage::FlashStorage::open()?)?;
    let mut apps = app_runtime::AppHost::open();
    let mut radio = radio::Radio::open();
    let mut wakes = mintley::os::power::ServiceWakes::default();
    let mut trmnl = trmnl::App::start(wakes.register());
    let mut input = input::Input::new();
    let mut monitor = ServiceMonitor::default();
    let mut display_status: Option<mintley::os::status::DeviceStatus> = None;
    println!("{GUEST_LAUNCH_V1}");
    println!("{}", wire::READY);
    println!(
        "{}",
        Report::NavigationHidden(storage::NavigationSettings::hidden())
    );
    println!("MINTLEY HOME {}", storage::home_layout().encode_text());
    println!("MINTLEY HOSTNAME {}", storage::hostname().display());
    println!(
        "MINTLEY TIME_FORMAT {}",
        if storage::TimeFormatSettings::twelve_hour() {
            12
        } else {
            24
        }
    );
    println!("MINTLEY ALARMS {}", storage::clock_state().encode_text());
    reports::publish(reports::Event::SshState(ssh::state()));
    println!("MINTLEY STARTUP {}", storage::startup().token());
    apps.report_status();

    loop {
        radio.poll_console();
        ssh::password::poll_setup();
        if device.is_asleep() {
            ssh::cancel_setup();
        }
        if reboot::pending().is_some()
            && !ssh::active()
            && apps.io_idle()
            && let Some(_pause) = wakes.try_pause()
        {
            reboot::restart()
        }
        if shell::take_apps_changed() {
            apps.packages_changed();
            apps.report_status();
        }
        let byte = console.poll()?;
        let now_ms = clock.now_ms();
        let Some(events) =
            input.receive(byte, device.is_asleep(), &mut apps, &mut radio, &mut trmnl)
        else {
            println!("{}", wire::EXIT);
            return Ok(());
        };
        for event in events {
            dispatch(&mut device, now_ms, event)?;
        }

        let system = monitor.update(
            now_ms,
            !device.is_asleep(),
            radio.wifi_online(),
            || clock.check_in_battery(battery::reading()),
            wifi::rssi,
        );
        radio::console::signal(system.wifi_rssi);
        let mut status = clock
            .status(now_ms, system.battery.percent, system.wifi_online)
            .with_wifi_rssi(system.wifi_rssi);
        if !system.awake
            && let Some(previous) = display_status
        {
            status.wifi_bars = previous.wifi_bars;
        }
        if display_status != Some(status) {
            display_status = Some(status);
            println!("{}", Report::Status(status));
        }
        if system.awake {
            if let Some(minute) = status.minute {
                apps.tick(minute);
            }
        }
        apps.poll(device.is_asleep(), true, &mut radio);
        if device.is_asleep() && apps.io_idle() {
            // Exercise the same live-link release as board standby.
            if let Err(error) = radio.park_ble() {
                eprintln!("Bluetooth suspend deferred ({error})");
            }
        }
        trmnl.set_system(system);
    }
}

fn dispatch(
    device: &mut Device<storage::FlashStorage>,
    now_ms: u64,
    event: Event,
) -> io::Result<()> {
    if let Event::Touch(Gesture::Chord(zones, kind)) = event {
        println!("{}", Report::Chord(zones, kind));
    }
    let asleep = device.is_asleep();
    let view = device.handle(now_ms, event)?;
    if asleep != device.is_asleep() {
        println!(
            "{}",
            Report::Power {
                asleep: device.is_asleep()
            }
        );
    }
    if let Some(view) = view {
        println!("{}", Report::Frame(view));
    }
    Ok(())
}
