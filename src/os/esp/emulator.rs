use super::{BundledApp, app_runtime, input, services, storage};
use std::{error::Error, io};

use crate::drivers::{battery, clock, uart, wifi};
use crate::trmnl;
use mintley::os::{
    background::ServiceMonitor,
    runtime::{Device, Event},
    touch::Gesture,
    wire::{self, Report},
};
use services::{radio, reboot, shell, ssh};

pub fn run(bundled_apps: &[BundledApp<'_>]) -> Result<(), Box<dyn Error>> {
    let console = uart::Console::open()?;
    let clock = clock::Clock::start(&console)?;
    services::time::set_offset(clock.offset_minutes);
    let mut device = Device::boot(storage::FlashStorage::open()?)?;
    let mut apps = app_runtime::AppHost::open(bundled_apps);
    let mut radio = radio::Radio::open();
    let mut trmnl = trmnl::App::start();
    let mut input = input::Input::new();
    let mut monitor = ServiceMonitor::default();
    let mut display_status = None;
    println!("{}", wire::READY);
    println!(
        "{}",
        Report::NavigationHidden(storage::NavigationSettings::hidden())
    );
    apps.report_status();

    loop {
        radio.poll_console();
        if reboot::pending().is_some() && !ssh::active() {
            reboot::restart()
        }
        if shell::take_apps_changed() {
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
        if system.awake {
            let status = clock
                .status(now_ms, system.battery.percent, system.wifi_online)
                .with_wifi_rssi(system.wifi_rssi);
            if display_status != Some(status) {
                display_status = Some(status);
                println!("{}", Report::Status(status));
            }
            if let Some(minute) = status.minute {
                apps.tick(minute);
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
