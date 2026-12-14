use super::{Layer, Scene, Session};
use crate::{
    apps::clock::State,
    os::{app_ui::Toast, apps::AppId, clock::TimeFormat},
};
use mintley_api::native::settings::Update;
use std::time::Duration;

impl Session {
    pub fn set_twelve_hour(&mut self, enabled: bool) {
        if self.settings_report(Update::TwelveHour(enabled)) {
            self.builtins.clock.set_format(self.time_format());
            self.dirty = true;
        }
    }

    pub(super) fn time_format(&self) -> TimeFormat {
        TimeFormat {
            twelve_hour: self.settings().twelve_hour,
        }
    }

    pub fn restore_clock(&mut self, state: State) {
        self.builtins.clock.restore(state);
        self.dirty = true;
    }

    pub fn take_clock_save(&mut self) -> Option<State> {
        self.builtins.clock.take_save()
    }

    pub fn clock_save_failed(&mut self) {
        self.toast(
            Box::new(Toast::new("Clock changes could not be saved.").unwrap()),
            self.clock_elapsed,
        );
    }

    pub fn editing_alarm(&self) -> bool {
        self.layer == Layer::Foreground
            && matches!(self.scene, Scene::Builtin(AppId::Clock, _))
            && !self.asleep
            && !self.builtins.clock.alert()
            && self.builtins.clock.editing_alarm()
    }

    pub fn clock_deadline(&self) -> Option<u64> {
        self.builtins.clock.deadline()
    }

    pub(super) fn clock_alert_active(&self) -> bool {
        !self.asleep
            && self.builtins.clock.alert()
            && !matches!(self.layer, Layer::SshSetup | Layer::FlashMode)
    }

    /// The caller owns wakeup. Request it only once while a wake command
    /// crosses the simulator transport. Standby needs no explicit transition.
    pub fn clock_tick(&mut self, utc_ms: u64, elapsed: Duration) -> bool {
        self.clock_elapsed = elapsed;
        if self.builtins.clock.tick(utc_ms, elapsed, self.status)
            && self.layer == Layer::Foreground
            && matches!(self.scene, Scene::Builtin(AppId::Clock, _))
        {
            self.status_dirty = true;
        }
        let wake = self.asleep && self.builtins.clock.alert();
        let request = wake && !self.wake_requested;
        self.wake_requested = wake;
        request
    }
}
