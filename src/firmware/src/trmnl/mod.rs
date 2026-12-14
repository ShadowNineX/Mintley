#[cfg(feature = "trmnl-x")]
use std::collections::VecDeque;
use std::{
    ffi::{CStr, CString},
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender},
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use mintley::apps::trmnl::{
    CURRENT_DISPLAY_URL, CloudRequest, DISPLAY_URL, Display, DisplayError, Frame, MAX_IMAGE_BYTES,
    MAX_RESPONSE_BYTES, PlayerCommand as Control, PlayerUpdate, Schedule,
    account::{DeviceInfo, refresh_patch},
    check_in::device_readings,
    setup::{self, DeviceLink, SETUP_URL, SetupError},
    special::Special,
    wire::{self, AccountStatus, PLAYLIST_DIRECTORY, Pairing, Source, Status},
};
use mintley::os::{background::ServiceContext, filesystem, power::WakeSource};

mod cache;
mod identity;
mod preferences;
mod updates;

use crate::os::{
    network,
    trmnl_access::{self, Authorization},
};
use identity::Identity;
use mintley::os::{network_policy::DestinationPolicy, permissions::Permission};
use preferences::TrmnlPreferences;
use updates::Updates;

const VERSION_HEADER: &CStr =
    match CStr::from_bytes_with_nul(concat!(env!("CARGO_PKG_VERSION"), "-mintley\0").as_bytes()) {
        Ok(version) => version,
        Err(_) => panic!("invalid firmware version"),
    };
const MAX_COMMAND: usize = 1024;
const CACHE: &str = "/var/lib/trmnl/screen.cache";

enum Command {
    Player(Control),
    Status,
    System(ServiceContext),
    Token(CString),
    Account(u64, CString),
    Server(String),
    PermissionChanged,
    #[cfg(not(feature = "trmnl-x"))]
    Foreground(bool),
}

#[derive(Clone, Copy)]
enum PendingAction {
    Pair,
    Settings(Option<u32>),
    Background,
    Special(Special),
    Refresh,
}

pub struct App {
    wake: WakeSource,
    updates: Updates,
    line: Option<Vec<u8>>,
    worker: Option<SyncSender<Command>>,
    system: ServiceContext,
    #[cfg(feature = "trmnl-x")]
    foreground: bool,
}

impl App {
    pub fn start(wake: WakeSource) -> Self {
        let mut app = Self {
            wake,
            updates: Updates::default(),
            line: None,
            worker: None,
            system: ServiceContext::default(),
            #[cfg(feature = "trmnl-x")]
            foreground: false,
        };
        let preferences = TrmnlPreferences::open();
        if preferences.background {
            app.start_worker(preferences);
        }
        app
    }

    #[cfg(feature = "trmnl-x")]
    pub fn take_updates(&self) -> VecDeque<PlayerUpdate> {
        self.updates.take()
    }

    pub fn set_system(&mut self, system: ServiceContext) {
        if self.system != system
            && self
                .worker
                .as_ref()
                .is_none_or(|worker| worker.try_send(Command::System(system)).is_ok())
        {
            self.system = system;
        }
    }

    /// Called by the trusted UI host when TRMNL or its settings is visible.
    #[cfg(feature = "trmnl-x")]
    pub fn set_foreground(&mut self, foreground: bool) {
        if self.foreground == foreground {
            return;
        }
        self.foreground = foreground;
        self.wake.invalidate();
        trmnl_access::set_foreground(foreground);
        if let Some(worker) = &self.worker {
            let _ = worker.try_send(Command::PermissionChanged);
        }
    }

    /// The radio may have slept through a worker timeout. Always deliver
    /// the first live service snapshot after resuming, even for the same AP.
    #[cfg(feature = "trmnl-x")]
    pub fn resumed(&mut self) {
        self.system.awake = false;
    }

    #[cfg(feature = "trmnl-x")]
    pub fn control(&mut self, command: Control) {
        self.send(Command::Player(command));
    }

    #[cfg(not(feature = "trmnl-x"))]
    pub fn receiving(&self) -> bool {
        self.line.is_some()
    }

    pub fn handle(&mut self, byte: u8) -> bool {
        if let Some(line) = &mut self.line {
            match byte {
                b'\n' => {
                    if let Some(command) = self.line.take().as_deref().and_then(parse_command) {
                        self.send(command);
                    }
                }
                b'\r' => {}
                _ if line.len() <= MAX_COMMAND => line.push(byte),
                _ => {}
            }
            true
        } else if byte == b'^' {
            self.line = Some(Vec::new());
            true
        } else {
            false
        }
    }

    fn send(&mut self, command: Command) {
        if self.worker.is_none() && !self.start_worker(TrmnlPreferences::open()) {
            return;
        }
        if self.worker.as_ref().unwrap().try_send(command).is_err() {
            self.updates
                .send(PlayerUpdate::Account(AccountStatus::Failed));
        }
    }

    fn start_worker(&mut self, preferences: TrmnlPreferences) -> bool {
        let system = self.system;
        let wake = self.wake.clone();
        let updates = self.updates.clone();
        let (sender, receiver) = mpsc::sync_channel(8);
        if thread::Builder::new()
            .name("mintley-trmnl".into())
            .stack_size(24 * 1024)
            .spawn(move || Player::new(preferences, system, updates).run(receiver, wake))
            .is_err()
        {
            self.updates.send(PlayerUpdate::State(Status::Offline));
            self.updates
                .send(PlayerUpdate::Account(AccountStatus::Failed));
            return false;
        }
        self.worker = Some(sender);
        let sender = self.worker.as_ref().unwrap().clone();
        let wake = self.wake.clone();
        trmnl_access::set_waker(move || {
            wake.invalidate();
            let _ = sender.try_send(Command::PermissionChanged);
        });
        true
    }
}

fn parse_command(line: &[u8]) -> Option<Command> {
    if line.len() > MAX_COMMAND {
        return None;
    }
    let line = std::str::from_utf8(line).ok()?;
    let (operation, args) = line.split_once(' ').unwrap_or((line, ""));
    if let Some(command) = wire::decode_command(operation, args) {
        return Some(Command::Player(command));
    }
    match (operation, args) {
        ("status", "") => Some(Command::Status),
        ("device-token", token) => Some(Command::Token(setup::device_token(token)?)),
        ("account", args) => {
            let (id, token) = args.split_once(' ')?;
            let id = id.parse::<u64>().ok().filter(|&value| value > 0)?;
            Some(Command::Account(id, setup::device_token(token)?))
        }
        ("server", url) => Some(Command::Server(identity::server_url(url)?)),
        #[cfg(not(feature = "trmnl-x"))]
        ("foreground", "1") => Some(Command::Foreground(true)),
        #[cfg(not(feature = "trmnl-x"))]
        ("foreground", "0") => Some(Command::Foreground(false)),
        _ => None,
    }
}

struct Player {
    preferences: TrmnlPreferences,
    updates: Updates,
    active: bool,
    next: Schedule,
    last: Option<Vec<u8>>,
    last_result: &'static str,
    temporary_screen: bool,
    local_index: usize,
    identity: Identity,
    account: Option<(u64, CString)>,
    server: Option<String>,
    system: ServiceContext,
    status: Status,
    pending: Option<(u64, PendingAction)>,
}

impl Player {
    fn new(preferences: TrmnlPreferences, system: ServiceContext, updates: Updates) -> Self {
        let identity = Identity::open();
        let server = identity.server();
        let mut next = Schedule::default();
        let mut last = None;
        if preferences.source == Source::Cloud
            && identity.link.is_some()
            && let Ok(path) = filesystem::path(CACHE)
            && let Ok((deadline, image)) = cache::load(&path)
        {
            next.restore(deadline);
            last = Some(image);
        }
        if preferences.source == Source::Cloud {
            next.restore_cloud(next.deadline_ms());
        }
        let status = if last.is_some() {
            Status::Current
        } else {
            Status::Waiting
        };
        Self {
            preferences,
            updates,
            active: false,
            next,
            last,
            last_result: "pending",
            temporary_screen: false,
            local_index: 0,
            identity,
            account: None,
            server,
            system,
            status,
            pending: None,
        }
    }

    fn run(mut self, commands: Receiver<Command>, wake: WakeSource) {
        loop {
            let command = if self.can_refresh() {
                // A saved UTC deadline can be decades away until network time
                // arrives on cold boot. Re-evaluate it after synchronization.
                let now = now_ms();
                let mut wait = self.next.wait_ms(now);
                if !mintley::os::clock::valid_time(now) {
                    wait = wait.min(60_000);
                }
                match commands.recv_timeout(Duration::from_millis(wait)) {
                    Ok(command) => Some(command),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            } else {
                let Ok(command) = commands.recv() else { return };
                Some(command)
            };
            let turn = wake.begin();
            if let Some(command) = command {
                self.handle(command);
            }
            self.resume_authorized();
            // A timer can expire before the physical radio has rejoined.
            // Wait for the OS to publish connectivity instead of failing
            // this check-in and pushing the playlist deadline back.
            #[cfg(feature = "trmnl-x")]
            if self.can_refresh() && self.preferences.source.requires_wifi() && !network::online() {
                self.system.wifi_online = false;
                // Leave the deadline visible to the power manager until
                // the resumed radio posts a fresh connectivity report.
                continue;
            }
            if self.can_refresh() && self.next.is_due(now_ms()) {
                self.refresh(None);
            }
            turn.schedule(self.can_refresh().then(|| mintley::os::power::WakeJob {
                at_ms: self.next.deadline_ms(),
                network: self.preferences.source.requires_wifi(),
            }));
        }
    }

    fn authorize(&mut self, permission: Permission, action: PendingAction) -> bool {
        match trmnl_access::request(permission, true) {
            Authorization::Allowed => true,
            Authorization::Waiting(token) => {
                self.pending = Some((token, action));
                false
            }
            Authorization::Blocked => false,
        }
    }

    fn resume_authorized(&mut self) {
        let Some((token, action)) = self.pending else {
            return;
        };
        let Some(approved) = trmnl_access::take_answer(token) else {
            return;
        };
        self.pending = None;
        if !approved {
            return;
        }
        match action {
            PendingAction::Pair => self.pair(),
            PendingAction::Settings(interval) => self.settings(interval),
            PendingAction::Background => self.handle(Command::Player(Control::Background(true))),
            PendingAction::Special(action) => {
                self.handle(Command::Player(Control::Special(action)))
            }
            PendingAction::Refresh => self.next.resume_retry(),
        }
    }

    fn configured(&self) -> bool {
        match self.preferences.source {
            Source::Local => true,
            Source::Cloud => self.identity.link.is_some(),
            Source::Custom => self.server.is_some(),
        }
    }

    fn can_refresh(&self) -> bool {
        let foreground = self.active && trmnl_access::foreground();
        if !self.configured()
            || !self.system.allows_run(
                foreground,
                self.preferences.background,
                self.preferences.source.requires_wifi(),
            )
        {
            return false;
        }
        if !foreground && !trmnl_access::allows(Permission::BackgroundExecution, false) {
            return false;
        }
        match self.preferences.source {
            Source::Local => true,
            Source::Cloud => trmnl_access::allows(Permission::Internet, foreground),
            Source::Custom => self
                .server
                .as_deref()
                .and_then(|url| DestinationPolicy::Numeric.permission(url))
                .is_some_and(|permission| trmnl_access::allows(permission, foreground)),
        }
    }

    fn handle(&mut self, command: Command) {
        // Never replay a queued interval change or one-shot action against
        // a different account, playlist, pairing or server.
        if matches!(command, Command::Player(Control::Source(source)) if source != self.preferences.source)
            || matches!(
                command,
                Command::Account(..) | Command::Token(_) | Command::Server(_)
            )
        {
            self.pending = None;
            trmnl_access::cancel_request();
        }
        if matches!(
            command,
            Command::Player(
                Control::Open
                    | Control::Resume
                    | Control::Next
                    | Control::ReadSettings
                    | Control::PauseForSettings
                    | Control::Interval(_)
                    | Control::Source(_)
                    | Control::Background(_)
                    | Control::Pair
                    | Control::Special(_)
            )
        ) {
            trmnl_access::user_action();
        }
        match command {
            Command::Status => {
                // Raw console diagnostics never include the key, image URL or account ID.
                println!(
                    "MINTLEY TRMNL STATUS {} {} {} {}",
                    self.preferences.source.code(),
                    self.status.code(),
                    self.last_result,
                    self.next.wait_ms(now_ms()) / 1000
                );
            }
            Command::Player(Control::Open | Control::Resume) => {
                if self.preferences.source == Source::Cloud {
                    self.next.sync_on_entry(now_ms());
                }
                self.active = true;
                self.report_preferences();
                if let Some(image) = &self.last {
                    match Frame::decode(image) {
                        Ok(frame) => self.updates.image(image, frame),
                        Err(_) => self.status = Status::Invalid,
                    }
                }
                self.report_availability();
            }
            Command::Player(Control::Close) => self.active = false,
            Command::Player(Control::Next) if self.active => self.next.restore(0),
            Command::Player(Control::Next) => (),
            Command::Player(Control::ReadSettings) => self.settings(None),
            Command::Player(Control::PauseForSettings) => {
                self.active = false;
                self.settings(None);
            }
            Command::Player(Control::Interval(seconds)) => self.settings(Some(seconds)),
            Command::Player(Control::Source(source)) => {
                if source != self.preferences.source {
                    if self.preferences.save_source(source).is_err() {
                        self.updates
                            .send(PlayerUpdate::Account(AccountStatus::Failed));
                        return;
                    }
                    self.last = None;
                    self.last_result = "pending";
                    self.status = Status::Waiting;
                    if source == Source::Cloud {
                        self.next.restore_cloud(0);
                    } else {
                        self.next.restore(0);
                    }
                    self.local_index = 0;
                }
                self.settings(None);
                self.report_availability();
            }
            Command::Player(Control::Fullscreen(fullscreen)) => {
                let status = if self.preferences.save_fullscreen(fullscreen).is_ok() {
                    AccountStatus::Saved
                } else {
                    AccountStatus::Failed
                };
                self.report_preferences();
                self.updates.send(PlayerUpdate::Account(status));
            }
            Command::Player(Control::Background(enabled)) => {
                if enabled
                    && !self.authorize(Permission::BackgroundExecution, PendingAction::Background)
                {
                    self.updates
                        .send(PlayerUpdate::Account(AccountStatus::Failed));
                    return;
                }
                if enabled && !trmnl_access::allows(Permission::BackgroundExecution, false) {
                    self.updates
                        .send(PlayerUpdate::Account(AccountStatus::Failed));
                    return;
                }
                let status = if self.preferences.save_background(enabled).is_ok() {
                    AccountStatus::Saved
                } else {
                    AccountStatus::Failed
                };
                self.report_preferences();
                self.updates.send(PlayerUpdate::Account(status));
            }
            Command::Player(Control::Rotate(rotation)) => {
                let status = if self.preferences.save_rotation(rotation).is_ok() {
                    AccountStatus::Saved
                } else {
                    AccountStatus::Failed
                };
                self.report_preferences();
                self.updates.send(PlayerUpdate::Account(status));
            }
            Command::System(system) => {
                let online = self.system.wifi_online;
                self.system = system;
                if online != system.wifi_online {
                    self.report_availability();
                }
            }
            Command::Token(token) => {
                let state = self.store_link(DeviceLink {
                    token,
                    friendly_id: None,
                });
                self.report_pairing(state);
            }
            Command::Player(Control::Identity) => self.report_identity(),
            Command::Player(Control::Special(action)) => {
                // This resumes playback from the player's menu. A scheduled
                // retry must never repeat an email or other one-shot action.
                self.active = true;
                if self.preferences.source == Source::Cloud
                    && self.configured()
                    && trmnl_access::foreground()
                    && self.system.allows_run(true, false, true)
                    && self.authorize(Permission::Internet, PendingAction::Special(action))
                {
                    self.refresh(Some(action));
                } else {
                    self.updates.send(PlayerUpdate::State(Status::ActionFailed));
                }
            }
            Command::Player(Control::Pair) => self.pair(),
            Command::Account(id, token) => self.account = Some((id, token)),
            Command::Server(url) => {
                if DestinationPolicy::Numeric.permission(&url).is_none() {
                    self.updates
                        .send(PlayerUpdate::Account(AccountStatus::Failed));
                    return;
                }
                if self.server.as_ref() == Some(&url) {
                    return;
                }
                if self.identity.save_server(&url).is_err() {
                    self.updates
                        .send(PlayerUpdate::Account(AccountStatus::Failed));
                    return;
                }
                if self.server.as_ref().is_some_and(|current| current != &url)
                    && self.preferences.source == Source::Custom
                {
                    self.last = None;
                    self.last_result = "pending";
                    self.next.restore(0);
                }
                self.server = Some(url);
                self.report_availability();
            }
            Command::PermissionChanged => (),
            #[cfg(not(feature = "trmnl-x"))]
            Command::Foreground(foreground) => trmnl_access::set_foreground(foreground),
        }
    }

    fn store_link(&mut self, link: DeviceLink) -> Pairing {
        let same_token = self
            .identity
            .link
            .as_ref()
            .is_some_and(|current| current.token == link.token);
        if same_token && link.friendly_id.is_none() {
            return Pairing::Linked;
        }
        if self.identity.save_link(link).is_err() {
            return Pairing::Unavailable;
        }
        if !same_token {
            let _ = filesystem::path(CACHE).and_then(|path| cache::clear(&path));
            if self.preferences.source == Source::Cloud {
                self.last = None;
                self.last_result = "pending";
                self.next.restore_cloud(0);
            }
        }
        self.report_availability();
        Pairing::Linked
    }

    fn pair(&mut self) {
        if self.identity.link.is_some() {
            self.report_identity();
            return;
        }
        if self.preferences.source != Source::Cloud || !trmnl_access::foreground() {
            self.report_pairing(Pairing::Unavailable);
            return;
        }
        if !self.authorize(Permission::Internet, PendingAction::Pair)
            || !self.authorize(Permission::DeviceInformation, PendingAction::Pair)
        {
            self.report_pairing(Pairing::Unavailable);
            return;
        }
        if !self.system.awake || !self.system.wifi_online {
            self.report_pairing(Pairing::Offline);
            return;
        }
        let Some(mac) = trmnl_access::cloud_address(true)
            .and_then(setup::format_mac)
            .and_then(|mac| CString::new(mac).ok())
        else {
            self.report_pairing(Pairing::Unavailable);
            return;
        };
        let headers = [
            (c"ID", mac.as_c_str()),
            (c"Content-Type", c"application/json"),
            (c"Model", c"x"),
            (c"FW-Version", VERSION_HEADER),
            (c"Width", c"1872"),
            (c"Height", c"1404"),
        ];
        self.report_pairing(Pairing::Connecting);
        let state = match network::get(SETUP_URL)
            .headers(&headers)
            .body(MAX_RESPONSE_BYTES)
        {
            Ok(body) => match setup::parse(&body) {
                Ok(link) => self.store_link(link),
                Err(SetupError::UnknownDevice) => Pairing::UnknownDevice,
                Err(SetupError::Invalid) => Pairing::Unavailable,
            },
            Err(err) if err.kind() == io::ErrorKind::NotFound => Pairing::UnknownDevice,
            Err(err) if err.kind() == io::ErrorKind::NotConnected => Pairing::Offline,
            Err(_) => Pairing::Unavailable,
        };
        self.report_pairing(state);
    }

    fn report_identity(&self) {
        self.report_pairing(if self.identity.link.is_some() {
            Pairing::Linked
        } else if self.identity.store_unavailable() {
            Pairing::Unavailable
        } else {
            Pairing::Ready
        });
    }

    fn report_pairing(&self, state: Pairing) {
        let mac = (self.preferences.source == Source::Cloud && trmnl_access::foreground())
            .then(|| trmnl_access::cloud_address(true))
            .flatten()
            .and_then(setup::format_mac);
        let friendly_id = self
            .identity
            .link
            .as_ref()
            .and_then(|link| link.friendly_id.clone());
        self.updates.send(PlayerUpdate::Pairing {
            state,
            mac,
            friendly_id,
        });
    }

    fn report_availability(&self) {
        if self.active {
            let status = if !self.configured() {
                Status::Setup
            } else if self.preferences.source.requires_wifi() && !self.system.wifi_online {
                Status::Offline
            } else {
                self.status
            };
            self.updates.send(PlayerUpdate::State(status));
        }
    }

    fn report_preferences(&self) {
        if self.preferences.source == Source::Cloud {
            self.report_identity();
        }
        self.updates.send(PlayerUpdate::Preferences {
            source: self.preferences.source,
            seconds: self.preferences.local_seconds,
            fullscreen: self.preferences.fullscreen,
        });
        self.updates
            .send(PlayerUpdate::Background(self.preferences.background));
        self.updates
            .send(PlayerUpdate::ImageRotation(self.preferences.rotation));
    }

    fn settings(&mut self, interval: Option<u32>) {
        self.report_preferences();
        if interval.is_some_and(|seconds| refresh_patch(seconds).is_none()) {
            self.updates
                .send(PlayerUpdate::Account(AccountStatus::Failed));
            return;
        }
        if self.preferences.source == Source::Custom {
            let status = if interval.is_none() {
                AccountStatus::Ready
            } else {
                AccountStatus::Failed
            };
            self.updates.send(PlayerUpdate::Account(status));
            return;
        }
        if self.preferences.source == Source::Local {
            let status = if let Some(seconds) = interval {
                if self.preferences.save_interval(seconds).is_err() {
                    AccountStatus::Failed
                } else {
                    self.next.restore(0);
                    AccountStatus::Saved
                }
            } else {
                AccountStatus::Ready
            };
            self.report_preferences();
            self.updates.send(PlayerUpdate::Account(status));
            return;
        }
        if self.account.is_some()
            && !self.authorize(Permission::Internet, PendingAction::Settings(interval))
        {
            self.updates
                .send(PlayerUpdate::Account(AccountStatus::Restricted));
            return;
        }
        let Some((id, token)) = &self.account else {
            self.updates
                .send(PlayerUpdate::Account(AccountStatus::Setup));
            return;
        };
        if !self.system.wifi_online || !self.system.awake {
            self.updates
                .send(PlayerUpdate::Account(AccountStatus::Offline));
            return;
        }
        self.updates
            .send(PlayerUpdate::Account(AccountStatus::Loading));
        let url = format!("https://trmnl.com/api/devices/{id}");
        let bearer = CString::new(format!("Bearer {}", token.to_string_lossy())).unwrap();
        let patch = interval.and_then(refresh_patch);
        let headers = [
            (c"Authorization", bearer.as_c_str()),
            (c"Content-Type", c"application/json"),
        ];
        let mut request = network::get(&url).headers(&headers);
        if let Some(data) = &patch {
            request = request.patch(data.as_bytes());
        }
        let device = request
            .body(MAX_RESPONSE_BYTES)
            .ok()
            .and_then(|bytes| DeviceInfo::from_response(&bytes));
        if let Some(device) = device {
            let status = match interval {
                Some(seconds) if device.refresh_seconds == seconds => AccountStatus::Saved,
                Some(_) => AccountStatus::Failed,
                None => AccountStatus::Ready,
            };
            self.updates.send(PlayerUpdate::Device(device));
            self.updates.send(PlayerUpdate::Account(status));
        } else {
            self.updates
                .send(PlayerUpdate::Account(AccountStatus::Failed));
        }
    }

    fn refresh(&mut self, special: Option<Special>) {
        if self.active && self.last.is_none() {
            self.updates.send(PlayerUpdate::State(Status::Syncing));
        }
        let result = match self.preferences.source {
            Source::Local => self.local_image().map(|image| CheckIn {
                action: None,
                screen: Some(image),
                interval: self.preferences.local_seconds,
                synchronized: false,
            }),
            Source::Cloud | Source::Custom => {
                let request = if self.preferences.source == Source::Cloud && special.is_none() {
                    self.next.cloud_request()
                } else {
                    CloudRequest::Advance
                };
                self.remote_image(request, special)
            }
        };
        let CheckIn {
            screen,
            interval,
            action,
            synchronized,
        } = match result {
            Ok(value) => value,
            Err(error) => {
                self.last_result = "failed";
                self.status = if special.is_some() && error != Status::Unlinked {
                    Status::ActionFailed
                } else {
                    error
                };
                self.report_availability();
                self.next.retry(now_ms(), self.preferences.source);
                return;
            }
        };
        let mut changed = false;
        self.last_result = "held";
        if action == Some(Special::SendToMe) {
            // The email acknowledgement carries no screen and no new deadline.
            self.status = Status::SendRequested;
            self.report_availability();
            return;
        }
        let same_screen = screen
            .as_ref()
            .is_some_and(|image| self.last.as_deref() == Some(image.bytes.as_slice()));
        let now = now_ms();
        let deadline = if synchronized {
            self.next.synchronized(now, interval, same_screen)
        } else {
            self.next.updated(now, interval)
        };
        if action == Some(Special::Identify) && screen.is_none() {
            self.status = Status::Identified;
            self.report_availability();
            return;
        }
        if let Some(ScreenImage { bytes, frame }) = screen {
            self.last_result = "unchanged";
            if !same_screen {
                if self.active {
                    self.updates.image(&bytes, frame);
                }
                self.last = Some(bytes);
                changed = true;
                self.last_result = "updated";
            }
            self.temporary_screen = action == Some(Special::Identify);
        }
        self.status = if self.last.is_some() {
            Status::Current
        } else {
            Status::Holding
        };
        self.report_availability();
        if self.preferences.source == Source::Cloud
            && !self.temporary_screen
            && let Some(image) = &self.last
            && let Err(err) = filesystem::path(CACHE).and_then(|path| {
                cache::save(&path, deadline, image, changed, || {
                    // Let the idle task and USB shell run between FAT writes.
                    thread::sleep(Duration::from_millis(20));
                })
            })
        {
            eprintln!("TRMNL cache save failed ({err})");
        }
    }

    fn local_image(&mut self) -> Result<ScreenImage, Status> {
        let directory = filesystem::path(PLAYLIST_DIRECTORY).map_err(|_| Status::Empty)?;
        let _ = fs::create_dir_all(&directory);
        let mut files: Vec<PathBuf> = fs::read_dir(directory)
            .map_err(|_| Status::Empty)?
            .filter_map(|entry| Some(entry.ok()?.path()))
            .filter(|path| {
                path.extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| {
                        ext.eq_ignore_ascii_case("bmp") || ext.eq_ignore_ascii_case("png")
                    })
            })
            .collect();
        files.sort_unstable();
        if files.is_empty() {
            return Err(Status::Empty);
        }
        let start = self.local_index % files.len();
        for index in (start..files.len()).chain(0..start) {
            if let Ok(bytes) = read_limited(&files[index], MAX_IMAGE_BYTES)
                && let Ok(image) = ScreenImage::decode(bytes)
            {
                self.local_index = index + 1;
                return Ok(image);
            }
        }
        Err(Status::Invalid)
    }

    fn current_display(&self) -> Result<Option<Display>, Status> {
        let link = self.identity.link.as_ref().ok_or(Status::Setup)?;
        let headers = [(c"Access-Token", link.token.as_c_str())];
        match network::get(CURRENT_DISPLAY_URL)
            .headers(&headers)
            .body(MAX_RESPONSE_BYTES)
        {
            Ok(response) => Display::parse_current(&response).map_err(display_error_status),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(response_error_status(error)),
        }
    }

    fn advance_display(&self, special: Option<Special>) -> Result<Display, Status> {
        let custom = self.preferences.source == Source::Custom;
        let custom_url;
        let mut cloud_headers;
        let readings: Vec<_>;
        let mac;
        let (url, headers): (&str, &[(&CStr, &CStr)]) = if custom {
            let base = self.server.as_ref().ok_or(Status::Setup)?;
            custom_url = format!("{base}/api/display");
            (&custom_url, &[])
        } else {
            let link = self.identity.link.as_ref().ok_or(Status::Setup)?;
            let token = &link.token;
            cloud_headers = vec![
                (c"Access-Token", token.as_c_str()),
                (c"Model", c"x"),
                (c"FW-Version", VERSION_HEADER),
                (c"Width", c"1872"),
                (c"Height", c"1404"),
            ];
            if let Some(action) = special {
                cloud_headers.push(action.header());
            }
            // The token is sufficient for playback. A new prompt, denial or
            // revocation omits optional headers without advancing twice.
            if trmnl_access::allows(Permission::DeviceInformation, self.active) {
                mac = link
                    .friendly_id
                    .as_ref()
                    .and_then(|_| trmnl_access::cloud_address(self.active))
                    .and_then(setup::format_mac)
                    .and_then(|address| CString::new(address).ok());
                if let Some(mac) = &mac {
                    cloud_headers.push((c"ID", mac.as_c_str()));
                }
                readings = device_readings(self.system).collect();
                cloud_headers.extend(
                    readings
                        .iter()
                        .map(|(name, value)| (*name, value.as_c_str())),
                );
            }
            (DISPLAY_URL, &cloud_headers)
        };
        let response = network::get(url)
            .headers(headers)
            .allow_local_http(custom)
            .body(MAX_RESPONSE_BYTES)
            .map_err(response_error_status)?;
        Display::parse_for(&response, self.preferences.source, special)
            .map_err(display_error_status)
    }

    fn remote_image(
        &mut self,
        request: CloudRequest,
        special: Option<Special>,
    ) -> Result<CheckIn, Status> {
        let current = match request {
            CloudRequest::Current => self.current_display()?,
            CloudRequest::Advance => None,
        };
        let (display, synchronized) = match current {
            Some(display) => (display, true),
            None => (self.advance_display(special)?, false),
        };
        let custom = self.preferences.source == Source::Custom;
        let interval = display.refresh_seconds;
        let action = display.action;
        // The server can reuse a filename for new artwork. Only the bytes
        // establish equality. A schedule-only reply still needs no download.
        let Some(url) = display
            .image_url
            .filter(|_| action != Some(Special::SendToMe))
        else {
            return Ok(CheckIn {
                action,
                screen: None,
                interval,
                synchronized,
            });
        };
        let foreground = self.active && trmnl_access::foreground();
        let mut waiting = None;
        let policy = if custom {
            DestinationPolicy::Numeric
        } else {
            DestinationPolicy::Cloud
        };
        let image = network::download_checked(url, MAX_IMAGE_BYTES, custom, |url| {
            let Some(permission) = policy.permission(url) else {
                return false;
            };
            match trmnl_access::request(permission, foreground) {
                Authorization::Allowed => true,
                Authorization::Waiting(token) => {
                    waiting = Some(token);
                    false
                }
                Authorization::Blocked => false,
            }
        })
        .map_err(|_| Status::Offline)
        .and_then(ScreenImage::decode);
        if let Some(token) = waiting {
            self.pending = Some((token, PendingAction::Refresh));
        }
        // A Cloud identification request may arrive at a normal check-in.
        // If its artwork fails to load, show the paired ID instead of leaving
        // the previous playlist screen up with no identification feedback.
        if image.is_err()
            && action == Some(Special::Identify)
            && self
                .identity
                .link
                .as_ref()
                .is_some_and(|link| link.friendly_id.is_some())
        {
            return Ok(CheckIn {
                action,
                screen: None,
                interval,
                synchronized,
            });
        }
        Ok(CheckIn {
            action,
            screen: Some(image?),
            interval,
            synchronized,
        })
    }
}

struct CheckIn {
    action: Option<Special>,
    screen: Option<ScreenImage>,
    interval: u32,
    synchronized: bool,
}

fn display_error_status(error: DisplayError) -> Status {
    match error {
        DisplayError::Unlinked => Status::Unlinked,
        DisplayError::Invalid => Status::Invalid,
    }
}

fn response_error_status(error: io::Error) -> Status {
    if error.kind() == io::ErrorKind::InvalidData {
        Status::Invalid
    } else {
        Status::Offline
    }
}

struct ScreenImage {
    bytes: Vec<u8>,
    frame: Frame,
}

impl ScreenImage {
    fn decode(bytes: Vec<u8>) -> Result<Self, Status> {
        let frame = Frame::decode(&bytes).map_err(|_| Status::Invalid)?;
        Ok(Self { bytes, frame })
    }
}

fn read_limited(path: &Path, limit: usize) -> io::Result<Vec<u8>> {
    let file = File::open(path)?;
    let len = file.metadata()?.len();
    if len > limit as u64 {
        return Err(io::Error::other("image exceeds read limit"));
    }
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(len as usize)?;
    file.take((limit + 1) as u64).read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(io::Error::other("image exceeds read limit"));
    }
    Ok(bytes)
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
