//! Deliver firmware events in emission order or send them over the emulator console.
use std::{collections::VecDeque, sync::Mutex};

use mintley::{
    api::native::radio::{Phase, Radio, Report as RadioReport},
    os::{
        app_ui::{Page, Toast},
        apps::{self, GuestLaunch, GuestReport},
        permissions::{Prompt, Summary},
        ssh,
    },
};

pub enum Event {
    Radio(RadioReport),
    App(apps::Report),
    Permission(Prompt),
    DismissPermission(u64),
    #[cfg(feature = "trmnl-x")]
    Access(Box<Summary>),
    #[cfg(feature = "trmnl-x")]
    GuestReport(GuestLaunch, GuestReport),
    #[cfg(feature = "trmnl-x")]
    GuestPage(GuestLaunch, Box<Page>),
    #[cfg(feature = "trmnl-x")]
    Toast(Box<Toast>),
    SshState(ssh::State),
    SshSetupDone,
}

static PENDING: Mutex<VecDeque<Event>> = Mutex::new(VecDeque::new());
const LIMIT: usize = 128;

fn send(event: Event) {
    let mut pending = PENDING.lock().unwrap();
    if pending.len() == LIMIT {
        pending.pop_front();
    }
    pending.push_back(event);
}

pub fn publish(event: Event) {
    #[cfg(feature = "trmnl-x")]
    send(event);
    #[cfg(not(feature = "trmnl-x"))]
    match event {
        Event::Radio(report) => {
            println!("{report}");
            // The console uses the radio snapshot. The desktop receives its
            // keyboard events directly over the serial stream.
            if !matches!(
                &report,
                RadioReport::Keyboard(_)
                    | RadioReport::KeyboardClosed
                    | RadioReport::KeyboardSubmitted
                    | RadioReport::KeyboardLayoutError
            ) {
                send(Event::Radio(report));
            }
        }
        Event::App(report) => println!("{report}"),
        Event::Permission(prompt) => println!("{prompt}"),
        Event::DismissPermission(token) => println!("MINTLEY DISMISS_PERMISSION {token}"),
        Event::SshState(state) => println!("MINTLEY SSH_STATE {}", state.token()),
        Event::SshSetupDone => println!("MINTLEY SSH_SETUP_DONE"),
    }
}

pub fn radio(report: RadioReport) {
    publish(Event::Radio(report));
}

pub fn status(kind: Radio, phase: Phase, detail: impl Into<String>) {
    radio(RadioReport::Status(kind, phase, detail.into()));
}

pub fn access(summary: Summary) {
    #[cfg(feature = "trmnl-x")]
    publish(Event::Access(Box::new(summary)));
    #[cfg(not(feature = "trmnl-x"))]
    println!("{summary}");
}

pub fn guest(launch: Option<GuestLaunch>, report: GuestReport) {
    #[cfg(feature = "trmnl-x")]
    if let Some(launch) = launch {
        publish(Event::GuestReport(launch, report));
    }
    #[cfg(not(feature = "trmnl-x"))]
    guest_line(launch, report);
}

pub fn page(launch: Option<GuestLaunch>, page: Page) {
    #[cfg(feature = "trmnl-x")]
    if let Some(launch) = launch {
        publish(Event::GuestPage(launch, Box::new(page)));
    }
    #[cfg(not(feature = "trmnl-x"))]
    guest_line(launch, mintley::os::app_ui::Report::Page(&page));
}

#[cfg(not(feature = "trmnl-x"))]
fn guest_line(launch: Option<GuestLaunch>, line: impl std::fmt::Display) {
    if let Some(launch) = launch {
        println!("MINTLEY GUEST {launch} {line}");
    } else {
        println!("{line}");
    }
}

pub fn toast(toast: Toast) {
    #[cfg(feature = "trmnl-x")]
    publish(Event::Toast(Box::new(toast)));
    #[cfg(not(feature = "trmnl-x"))]
    println!("{}", mintley::os::app_ui::Report::Toast(&toast));
}

pub fn drain() -> VecDeque<Event> {
    std::mem::take(&mut *PENDING.lock().unwrap())
}

#[macro_export]
macro_rules! emulator_log {
    ($($arg:tt)*) => {{
        #[cfg(not(feature = "trmnl-x"))]
        ::std::println!($($arg)*);
    }};
}

#[cfg(all(test, feature = "trmnl-x"))]
mod tests {
    use super::*;

    #[test]
    fn overflow_preserves_order_between_radio_and_guest_events() {
        use mintley::os::permissions::{Permission, Scope};

        let launch = GuestLaunch::parse("clock-demo 9").unwrap();
        publish(Event::App(apps::Report::Received(usize::MAX)));
        for index in 0..LIMIT - 3 {
            publish(Event::App(apps::Report::Received(index)));
        }
        radio(RadioReport::Pairing(17, 12_345));
        guest(None, GuestReport::Running);
        page(None, Page::new("Clock", "unscoped").unwrap());
        guest(Some(launch), GuestReport::Running);
        let prompt = Prompt {
            token: 42,
            app: apps::AppId::Trmnl,
            permission: Permission::DeviceInformation,
            scope: Scope::TrmnlCloud,
        };
        publish(Event::Permission(prompt));
        page(Some(launch), Page::new("Clock", "01:25").unwrap());
        publish(Event::DismissPermission(prompt.token));
        guest(Some(launch), GuestReport::Result(0));
        radio(RadioReport::PairingEnded(17));

        let mut events = drain();
        assert_eq!(events.len(), LIMIT);
        for index in 4..LIMIT - 3 {
            assert!(
                matches!(events.pop_front(), Some(Event::App(apps::Report::Received(value))) if value == index)
            );
        }
        assert!(matches!(
            events.pop_front(),
            Some(Event::Radio(RadioReport::Pairing(17, 12_345)))
        ));
        assert!(matches!(
            events.pop_front(),
            Some(Event::GuestReport(owner, GuestReport::Running)) if owner == launch
        ));
        assert!(matches!(events.pop_front(), Some(Event::Permission(value)) if value == prompt));
        assert!(matches!(
            events.pop_front(),
            Some(Event::GuestPage(owner, page)) if owner == launch && page.body() == "01:25"
        ));
        assert!(matches!(
            events.pop_front(),
            Some(Event::DismissPermission(42))
        ));
        assert!(matches!(
            events.pop_front(),
            Some(Event::GuestReport(owner, GuestReport::Result(0))) if owner == launch
        ));
        assert!(matches!(
            events.pop_front(),
            Some(Event::Radio(RadioReport::PairingEnded(17)))
        ));
        assert!(events.is_empty());
        assert!(drain().is_empty());
    }
}
