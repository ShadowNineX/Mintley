//! Network destination policy for guest requests and the native playlist worker.
//! Guest transports connect to the validated numeric address and never follow
//! redirects automatically.
use mintley_api::{Permission, request::Status};
use std::net::Ipv4Addr;

pub const MAX_RESPONSE_BYTES: usize = 256;
const MAX_URL_BYTES: usize = 2048;
const MAX_REDIRECTS: usize = 4;

pub enum Response {
    Body(Vec<u8>),
    Redirect(String),
}

/// Fetch through an injected transport. `local` selects one destination class;
/// it never authorizes switching classes after a redirect.
pub fn fetch(
    url: &str,
    local: bool,
    max_bytes: usize,
    mut authorize: impl FnMut() -> Result<(), Status>,
    mut send: impl FnMut(&str, usize, bool) -> Result<Response, Status>,
) -> Result<Vec<u8>, Status> {
    if max_bytes == 0 || max_bytes > MAX_RESPONSE_BYTES {
        return Err(Status::Invalid);
    }
    let mut url = url.to_owned();
    for redirects in 0..=MAX_REDIRECTS {
        let authority_end = validate(&url, local)?;
        // A redirect is a new network operation. The user may have revoked
        // access, closed the app or stopped its service during the last hop.
        authorize()?;
        match send(&url, max_bytes, local)? {
            Response::Body(body) if body.len() <= max_bytes => return Ok(body),
            Response::Body(_) => return Err(Status::Capacity),
            Response::Redirect(_) if redirects == MAX_REDIRECTS => return Err(Status::Failed),
            Response::Redirect(next) if next.starts_with('/') && !next.starts_with("//") => {
                url = format!("{}{}", &url[..authority_end], next);
            }
            Response::Redirect(next) => url = next,
        }
    }
    Err(Status::Failed)
}

/// Only image URLs from the authenticated Cloud API may use HTTPS hostnames.
/// Custom servers, their images and installed apps always use numeric targets.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DestinationPolicy {
    Numeric,
    Cloud,
}

impl DestinationPolicy {
    pub fn permission(self, url: &str) -> Option<Permission> {
        classify(url, self).ok().map(|(permission, _)| permission)
    }
}

fn validate(url: &str, local: bool) -> Result<usize, Status> {
    let (permission, end) = classify(url, DestinationPolicy::Numeric)?;
    let granted = if local {
        Permission::LocalNetwork
    } else {
        Permission::Internet
    };
    (permission == granted).then_some(end).ok_or(Status::Denied)
}

fn cloud_hostname(host: &str) -> bool {
    let tld = host.rsplit('.').next().unwrap_or_default();
    let valid_labels = host.split('.').all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && label.as_bytes()[0].is_ascii_alphanumeric()
            && label.as_bytes()[label.len() - 1].is_ascii_alphanumeric()
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    });
    host.contains('.')
        && host.len() <= 253
        && valid_labels
        && tld.len() >= 2
        && tld.bytes().all(|b| b.is_ascii_alphabetic())
}

/// Return the required permission and the end of the origin for redirects.
fn classify(url: &str, policy: DestinationPolicy) -> Result<(Permission, usize), Status> {
    if url.len() > MAX_URL_BYTES
        || !url.is_ascii()
        || url
            .bytes()
            .any(|b| b <= b' ' || b == 0x7f || b == b'\\' || b == b'#')
    {
        return Err(Status::Invalid);
    }
    let (https, offset) = if url.starts_with("https://") {
        (true, 8)
    } else if url.starts_with("http://") {
        (false, 7)
    } else {
        return Err(Status::Invalid);
    };
    let end = url[offset..]
        .find(['/', '?'])
        .map_or(url.len(), |n| offset + n);
    let authority = &url[offset..end];
    let (host, port) = authority
        .split_once(':')
        .map_or((authority, None), |(h, p)| (h, Some(p)));
    if let Some(port) = port
        && (port.is_empty()
            || !port.bytes().all(|b| b.is_ascii_digit())
            || port.parse::<u16>().ok().filter(|&p| p > 0).is_none())
    {
        return Err(Status::Invalid);
    }
    let Ok(ip) = host.parse::<Ipv4Addr>() else {
        return if policy == DestinationPolicy::Cloud && https && cloud_hostname(host) {
            Ok((Permission::Internet, end))
        } else {
            Err(Status::Denied)
        };
    };
    // Parsing and rendering must agree: no octal, integer, shorthand, escaped,
    // or other forms that another URL parser might interpret differently.
    if ip.to_string() != host {
        return Err(Status::Invalid);
    }
    let [a, b, c, _] = ip.octets();
    let private = a == 10 || (a == 172 && (16..=31).contains(&b)) || (a == 192 && b == 168);
    let excluded = a == 0
        || a == 127
        || a >= 224
        || (a == 169 && b == 254)
        || (a == 100 && (64..=127).contains(&b))
        || (a == 192 && b == 0 && (c == 0 || c == 2))
        || (a == 192 && b == 88 && c == 99)
        || (a == 198 && (b == 18 || b == 19))
        || (a == 198 && b == 51 && c == 100)
        || (a == 203 && b == 0 && c == 113);
    if excluded {
        Err(Status::Denied)
    } else if private {
        Ok((Permission::LocalNetwork, end))
    } else if https {
        Ok((Permission::Internet, end))
    } else {
        Err(Status::Denied)
    }
}

#[cfg(test)]
#[path = "../../tests/services/network.rs"]
mod tests;
