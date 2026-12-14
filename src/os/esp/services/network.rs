//! Network access for trusted services. Requests never power on a radio.
//! Only anonymous downloads may follow redirects.
use crate::drivers::{
    http::{self, Response},
    wifi,
};
use std::{ffi::CStr, io};

pub fn online() -> bool {
    wifi::online()
}

pub struct Request<'a> {
    url: &'a str,
    headers: &'a [(&'a CStr, &'a CStr)],
    patch: Option<&'a [u8]>,
    allow_http: bool,
}

pub fn get(url: &str) -> Request<'_> {
    Request {
        url,
        headers: &[],
        patch: None,
        allow_http: false,
    }
}

impl<'a> Request<'a> {
    pub fn headers(mut self, headers: &'a [(&'a CStr, &'a CStr)]) -> Self {
        self.headers = headers;
        self
    }

    pub fn patch(mut self, data: &'a [u8]) -> Self {
        self.patch = Some(data);
        self
    }

    pub fn allow_local_http(mut self, allow: bool) -> Self {
        self.allow_http = allow;
        self
    }

    fn send(self, limit: usize) -> io::Result<Response> {
        if !online() {
            return Err(io::Error::new(
                io::ErrorKind::NotConnected,
                "Connect to Wi-Fi",
            ));
        }
        http::request(self.url, self.headers, self.patch, limit, self.allow_http)
    }

    pub fn body(self, limit: usize) -> io::Result<Vec<u8>> {
        match self.send(limit)? {
            Response::Body(bytes) => Ok(bytes),
            Response::Redirect(_) => Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Unexpected redirect",
            )),
        }
    }
}

pub fn download(
    mut url: String,
    limit: usize,
    allow_http: impl Fn(&str) -> bool,
) -> io::Result<Vec<u8>> {
    for _ in 0..=4 {
        match get(&url).allow_local_http(allow_http(&url)).send(limit)? {
            Response::Body(body) => return Ok(body),
            Response::Redirect(next) if next.starts_with('/') && !next.starts_with("//") => {
                let (scheme, address) = url.split_once("://").unwrap();
                let host = address.split('/').next().unwrap();
                url = format!("{scheme}://{host}{next}");
            }
            Response::Redirect(next) => url = next,
        }
    }
    Err(io::Error::other("too many redirects"))
}

/// A checked download for trusted built-ins. Authorize every destination before
/// opening it, including redirect targets; the ordinary system API is unchanged.
pub fn download_checked(
    mut url: String,
    limit: usize,
    allow_http: bool,
    mut allow: impl FnMut(&str) -> bool,
) -> io::Result<Vec<u8>> {
    for _ in 0..=4 {
        if !allow(&url) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "destination denied",
            ));
        }
        match get(&url).allow_local_http(allow_http).send(limit)? {
            Response::Body(body) => return Ok(body),
            Response::Redirect(next) if next.starts_with('/') && !next.starts_with("//") => {
                let (scheme, address) = url.split_once("://").ok_or(io::ErrorKind::InvalidInput)?;
                let authority = address
                    .split(['/', '?', '#'])
                    .next()
                    .ok_or(io::ErrorKind::InvalidInput)?;
                url = format!("{scheme}://{authority}{next}");
            }
            Response::Redirect(next) => url = next,
        }
    }
    Err(io::Error::other("too many redirects"))
}

/// A separate path for untrusted apps. The portable policy admits only numeric
/// addresses, so the HTTP client cannot resolve a different destination.
pub(crate) fn app_fetch(
    url: &str,
    local: bool,
    max_bytes: usize,
    authorize: impl Fn() -> Result<(), mintley::api::request::Status>,
) -> Result<Vec<u8>, mintley::api::request::Status> {
    use mintley::api::request::Status;
    use mintley::os::network_policy::{self, Response as AppResponse};

    if !online() {
        return Err(Status::Failed);
    }
    network_policy::fetch(
        url,
        local,
        max_bytes,
        authorize,
        |url, limit, allow_http| match http::request(url, &[], None, limit, allow_http) {
            Ok(Response::Body(body)) => Ok(AppResponse::Body(body)),
            Ok(Response::Redirect(next)) => Ok(AppResponse::Redirect(next)),
            Err(_) => Err(Status::Failed),
        },
    )
}
