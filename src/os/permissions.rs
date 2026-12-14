//! An app's declared access is an upper bound. Only the OS can commit a choice.
use crate::{apps::AppId, preferences::Record, supervisor::Policy};
use core::fmt;
pub use mintley_api::Permission;

pub type Installation = [u8; 32];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Choice {
    Deny,
    WhileOpen,
    Always,
    Back,
}

impl Choice {
    pub fn parse(token: &str) -> Option<Self> {
        Some(match token {
            "deny" => Self::Deny,
            "open" => Self::WhileOpen,
            "always" => Self::Always,
            "back" => Self::Back,
            _ => return None,
        })
    }

    pub fn token(self) -> &'static str {
        match self {
            Self::Deny => "deny",
            Self::WhileOpen => "open",
            Self::Always => "always",
            Self::Back => "back",
        }
    }
}

/// A scope is selected from OS resources, never a path supplied to a driver.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Scope {
    App,
    AppId,
    Battery,
    Documents,
    Downloads,
    /// Only the system pairing adapter may use the station address.
    TrmnlCloud,
    Peer([u8; 6]),
}

impl Scope {
    pub fn for_permission(permission: Permission) -> Self {
        match permission {
            Permission::DeviceInformation => Self::AppId,
            Permission::SharedStorage => Self::Documents,
            _ => Self::App,
        }
    }

    pub fn device_scopes(app: AppId) -> &'static [Self] {
        match app {
            AppId::Trmnl => &[Self::TrmnlCloud],
            _ => &[Self::AppId, Self::Battery],
        }
    }

    pub fn valid_for_app(self, app: AppId, permission: Permission) -> bool {
        if permission == Permission::DeviceInformation {
            Self::device_scopes(app).contains(&self)
        } else {
            self.valid_for(permission)
        }
    }

    pub fn valid_for(self, permission: Permission) -> bool {
        match permission {
            Permission::SharedStorage => matches!(self, Self::Documents | Self::Downloads),
            Permission::Bluetooth => matches!(self, Self::Peer(peer) if peer != [0; 6]),
            Permission::DeviceInformation => {
                matches!(self, Self::AppId | Self::Battery | Self::TrmnlCloud)
            }
            _ => self == Self::App,
        }
    }

    pub fn label(self) -> String {
        match self {
            Self::App => "App".into(),
            Self::AppId => "App-specific identifier".into(),
            Self::Battery => "Battery level".into(),
            Self::Documents => "Documents".into(),
            Self::Downloads => "Downloads".into(),
            Self::TrmnlCloud => "Cloud pairing and check-ins".into(),
            Self::Peer(peer) => peer.map(|b| format!("{b:02X}")).join(":"),
        }
    }

    pub fn encode(self) -> u64 {
        match self {
            Self::App => 0,
            Self::AppId => 1,
            Self::Battery => 2,
            Self::Documents => 3,
            Self::Downloads => 4,
            Self::TrmnlCloud => 5,
            Self::Peer([a, b, c, d, e, f]) => u64::from_be_bytes([1, 0, a, b, c, d, e, f]),
        }
    }

    pub fn decode(value: u64) -> Option<Self> {
        Some(match value {
            0 => Self::App,
            1 => Self::AppId,
            2 => Self::Battery,
            3 => Self::Documents,
            4 => Self::Downloads,
            5 => Self::TrmnlCloud,
            n => {
                let [1, 0, a, b, c, d, e, f] = n.to_be_bytes() else {
                    return None;
                };
                Self::Peer([a, b, c, d, e, f])
            }
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Prompt {
    pub token: u64,
    pub app: AppId,
    pub permission: Permission,
    pub scope: Scope,
}

impl Prompt {
    pub fn dismissed(line: &str) -> Option<u64> {
        line.trim()
            .strip_prefix("MINTLEY DISMISS_PERMISSION ")?
            .parse()
            .ok()
    }

    pub fn description(self) -> String {
        use Permission::*;
        let operation = match (self.permission, self.scope) {
            (Internet, _) => "access the internet",
            (LocalNetwork, _) => "access the local network",
            (Notifications, _) => "show notifications",
            (SharedStorage, Scope::Documents) => "read and save files in Documents",
            (SharedStorage, Scope::Downloads) => "read and save files in Downloads",
            (Bluetooth, Scope::Peer(_)) => {
                let address = self.scope.label();
                return format!(
                    "Allow {} to read Bluetooth device {address}?",
                    self.app.title()
                );
            }
            (DeviceInformation, Scope::AppId) => "read its app-specific identifier",
            (DeviceInformation, Scope::Battery) => "read the battery level",
            (DeviceInformation, Scope::TrmnlCloud) => {
                "send the MAC address, battery level, voltage and Wi-Fi signal to TRMNL Cloud"
            }
            (BackgroundExecution, _) => "run in the background",
            (PreventSleep, _) => "keep Mintley awake",
            _ => "use an unknown resource",
        };
        format!("Allow {} to {operation}?", self.app.title())
    }

    pub fn decode(line: &str) -> Option<Self> {
        let mut fields = line.trim().strip_prefix("MINTLEY PERMISSION ")?.split(' ');
        let token = fields.next()?.parse().ok()?;
        let app = AppId::parse(fields.next()?)?;
        let permission = Permission::try_from(fields.next()?.parse::<u8>().ok()?).ok()?;
        let scope = match fields.next() {
            Some(value) => Scope::decode(value.parse().ok()?)?,
            None => Scope::for_permission(permission),
        };
        (token != 0 && fields.next().is_none() && scope.valid_for_app(app, permission)).then_some(
            Self {
                token,
                app,
                permission,
                scope,
            },
        )
    }
}

impl fmt::Display for Prompt {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            out,
            "MINTLEY PERMISSION {} {} {}",
            self.token,
            self.app.id(),
            self.permission as u8
        )?;
        if self.scope != Scope::for_permission(self.permission) {
            write!(out, " {}", self.scope.encode())?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Access {
    Denied,
    Ask,
    Deferred,
    Allowed,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Grants {
    pub identity: Installation,
    declared: u16,
    denied: u16,
    while_open: u16,
    always: u16,
    scopes: [Scope; 8],
}

impl Grants {
    /// Settings must supply an explicit selection to change a scoped resource.
    /// A choice on its own can only reuse the currently reviewed scope.
    pub fn change_setting(
        &mut self,
        permission: Permission,
        selected: Option<Scope>,
        choice: Option<Choice>,
    ) -> bool {
        if self.declared & permission.bit() == 0 {
            return false;
        }
        let Some(choice) = choice else {
            if selected.is_some() {
                return false;
            }
            self.reset(permission);
            return true;
        };
        let scope = match selected {
            Some(Scope::App) => return false,
            Some(scope) => scope,
            None if self.decision(permission).is_some() => self.scopes[permission as usize],
            None => Scope::App,
        };
        self.choose(permission, scope, choice)
    }

    pub fn reset(&mut self, permission: Permission) {
        let bit = permission.bit();
        self.denied &= !bit;
        self.while_open &= !bit;
        self.always &= !bit;
        self.scopes[permission as usize] = Scope::App;
    }

    pub fn summary(&self, app: AppId, token: u64) -> Summary {
        Summary {
            app,
            token,
            declared: self.declared,
            denied: self.denied,
            while_open: self.while_open,
            always: self.always,
            scopes: self.scopes,
            running: false,
        }
    }

    pub fn new(identity: Installation, declared: u16) -> Self {
        Self {
            identity,
            declared,
            denied: 0,
            while_open: 0,
            always: 0,
            scopes: [Scope::App; 8],
        }
    }

    pub fn reconcile(&mut self, identity: Installation, declared: u16) {
        if self.identity != identity {
            *self = Self::new(identity, declared);
            return;
        }
        self.declared = declared;
        self.denied &= declared;
        self.while_open &= declared;
        self.always &= declared;
        for permission in Permission::ALL {
            if declared & permission.bit() == 0 {
                self.scopes[permission as usize] = Scope::App;
            }
        }
    }

    pub fn policy(&self, foreground: bool) -> Policy {
        Policy {
            foreground,
            declared: self.declared,
            while_open: self.while_open,
            always: self.always,
        }
    }

    /// Let a due service reach its first scoped request when its owner returns.
    /// This does not authorize the request, start a radio or schedule a wake.
    pub fn can_request_in_service(&self, required: u16) -> bool {
        self.always & Permission::BackgroundExecution.bit() != 0
            && self.declared & required == required
            && (self.denied | self.while_open) & required == 0
    }

    pub fn decision(&self, permission: Permission) -> Option<Choice> {
        let bit = permission.bit();
        if self.denied & bit != 0 {
            Some(Choice::Deny)
        } else if self.while_open & bit != 0 {
            Some(Choice::WhileOpen)
        } else if self.always & bit != 0 {
            Some(Choice::Always)
        } else {
            None
        }
    }

    pub fn access(&self, permission: Permission, scope: Scope, foreground: bool) -> Access {
        use Access::*;
        let bit = permission.bit();
        if self.declared & bit == 0 || !scope.valid_for(permission) || self.denied & bit != 0 {
            return Denied;
        }
        if !foreground {
            let background = Permission::BackgroundExecution.bit();
            if self.denied & background != 0
                || self.while_open & (background | bit) != 0
                || self.declared & background == 0
            {
                return Denied;
            }
            if self.always & background == 0 {
                return Deferred;
            }
        }
        if self.scopes[permission as usize] == scope && (self.while_open | self.always) & bit != 0 {
            Allowed
        } else if foreground {
            Ask
        } else {
            Deferred
        }
    }

    /// The caller persists the returned change before doing any work.
    pub fn choose(&mut self, permission: Permission, scope: Scope, choice: Choice) -> bool {
        let bit = permission.bit();
        if self.declared & bit == 0 || choice == Choice::Back || !scope.valid_for(permission) {
            return false;
        }
        self.denied &= !bit;
        self.while_open &= !bit;
        self.always &= !bit;
        self.scopes[permission as usize] = scope;
        match choice {
            Choice::Deny => self.denied |= bit,
            Choice::WhileOpen => self.while_open |= bit,
            Choice::Always => self.always |= bit,
            Choice::Back => unreachable!(),
        }
        true
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Summary {
    pub running: bool,
    pub app: AppId,
    pub token: u64,
    pub declared: u16,
    pub denied: u16,
    pub while_open: u16,
    pub always: u16,
    pub scopes: [Scope; 8],
}

impl Summary {
    pub fn scope(&self, permission: Permission) -> Scope {
        self.scopes[permission as usize]
    }

    pub fn decision(&self, permission: Permission) -> Option<Choice> {
        let bit = permission.bit();
        if self.denied & bit != 0 {
            Some(Choice::Deny)
        } else if self.while_open & bit != 0 {
            Some(Choice::WhileOpen)
        } else if self.always & bit != 0 {
            Some(Choice::Always)
        } else {
            None
        }
    }

    pub fn decode(line: &str) -> Option<Self> {
        let mut fields = line.trim().strip_prefix("MINTLEY ACCESS ")?.split(' ');
        let token = fields.next()?.parse().ok()?;
        let app = AppId::parse(fields.next()?)?;
        let mut grants = Grants::new([0; 32], fields.next()?.parse().ok()?);
        grants.denied = fields.next()?.parse().ok()?;
        grants.while_open = fields.next()?.parse().ok()?;
        grants.always = fields.next()?.parse().ok()?;
        let running = match fields.next()? {
            "1" => true,
            "0" => false,
            _ => return None,
        };
        for scope in &mut grants.scopes {
            *scope = Scope::decode(fields.next()?.parse().ok()?)?;
        }
        (token != 0 && fields.next().is_none()).then(|| Self {
            running,
            ..grants.summary(app, token)
        })
    }
}

impl fmt::Display for Summary {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            out,
            "MINTLEY ACCESS {} {} {} {} {} {}",
            self.token,
            self.app.id(),
            self.declared,
            self.denied,
            self.while_open,
            self.always
        )?;
        write!(out, " {}", u8::from(self.running))?;
        for scope in self.scopes {
            write!(out, " {}", scope.encode())?;
        }
        Ok(())
    }
}

impl Record for Grants {
    const MAX_BYTES: usize = 1 + 32 + 8 + 8 * 8;

    fn encode(&self, out: &mut Vec<u8>) {
        out.push(1);
        out.extend_from_slice(&self.identity);
        for mask in [self.declared, self.denied, self.while_open, self.always] {
            out.extend_from_slice(&mask.to_le_bytes());
        }
        for scope in self.scopes {
            out.extend_from_slice(&scope.encode().to_le_bytes());
        }
    }

    fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() != Self::MAX_BYTES || bytes[0] != 1 {
            return None;
        }
        let mask = |i| u16::from_le_bytes([bytes[i], bytes[i + 1]]);
        let mut grants = Self::new(bytes[1..33].try_into().ok()?, mask(33));
        grants.denied = mask(35);
        grants.while_open = mask(37);
        grants.always = mask(39);
        let assigned = grants.denied | grants.while_open | grants.always;
        if grants.declared & !0xff != 0
            || assigned & !grants.declared != 0
            || grants.denied & grants.while_open != 0
            || (grants.denied | grants.while_open) & grants.always != 0
        {
            return None;
        }
        for (i, chunk) in bytes[41..].as_chunks::<8>().0.iter().enumerate() {
            let scope = Scope::decode(u64::from_le_bytes(*chunk))?;
            let permission = Permission::ALL[i];
            if assigned & permission.bit() != 0 && !scope.valid_for(permission) {
                return None;
            }
            grants.scopes[i] = scope;
        }
        Some(grants)
    }
}

#[cfg(test)]
#[path = "../../tests/os/permissions.rs"]
mod tests;
