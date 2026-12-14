use super::{Clock, State, View};
use core::{cell::RefCell, time::Duration};
use mintley_api::native::{
    apps::AppId,
    builtin::{BuiltinAction, BuiltinApp, BuiltinReport, BuiltinView},
    clock::TimeFormat,
    navigation::NavigationInput as Input,
    status::DeviceStatus,
    touch::{Gesture, Zone},
};
use std::rc::Rc;

/// A shared Clock model for the built-in registry and the timing host.
#[derive(Clone, Default)]
pub struct App(Rc<RefCell<Clock>>);

impl App {
    pub fn tick(&self, utc: u64, elapsed: Duration, status: DeviceStatus) -> bool {
        self.0.borrow_mut().tick(utc, elapsed, status)
    }

    pub fn deadline(&self) -> Option<u64> {
        self.0.borrow().deadline()
    }

    pub fn set_format(&self, format: TimeFormat) {
        self.0.borrow_mut().set_format(format);
    }

    pub fn restore(&self, state: State) {
        self.0.borrow_mut().restore(state);
    }

    pub fn take_save(&self) -> Option<State> {
        self.0.borrow_mut().take_save()
    }

    pub fn alert(&self) -> bool {
        self.0.borrow().alert()
    }

    pub fn alert_shown(&self) -> bool {
        self.0.borrow().alert_shown()
    }

    pub fn editing_alarm(&self) -> bool {
        self.0.borrow().editing_alarm()
    }

    pub fn take_alert_view(&self) -> Option<View> {
        let mut clock = self.0.borrow_mut();
        clock.take_alert_frame().then(|| clock.view())
    }

    pub fn answer_alert(&self, input: Input) -> bool {
        let snooze = match input {
            Input::Touch(Zone::Left) => true,
            Input::Touch(Zone::Right) => false,
            _ => return false,
        };
        let mut clock = self.0.borrow_mut();
        if !clock.alert() || !clock.alert_shown() {
            return false;
        }
        clock.answer(snooze);
        true
    }
}

impl BuiltinApp for App {
    fn id(&self) -> AppId {
        AppId::Clock
    }

    fn title(&self) -> &str {
        AppId::Clock.title()
    }

    fn input(&mut self, input: Input) -> BuiltinAction {
        if self.0.borrow_mut().input(input) {
            BuiltinAction::Changed
        } else {
            BuiltinAction::Close
        }
    }

    fn back(&mut self) -> BuiltinAction {
        self.input(Input::Back)
    }

    fn gesture(&mut self, gesture: Gesture) -> Option<BuiltinAction> {
        if gesture != Gesture::Hold(Zone::Left) || !self.0.borrow().alarm_selected() {
            return None;
        }
        Some(self.input(Input::Delete))
    }

    fn navigation_uses_steps(&self) -> bool {
        true
    }

    fn report(&mut self, _report: BuiltinReport<'_>) -> bool {
        false
    }

    fn view(&self, _back: &'static str) -> BuiltinView<'_> {
        BuiltinView::Clock(self.0.borrow().view())
    }
}

#[cfg(test)]
#[path = "../../../../tests/apps/clock/app.rs"]
mod tests;
