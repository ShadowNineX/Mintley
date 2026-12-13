use std::io;

use crate::os::{Preferences, network::device_mac};
use mintley::apps::trmnl::setup::{self, DeviceLink};

const MAX_SERVER_BYTES: usize = 512;

pub(super) struct Identity {
    store: Option<Preferences>,
    pub link: Option<DeviceLink>,
    pub mac: Option<String>,
}

impl Identity {
    pub fn open() -> Self {
        let store = Preferences::open("mintley_trmnl").ok();
        let link = store
            .as_ref()
            .and_then(|store| store.key("link").get().ok().flatten());
        Self {
            store,
            link,
            mac: device_mac().and_then(setup::format_mac),
        }
    }

    fn store(&self) -> io::Result<&Preferences> {
        self.store
            .as_ref()
            .ok_or_else(|| io::Error::other("TRMNL storage unavailable"))
    }

    pub fn store_unavailable(&self) -> bool {
        self.store.is_none()
    }

    pub fn save_link(&mut self, link: DeviceLink) -> io::Result<()> {
        self.link = Some(self.store()?.key("link").set(link)?);
        Ok(())
    }

    pub fn server(&self) -> Option<String> {
        let url = self.store.as_ref()?.key("server").get::<String>().ok()??;
        server_url(&url)
    }

    pub fn save_server(&self, server: &str) -> io::Result<()> {
        self.store()?
            .key("server")
            .set(server.to_owned())
            .map(|_| ())
    }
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
