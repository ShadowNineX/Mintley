use std::cell::Cell;

use mintley::os::{
    runtime::{Device, Event, TimerStorage},
    timer::{SESSION_MS, Timer, View},
    touch::{Gesture, Zone},
};

#[derive(Clone, Default)]
struct Memory {
    saved: Timer,
    fail_next_save: Cell<bool>,
}

impl TimerStorage for Memory {
    type Error = ();

    fn load(&self) -> Result<Timer, ()> {
        Ok(self.saved)
    }

    fn save(&mut self, timer: &Timer) -> Result<(), ()> {
        if self.fail_next_save.replace(false) {
            return Err(());
        }
        self.saved = *timer;
        Ok(())
    }
}

#[test]
fn app_freezes_the_panel_in_sleep_and_catches_up_on_wake() {
    let mut device = Device::boot(Memory::default()).unwrap();
    assert_eq!(device.handle(0, Event::Tick), Ok(Some(View::Ready)));
    assert_eq!(
        device.handle(10, Event::Touch(Gesture::Tap(Zone::Left))),
        Ok(Some(View::Running(25)))
    );
    assert_eq!(device.handle(1_000, Event::Tick), Ok(None));
    assert_eq!(device.handle(2_000, Event::ToggleSleep), Ok(None));
    assert!(device.is_asleep());
    assert_eq!(device.handle(75_000, Event::Tick), Ok(None));
    assert_eq!(
        device.handle(75_001, Event::Touch(Gesture::Tap(Zone::Right))),
        Ok(Some(View::Running(24)))
    );
    assert!(!device.is_asleep());
    assert_eq!(
        device.handle(SESSION_MS + 10, Event::Tick),
        Ok(Some(View::Finished))
    );
}

#[test]
fn two_and_three_zone_swipes_start_right_and_pause_left() {
    for (right, left) in [
        (Gesture::SwipeRightTwoZones, Gesture::SwipeLeftTwoZones),
        (Gesture::SwipeRightThreeZones, Gesture::SwipeLeftThreeZones),
    ] {
        let mut device = Device::boot(Memory::default()).unwrap();
        assert_eq!(
            device.handle(0, Event::Touch(right)),
            Ok(Some(View::Running(25)))
        );
        assert_eq!(
            device.handle(1_000, Event::Touch(left)),
            Ok(Some(View::Paused(25)))
        );
    }
}

#[test]
fn reboot_after_a_failed_pause_restores_the_original_deadline() {
    let mut device = Device::boot(Memory::default()).unwrap();
    let epoch = 5_000_000;
    device
        .handle(epoch, Event::Touch(Gesture::Tap(Zone::Left)))
        .unwrap();
    device.storage().fail_next_save.set(true);
    assert_eq!(
        device.handle(epoch + 1_000, Event::Touch(Gesture::Tap(Zone::Center))),
        Err(())
    );
    let mut reboot = Device::boot(device.storage().clone()).unwrap();
    assert_eq!(
        reboot.handle(epoch + 60_000, Event::Tick),
        Ok(Some(View::Running(24)))
    );
    assert_eq!(
        reboot.handle(epoch + SESSION_MS, Event::Tick),
        Ok(Some(View::Finished))
    );
}

#[test]
fn failed_save_keeps_the_previous_state_and_allows_retry() {
    let mut device = Device::boot(Memory {
        fail_next_save: Cell::new(true),
        ..Memory::default()
    })
    .unwrap();
    assert_eq!(device.handle(0, Event::Tick), Ok(Some(View::Ready)));
    assert_eq!(
        device.handle(10, Event::Touch(Gesture::Tap(Zone::Left))),
        Err(())
    );
    assert_eq!(
        device.handle(20, Event::Touch(Gesture::Tap(Zone::Left))),
        Ok(Some(View::Running(25)))
    );
}
