use super::{BACK, Navigation, Settings};
use mintley_api::native::{
    apps::AppId,
    builtin::{BuiltinAction, BuiltinApp, BuiltinCommand, BuiltinReport, BuiltinView},
    navigation::NavigationInput as Input,
    settings::Update,
};

impl BuiltinApp for Settings {
    fn id(&self) -> AppId {
        AppId::Settings
    }

    fn title(&self) -> &str {
        AppId::Settings.title()
    }

    fn open(&mut self) -> Option<BuiltinCommand> {
        Settings::open(self);
        None
    }

    fn is_overlay(&self) -> bool {
        true
    }

    fn typing(&self) -> bool {
        Settings::typing(self)
    }

    fn navigation_uses_steps(&self) -> bool {
        true
    }

    fn input(&mut self, input: Input) -> BuiltinAction {
        match Settings::input(self, input) {
            Navigation::None => BuiltinAction::Changed,
            Navigation::Back => BuiltinAction::Close,
            navigation => BuiltinAction::Command(BuiltinCommand::Settings(navigation)),
        }
    }

    fn back(&mut self) -> BuiltinAction {
        BuiltinApp::input(self, Input::Back)
    }

    fn report(&mut self, report: BuiltinReport<'_>) -> bool {
        let BuiltinReport::Settings(update) = report else {
            return false;
        };
        match update {
            Update::Radio(report) => self.update(report),
            Update::Available(available) => self.set_available(available),
            Update::EnableFlashMode => replace_if_changed(&mut self.flash_mode, true),
            Update::NavigationHidden(hidden) => {
                replace_if_changed(&mut self.navigation_hidden, hidden)
            }
            Update::TwelveHour(enabled) => replace_if_changed(&mut self.twelve_hour, enabled),
            Update::Hostname(hostname) => {
                replace_if_changed(&mut self.hostname, hostname.display().into())
            }
            Update::StartupLabel(label) => replace_if_changed(&mut self.startup_label, label),
            Update::Ssh(state) => replace_if_changed(&mut self.ssh_state, state),
            Update::Resources(resources) => {
                replace_if_changed(&mut self.resources, Some(resources))
            }
        }
    }

    fn view(&self, back: &'static str) -> BuiltinView<'_> {
        let mut view = Settings::view(self);
        if back != "Back"
            && !view.keyboard
            && let Some(control) = view.controls.iter_mut().find(|row| row.action == BACK)
        {
            control.label = back.into();
        }
        BuiltinView::Settings(view)
    }
}

fn replace_if_changed<T: PartialEq>(current: &mut T, new: T) -> bool {
    if *current == new {
        return false;
    }
    *current = new;
    true
}
