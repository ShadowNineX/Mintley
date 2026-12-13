use std::{ffi::CStr, io};

use crate::drivers::{nvs::Nvs, wifi};
use mintley::apps::trmnl::setup::{self, DeviceLink, MAX_FRIENDLY_ID_BYTES, MAX_TOKEN_BYTES};

const PRIVATE_NAMESPACE: &CStr = c"mintley_trmnl";
const DEVICE_KEY: &CStr = c"link";
const VIRTUAL_MAC_KEY: &CStr = c"virtual_mac";
const SERVER_KEY: &CStr = c"server";
const MAX_SERVER_BYTES: usize = 512;

pub(super) struct Identity {
    store: Option<Nvs>,
    pub link: Option<DeviceLink>,
    virtual_mac: Option<[u8; 6]>,
}

impl Identity {
    pub fn open() -> Self {
        let store = Nvs::open(PRIVATE_NAMESPACE).ok();
        let link = store.as_ref().and_then(load_link);
        let mut mac = [0; 6];
        let virtual_mac = store
            .as_ref()
            .and_then(|store| store.read_blob(VIRTUAL_MAC_KEY, &mut mac).ok().flatten())
            .filter(|&len| len == mac.len())
            .map(|_| mac);
        Self {
            store,
            link,
            virtual_mac,
        }
    }

    pub fn virtual_mac(&mut self) -> Option<[u8; 6]> {
        if self.virtual_mac.is_none() {
            let mac = wifi::new_local_mac();
            self.store
                .as_ref()?
                .write_blob(VIRTUAL_MAC_KEY, &mac)
                .ok()?;
            self.virtual_mac = Some(mac);
        }
        self.virtual_mac
    }

    pub fn mac(&self) -> Option<String> {
        let [a, b, c, d, e, f] = self.virtual_mac.or_else(wifi::station_mac)?;
        Some(format!("{a:02X}:{b:02X}:{c:02X}:{d:02X}:{e:02X}:{f:02X}"))
    }

    pub fn save_link(&mut self, link: DeviceLink) -> io::Result<()> {
        let store = self
            .store
            .as_ref()
            .ok_or_else(|| io::Error::other("TRMNL storage unavailable"))?;
        let token = link.token.to_bytes();
        let friendly_id = link.friendly_id.as_deref().unwrap_or("");
        let mut record = Vec::with_capacity(3 + token.len() + friendly_id.len());
        record.push(1);
        record.extend_from_slice(&(token.len() as u16).to_le_bytes());
        record.extend_from_slice(token);
        record.extend_from_slice(friendly_id.as_bytes());
        store
            .write_blob(DEVICE_KEY, &record)
            .map_err(io::Error::other)?;
        self.link = Some(link);
        Ok(())
    }

    pub fn server(&self) -> Option<String> {
        let mut value = [0; MAX_SERVER_BYTES];
        let len = self
            .store
            .as_ref()?
            .read_blob(SERVER_KEY, &mut value)
            .ok()
            .flatten()?;
        server_url(std::str::from_utf8(value.get(..len)?).ok()?)
    }

    pub fn save_server(&self, server: &str) -> io::Result<()> {
        let store = self
            .store
            .as_ref()
            .ok_or_else(|| io::Error::other("TRMNL storage unavailable"))?;
        store
            .write_blob(SERVER_KEY, server.as_bytes())
            .map_err(io::Error::other)
    }
}

fn load_link(store: &Nvs) -> Option<DeviceLink> {
    let mut record = [0; 3 + MAX_TOKEN_BYTES + MAX_FRIENDLY_ID_BYTES];
    let len = store.read_blob(DEVICE_KEY, &mut record).ok().flatten()?;
    let [1, lo, hi, tail @ ..] = record.get(..len)? else {
        return None;
    };
    let (token, friendly_id) =
        tail.split_at_checked(usize::from(u16::from_le_bytes([*lo, *hi])))?;
    Some(DeviceLink {
        token: setup::device_token(std::str::from_utf8(token).ok()?)?,
        friendly_id: std::str::from_utf8(friendly_id)
            .ok()
            .and_then(setup::friendly_id)
            .map(str::to_owned),
    })
}

pub(super) fn server_url(url: &str) -> Option<String> {
    let (scheme, address) = url.split_once("://")?;
    let authority = address.split('/').next()?;
    (matches!(scheme, "http" | "https")
        && !authority.is_empty()
        && !authority.contains('@')
        && !url.contains(['?', '#'])
        && url.len() <= MAX_SERVER_BYTES
        && url.bytes().all(|byte| byte.is_ascii_graphic()))
    .then(|| url.trim_end_matches('/').into())
}
