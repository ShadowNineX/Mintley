//! ESP-AT owns the outbound TCP socket, and HTTPS still uses TLS on the S3.
//! A one-client, loopback-only relay lets esp_http_client keep its existing
//! trust bundle, hostname validation, HTTP parser and response limits.

use std::{
    ffi::CString,
    io::{self, Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::SeqCst},
        mpsc,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use mintley::drivers::modem::{Destination, Error, Link};

use super::{RADIO, uart::Uart};

pub(crate) struct Tunnel {
    pub url: String,
    pub server_name: Option<CString>,
    pub host_header: CString,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl Tunnel {
    pub fn open(url: &str, local_http: bool) -> io::Result<Self> {
        let dest = Destination::parse(url, local_http)
            .ok_or_else(|| io::Error::other("invalid C5 HTTP destination"))?;
        let server_name = dest
            .tls_server_name()
            .map(CString::new)
            .transpose()
            .map_err(io::Error::other)?;
        let host_header = CString::new(dest.authority).map_err(io::Error::other)?;
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        listener.set_nonblocking(true)?;
        let url = dest.loopback_url(listener.local_addr()?.port());
        let remote = dest.origin();
        let stop = Arc::new(AtomicBool::new(false));
        let cancelled = stop.clone();
        let (ready, result) = mpsc::sync_channel(1);
        let worker = thread::Builder::new()
            .stack_size(12 * 1024)
            .spawn(move || {
                let Some(dest) = Destination::parse(&remote, local_http) else {
                    return;
                };
                let Ok(mut radio) = RADIO.try_lock() else {
                    return;
                };
                let Some(link) = radio.link.as_mut().filter(|link| link.online) else {
                    return;
                };
                let status = link.tcp_connect(&dest).and_then(|_| {
                    if ready.send(()).is_err() {
                        return Ok(());
                    }
                    relay(listener, link, &cancelled)
                });
                // A timeout or corrupt length may leave the port in binary mode.
                // Power down instead of parsing residual bytes as AT responses.
                if matches!(status, Err(Error::Timeout | Error::Io | Error::Framing))
                    || !link.online
                    || (!link.closed && link.simple(b"AT+CIPCLOSE").is_err())
                {
                    radio.lost();
                }
            })?;
        let tunnel = Self {
            url,
            server_name,
            host_header,
            stop,
            worker: Some(worker),
        };
        result
            .recv()
            .map_err(|_| io::Error::other("C5 TCP unavailable"))?;
        Ok(tunnel)
    }
}

impl Drop for Tunnel {
    fn drop(&mut self) {
        self.stop.store(true, SeqCst);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn relay(listener: TcpListener, link: &mut Link<Uart>, stop: &AtomicBool) -> Result<(), Error> {
    let deadline = Instant::now() + Duration::from_secs(8);
    while !stop.load(SeqCst) && !crate::drivers::wifi::leaving_c5() && Instant::now() < deadline {
        match listener.accept() {
            Ok((socket, peer)) if peer.ip().is_loopback() => {
                drop(listener);
                return transfer(socket, link, stop);
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(10))
            }
            _ => break,
        }
    }
    Ok(())
}

fn transfer(mut socket: TcpStream, link: &mut Link<Uart>, stop: &AtomicBool) -> Result<(), Error> {
    if socket.set_nonblocking(true).is_err() {
        return Ok(());
    }
    let _ = socket.set_nodelay(true);
    let deadline = Instant::now() + Duration::from_secs(40);
    let mut buffer = [0; 2048];
    let mut pending = &buffer[..0];
    while !stop.load(SeqCst)
        && !crate::drivers::wifi::leaving_c5()
        && Instant::now() < deadline
        && link.online
    {
        if !pending.is_empty() {
            match socket.write(pending) {
                Ok(0) => break,
                Ok(n) => pending = &pending[n..],
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(10))
                }
                Err(_) => break,
            }
            continue;
        }
        match socket.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => link.send(&buffer[..n])?,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => (),
            Err(_) => break,
        }
        let count = link.receive(&mut buffer)?;
        if count == 0 {
            if link.closed {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        pending = &buffer[..count];
    }
    Ok(())
}
