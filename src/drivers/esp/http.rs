use std::{
    ffi::{CStr, CString},
    io, ptr,
    time::{Duration, Instant},
};

use esp_idf_sys as sys;

struct Client(sys::esp_http_client_handle_t);

impl Drop for Client {
    fn drop(&mut self) {
        unsafe { sys::esp_http_client_cleanup(self.0) };
    }
}

#[derive(Default)]
struct ResponseHeaders {
    location: Option<String>,
}

unsafe extern "C" fn on_event(event: *mut sys::esp_http_client_event_t) -> i32 {
    let Some(event) = (unsafe { event.as_ref() }) else {
        return 0;
    };
    if event.event_id == sys::esp_http_client_event_id_t_HTTP_EVENT_ON_HEADER
        && !event.header_key.is_null()
        && !event.header_value.is_null()
        && unsafe { CStr::from_ptr(event.header_key) }
            .to_bytes()
            .eq_ignore_ascii_case(b"location")
    {
        let value = unsafe { CStr::from_ptr(event.header_value) }.to_bytes();
        if value.len() <= 4096
            && let Ok(value) = std::str::from_utf8(value)
        {
            let headers = unsafe { &mut *event.user_data.cast::<ResponseHeaders>() };
            headers.location = Some(value.into());
        }
    }
    0
}

pub enum Response {
    Body(Vec<u8>),
    Redirect(String),
}

pub fn request(
    url: &str,
    headers: &[(&CStr, &CStr)],
    patch: Option<&[u8]>,
    limit: usize,
    local_http: bool,
) -> io::Result<Response> {
    if !(url.starts_with("https://")
        || local_http && url.starts_with("http://") && headers.is_empty())
    {
        return Err(io::Error::other("expected HTTPS"));
    }
    let _transfer = crate::drivers::wifi::TRANSFERS
        .read()
        .map_err(|_| io::Error::other("Wi-Fi transfer lock poisoned"))?;
    #[cfg(feature = "trmnl-x")]
    let tunnel = crate::drivers::modem::online()
        .then(|| crate::drivers::modem::Tunnel::open(url))
        .transpose()?;
    #[cfg(feature = "trmnl-x")]
    let url = tunnel.as_ref().map_or(url, |t| t.url.as_str());
    let url = CString::new(url).map_err(io::Error::other)?;
    let mut response_headers = ResponseHeaders::default();
    let config = sys::esp_http_client_config_t {
        url: url.as_ptr(),
        // The loopback peer transports opaque TLS bytes. Verify the original
        // server and send its name in SNI, never the loopback address.
        #[cfg(feature = "trmnl-x")]
        common_name: tunnel
            .as_ref()
            .map_or(ptr::null(), |t| t.server_name.as_ptr()),
        crt_bundle_attach: Some(sys::esp_crt_bundle_attach),
        timeout_ms: 5000,
        disable_auto_redirect: true,
        max_authorization_retries: -1,
        method: if patch.is_some() {
            sys::esp_http_client_method_t_HTTP_METHOD_PATCH
        } else {
            sys::esp_http_client_method_t_HTTP_METHOD_GET
        },
        user_data: ptr::from_mut(&mut response_headers).cast(),
        event_handler: Some(on_event),
        ..Default::default()
    };
    let handle = unsafe { sys::esp_http_client_init(&config) };
    if handle.is_null() {
        return Err(io::Error::other("could not initialize HTTPS"));
    }
    let client = Client(handle);
    for (name, value) in headers {
        check(unsafe { sys::esp_http_client_set_header(client.0, name.as_ptr(), value.as_ptr()) })?;
    }
    #[cfg(feature = "trmnl-x")]
    if let Some(tunnel) = &tunnel {
        check(unsafe {
            sys::esp_http_client_set_header(client.0, c"Host".as_ptr(), tunnel.host_header.as_ptr())
        })?;
    }

    check(unsafe {
        sys::esp_http_client_open(client.0, patch.map_or(0, |body| body.len() as i32))
    })?;
    if let Some(mut pending) = patch {
        while !pending.is_empty() {
            let written = unsafe {
                sys::esp_http_client_write(client.0, pending.as_ptr().cast(), pending.len() as i32)
            };
            if written <= 0 {
                return Err(io::Error::other("could not send HTTPS request"));
            }
            pending = &pending[written as usize..];
        }
    }

    let length = unsafe { sys::esp_http_client_fetch_headers(client.0) };
    let status = unsafe { sys::esp_http_client_get_status_code(client.0) };
    if matches!(status, 301 | 302 | 303 | 307 | 308) {
        // Cleanup may still use the event callback and its header buffer.
        drop(client);
        return response_headers
            .location
            .map(Response::Redirect)
            .ok_or_else(|| io::Error::other("redirect without a destination"));
    }
    if status == 404 {
        return Err(io::ErrorKind::NotFound.into());
    }
    if !(200..300).contains(&status) || length > limit as i64 {
        return Err(io::Error::other(format!("HTTPS response status {status}")));
    }

    let mut body = Vec::new();
    body.try_reserve_exact(length.max(0) as usize)?;
    let mut buffer = [0u8; 2048];
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let count = unsafe {
            sys::esp_http_client_read(client.0, buffer.as_mut_ptr().cast(), buffer.len() as i32)
        };
        if count == 0 {
            break;
        }
        if count < 0 || body.len() + count as usize > limit || Instant::now() >= deadline {
            return Err(io::Error::other("invalid or oversized HTTPS response"));
        }
        body.try_reserve(count as usize)?;
        body.extend_from_slice(&buffer[..count as usize]);
    }
    if !(unsafe { sys::esp_http_client_is_complete_data_received(client.0) }) {
        return Err(io::Error::other("incomplete HTTPS response"));
    }
    Ok(Response::Body(body))
}

pub fn download(
    mut url: String,
    limit: usize,
    allow_http: impl Fn(&str) -> bool,
) -> io::Result<Vec<u8>> {
    for _ in 0..=4 {
        match request(&url, &[], None, limit, allow_http(&url))? {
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

fn check(status: i32) -> io::Result<()> {
    sys::EspError::convert(status).map_err(io::Error::other)
}
