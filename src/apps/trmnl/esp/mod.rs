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
    DISPLAY_URL, Display, DisplayError, Frame, MAX_IMAGE_BYTES, MAX_RESPONSE_BYTES, Schedule,
    account::{DeviceInfo, refresh_patch},
    cache,
    check_in::device_readings,
    setup::{self, DeviceLink, SETUP_URL, SetupError},
    special::Special,
    wire::{AccountStatus, PLAYLIST_DIRECTORY, Pairing, Source, Status},
};
use mintley::os::{background::ServiceContext, display::Rotation, filesystem};

mod identity;
mod preferences;

use crate::os::network;
use identity::Identity;
use preferences::TrmnlPreferences;

const VERSION_HEADER: &CStr =
    match CStr::from_bytes_with_nul(concat!(env!("CARGO_PKG_VERSION"), "-mintley\0").as_bytes()) {
        Ok(version) => version,
        Err(_) => panic!("invalid firmware version"),
    };
const MAX_COMMAND: usize = 1024;
#[cfg(feature = "trmnl-x")]
pub(crate) static WORK: std::sync::Mutex<Option<mintley::os::power::WakeJob>> =
    std::sync::Mutex::new(None);
const CACHE: &str = "/var/lib/trmnl/screen.cache";

enum Command {
    Open,
    Resume,
    Status,
    Close,
    Next,
    Info,
    Interval(u32),
    Mode(Source),
    Fullscreen(bool),
    Background(bool),
    ImageRotation(Rotation),
    System(ServiceContext),
    Token(CString),
    Identity,
    Pair,
    Special(Special),
    Account(u64, CString),
    Server(String),
}

#[derive(Default)]
pub struct App {
    line: Option<Vec<u8>>,
    worker: Option<SyncSender<Command>>,
    system: ServiceContext,
}

impl App {
    pub fn start() -> Self {
        let mut app = Self::default();
        let preferences = TrmnlPreferences::open();
        if preferences.background {
            app.start_worker(preferences);
        }
        app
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

    /// The radio may have slept through a worker timeout. Always deliver
    /// the first live service snapshot after resuming, even for the same AP.
    #[cfg(feature = "trmnl-x")]
    pub fn resumed(&mut self) {
        self.system.awake = false;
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
            account_report(AccountStatus::Failed);
        }
    }

    fn start_worker(&mut self, preferences: TrmnlPreferences) -> bool {
        let system = self.system;
        let (sender, receiver) = mpsc::sync_channel(8);
        if thread::Builder::new()
            .name("mintley-trmnl".into())
            .stack_size(24 * 1024)
            .spawn(move || Player::new(preferences, system).run(receiver))
            .is_err()
        {
            report(Status::Offline);
            account_report(AccountStatus::Failed);
            return false;
        }
        self.worker = Some(sender);
        true
    }
}

fn parse_command(line: &[u8]) -> Option<Command> {
    if line.len() > MAX_COMMAND {
        return None;
    }
    let line = std::str::from_utf8(line).ok()?;
    let (operation, args) = line.split_once(' ').unwrap_or((line, ""));
    match (operation, args) {
        ("o", "") => Some(Command::Open),
        ("resume", "") => Some(Command::Resume),
        ("status", "") => Some(Command::Status),
        ("c", "") => Some(Command::Close),
        ("n", "") => Some(Command::Next),
        ("i", "") => Some(Command::Info),
        ("interval", seconds) => Some(Command::Interval(seconds.parse().ok()?)),
        ("source", mode) => Some(Command::Mode(Source::parse(mode)?)),
        ("fullscreen", "1") => Some(Command::Fullscreen(true)),
        ("fullscreen", "0") => Some(Command::Fullscreen(false)),
        ("background", "1") => Some(Command::Background(true)),
        ("background", "0") => Some(Command::Background(false)),
        ("rotate", value) => Some(Command::ImageRotation(Rotation::from_degrees(
            value.parse().ok()?,
        )?)),
        ("device-token", token) => Some(Command::Token(setup::device_token(token)?)),
        ("identity", "") => Some(Command::Identity),
        ("pair", "") => Some(Command::Pair),
        ("special", name) => Some(Command::Special(Special::parse(name)?)),
        ("account", args) => {
            let (id, token) = args.split_once(' ')?;
            let id = id.parse::<u64>().ok().filter(|&value| value > 0)?;
            Some(Command::Account(id, setup::device_token(token)?))
        }
        ("server", url) => Some(Command::Server(identity::server_url(url)?)),
        _ => None,
    }
}

struct Player {
    preferences: TrmnlPreferences,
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
}

impl Player {
    fn new(preferences: TrmnlPreferences, system: ServiceContext) -> Self {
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
        let status = if last.is_some() {
            Status::Current
        } else {
            Status::Waiting
        };
        Self {
            preferences,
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
        }
    }

    fn run(mut self, commands: Receiver<Command>) {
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
            #[cfg(feature = "trmnl-x")]
            let mut work = WORK.lock().unwrap();
            if let Some(command) = command {
                self.handle(command);
            }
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
            #[cfg(feature = "trmnl-x")]
            {
                *work = self.can_refresh().then(|| mintley::os::power::WakeJob {
                    at_ms: self.next.deadline_ms(),
                    network: self.preferences.source.requires_wifi(),
                });
            }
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
        self.configured()
            && self.system.allows_run(
                self.active,
                self.preferences.background,
                self.preferences.source.requires_wifi(),
            )
    }

    fn handle(&mut self, command: Command) {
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
            Command::Open | Command::Resume => {
                if matches!(command, Command::Open) && self.preferences.source == Source::Cloud {
                    self.next.launch_cloud(now_ms());
                }
                self.active = true;
                self.report_preferences();
                if let Some(image) = &self.last {
                    match Frame::decode(image) {
                        Ok(frame) => report_image(image, frame),
                        Err(_) => self.status = Status::Invalid,
                    }
                }
                self.report_availability();
            }
            Command::Close => self.active = false,
            Command::Next if self.active => self.next.restore(0),
            Command::Next => (),
            Command::Info => self.settings(None),
            Command::Interval(seconds) => self.settings(Some(seconds)),
            Command::Mode(source) => {
                if source != self.preferences.source {
                    if self.preferences.save_source(source).is_err() {
                        account_report(AccountStatus::Failed);
                        return;
                    }
                    self.last = None;
                    self.last_result = "pending";
                    self.status = Status::Waiting;
                    self.next.restore(0);
                    self.local_index = 0;
                }
                self.settings(None);
                self.report_availability();
            }
            Command::Fullscreen(fullscreen) => {
                let status = if self.preferences.save_fullscreen(fullscreen).is_ok() {
                    AccountStatus::Saved
                } else {
                    AccountStatus::Failed
                };
                self.report_preferences();
                account_report(status);
            }
            Command::Background(enabled) => {
                let status = if self.preferences.save_background(enabled).is_ok() {
                    AccountStatus::Saved
                } else {
                    AccountStatus::Failed
                };
                self.report_preferences();
                account_report(status);
            }
            Command::ImageRotation(rotation) => {
                let status = if self.preferences.save_rotation(rotation).is_ok() {
                    AccountStatus::Saved
                } else {
                    AccountStatus::Failed
                };
                self.report_preferences();
                account_report(status);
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
            Command::Identity => self.report_identity(),
            Command::Special(action) => {
                // This resumes playback from the player's menu. A scheduled
                // retry must never repeat an email or other one-shot action.
                self.active = true;
                if self.preferences.source == Source::Cloud && self.can_refresh() {
                    self.refresh(Some(action));
                } else {
                    report(Status::ActionFailed);
                }
            }
            Command::Pair => self.pair(),
            Command::Account(id, token) => self.account = Some((id, token)),
            Command::Server(url) => {
                if self.server.as_ref() == Some(&url) {
                    return;
                }
                if self.identity.save_server(&url).is_err() {
                    account_report(AccountStatus::Failed);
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
                self.next.restore(0);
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
        if self.preferences.source != Source::Cloud {
            self.report_pairing(Pairing::Unavailable);
            return;
        }
        if !self.system.awake || !self.system.wifi_online {
            self.report_pairing(Pairing::Offline);
            return;
        }
        let Some(mac) = self
            .identity
            .mac
            .as_deref()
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
        } else if self.identity.mac.is_none() || self.identity.store_unavailable() {
            Pairing::Unavailable
        } else {
            Pairing::Ready
        });
    }

    fn report_pairing(&self, state: Pairing) {
        let friendly_id = self
            .identity
            .link
            .as_ref()
            .and_then(|link| link.friendly_id.as_deref());
        crate::report!(
            "MINTLEY TRMNL PAIRING {} {} {}",
            state.code(),
            self.identity.mac.as_deref().unwrap_or("-"),
            friendly_id.unwrap_or("-")
        );
    }

    fn report_availability(&self) {
        if self.active {
            report(if !self.configured() {
                Status::Setup
            } else if self.preferences.source.requires_wifi() && !self.system.wifi_online {
                Status::Offline
            } else {
                self.status
            });
        }
    }

    fn report_preferences(&self) {
        if self.preferences.source == Source::Cloud {
            self.report_identity();
        }
        crate::report!(
            "MINTLEY TRMNL PREFERENCES {} {} {}",
            self.preferences.source.code(),
            self.preferences.local_seconds,
            u8::from(self.preferences.fullscreen),
        );
        crate::report!(
            "MINTLEY TRMNL BACKGROUND {}",
            u8::from(self.preferences.background)
        );
        crate::report!(
            "MINTLEY TRMNL IMAGE-ROTATION {}",
            self.preferences.rotation.degrees()
        );
    }

    fn settings(&mut self, interval: Option<u32>) {
        self.report_preferences();
        if interval.is_some_and(|seconds| refresh_patch(seconds).is_none()) {
            account_report(AccountStatus::Failed);
            return;
        }
        if self.preferences.source == Source::Custom {
            account_report(if interval.is_none() {
                AccountStatus::Ready
            } else {
                AccountStatus::Failed
            });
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
            account_report(status);
            return;
        }
        let Some((id, token)) = &self.account else {
            account_report(AccountStatus::Setup);
            return;
        };
        if !self.system.wifi_online || !self.system.awake {
            account_report(AccountStatus::Offline);
            return;
        }
        account_report(AccountStatus::Loading);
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
            crate::report!("MINTLEY TRMNL DEVICE {}", device.to_report());
            account_report(match interval {
                Some(seconds) if device.refresh_seconds == seconds => AccountStatus::Saved,
                Some(_) => AccountStatus::Failed,
                None => AccountStatus::Ready,
            });
        } else {
            account_report(AccountStatus::Failed);
        }
    }

    fn refresh(&mut self, special: Option<Special>) {
        if self.active && self.last.is_none() {
            report(Status::Syncing);
        }
        let result = match self.preferences.source {
            Source::Local => self.local_image().map(|image| CheckIn {
                action: None,
                screen: Some(image),
                interval: self.preferences.local_seconds,
            }),
            Source::Cloud | Source::Custom => self.remote_image(special),
        };
        let CheckIn {
            screen,
            interval,
            action,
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
                self.next.retry(now_ms());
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
        let deadline = self.next.updated(now_ms(), interval);
        if action == Some(Special::Identify) && screen.is_none() {
            self.status = Status::Identified;
            self.report_availability();
            return;
        }
        if let Some(ScreenImage { bytes, frame }) = screen {
            self.last_result = "unchanged";
            if self.last.as_deref() != Some(&bytes) {
                if self.active {
                    report_image(&bytes, frame);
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
            && let Err(err) = filesystem::path(CACHE)
                .and_then(|path| cache::save(&path, deadline, image, changed))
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

    fn remote_image(&self, special: Option<Special>) -> Result<CheckIn, Status> {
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
            mac = link
                .friendly_id
                .as_ref()
                .and(self.identity.mac.as_deref())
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
            (DISPLAY_URL, &cloud_headers)
        };
        let response = network::get(url)
            .headers(headers)
            .allow_local_http(custom)
            .body(MAX_RESPONSE_BYTES)
            .map_err(|error| {
                if error.kind() == io::ErrorKind::InvalidData {
                    Status::Invalid
                } else {
                    Status::Offline
                }
            })?;
        let display =
            Display::parse_for(&response, self.preferences.source, special).map_err(|error| {
                match error {
                    DisplayError::Unlinked => Status::Unlinked,
                    DisplayError::Invalid => Status::Invalid,
                }
            })?;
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
            });
        };
        let image = network::download(url, MAX_IMAGE_BYTES, |_| custom)
            .map_err(|_| Status::Offline)
            .and_then(ScreenImage::decode);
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
            });
        }
        Ok(CheckIn {
            action,
            screen: Some(image?),
            interval,
        })
    }
}

struct CheckIn {
    action: Option<Special>,
    screen: Option<ScreenImage>,
    interval: u32,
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

fn report(status: Status) {
    crate::report!("MINTLEY TRMNL STATE {}", status.code());
}

fn account_report(status: AccountStatus) {
    crate::report!("MINTLEY TRMNL ACCOUNT {}", status.code());
}

#[cfg(feature = "trmnl-x")]
static PENDING_FRAME: std::sync::Mutex<Option<Frame>> = std::sync::Mutex::new(None);

/// Hand the decoded Gray4 bitmap to the UI task without serializing an entire
/// screen into hex or lending the worker a display handle.
#[cfg(feature = "trmnl-x")]
pub fn take_frame() -> Option<Frame> {
    PENDING_FRAME.lock().unwrap().take()
}

#[cfg(feature = "trmnl-x")]
fn report_image(_bytes: &[u8], frame: Frame) {
    *PENDING_FRAME.lock().unwrap() = Some(frame);
}

#[cfg(not(feature = "trmnl-x"))]
fn report_image(bytes: &[u8], _frame: Frame) {
    use mintley::apps::trmnl::wire::CHUNK_BYTES;
    use std::fmt::Write;
    crate::report!("MINTLEY TRMNL IMAGE {}", bytes.len());
    let mut line = String::with_capacity(CHUNK_BYTES * 2);
    for chunk in bytes.chunks(CHUNK_BYTES) {
        line.clear();
        for byte in chunk {
            write!(line, "{byte:02x}").unwrap();
        }
        crate::report!("MINTLEY TRMNL DATA {line}");
    }
    crate::report!("MINTLEY TRMNL END");
}
