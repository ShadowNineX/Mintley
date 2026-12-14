//! Optional host-loopback package downloads for emulator tests only.
use std::sync::atomic::{AtomicBool, Ordering};

use crate::os::network;
use mintley::os::apps::Failure;
use mintley::os::package::MAX_PACKAGE_BYTES;

const EMULATOR_HOST: &str = "10.0.2.1";
static LOCAL_HTTP: AtomicBool = AtomicBool::new(false);

pub(super) fn enable_local_http() {
    LOCAL_HTTP.store(true, Ordering::Relaxed);
}

pub(super) fn download(url: &str) -> Result<Vec<u8>, Failure> {
    let local = LOCAL_HTTP
        .load(Ordering::Relaxed)
        .then(|| local_url(url))
        .flatten();
    let allow_local = local.is_some();
    network::download(
        local.unwrap_or_else(|| url.into()),
        MAX_PACKAGE_BYTES,
        |url| allow_local && emulator_url(url),
    )
    .map_err(|_| Failure::Download)
}

fn local_url(url: &str) -> Option<String> {
    let address = url.strip_prefix("http://")?;
    let (authority, path) = address.split_once('/')?;
    let (host, port) = authority.split_once(':').unwrap_or((authority, "80"));
    let port = port.parse::<u16>().ok().filter(|&port| port != 0)?;
    if matches!(host, "localhost" | "127.0.0.1" | EMULATOR_HOST) {
        return Some(format!("http://{EMULATOR_HOST}:{port}/{path}"));
    }
    None
}

fn emulator_url(url: &str) -> bool {
    let Some((authority, _)) = url
        .strip_prefix("http://")
        .and_then(|url| url.split_once('/'))
    else {
        return false;
    };
    let (host, port) = authority.split_once(':').unwrap_or((authority, "80"));
    host == EMULATOR_HOST && port.parse::<u16>().is_ok_and(|port| port != 0)
}
