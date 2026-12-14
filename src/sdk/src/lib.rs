#![no_std]

//! Build Mintley apps for `wasm32-unknown-unknown`. Mintley owns the display.

pub use abi::{MAX_BODY_BYTES, MAX_TITLE_BYTES, MAX_TOAST_BYTES, SubmitError};

/// Render a 32-byte app identifier as 64 lowercase hexadecimal characters.
pub fn format_identifier<'a>(id: &[u8], output: &'a mut [u8; 64]) -> Option<&'a str> {
    if id.len() != 32 {
        return None;
    }
    const HEX: &[u8; 16] = b"0123456789abcdef";
    for (index, &byte) in id.iter().enumerate() {
        output[index * 2] = HEX[usize::from(byte >> 4)];
        output[index * 2 + 1] = HEX[usize::from(byte & 15)];
    }
    core::str::from_utf8(output).ok()
}
pub use mintley_api::abi;

#[cfg(target_arch = "wasm32")]
#[link(wasm_import_module = "mintley")]
unsafe extern "C" {
    fn show(title: *const u8, title_len: u32, body: *const u8, body_len: u32) -> i32;
    fn notify(message: *const u8, len: u32) -> i32;
    fn local_minutes() -> i32;
}

/// Read minutes since local midnight. A foreground page that reads this value
/// is refreshed at the next minute while the device is awake.
pub fn local_time() -> Option<u16> {
    #[cfg(target_arch = "wasm32")]
    {
        let minute = unsafe { local_minutes() };
        (0..1440).contains(&minute).then_some(minute as u16)
    }
    #[cfg(not(target_arch = "wasm32"))]
    None
}

/// Submit a text page. Mintley places the page and its system navigation.
pub fn show_page(title: &str, body: &str) -> Result<(), SubmitError> {
    if title.trim().is_empty() || title.len() > MAX_TITLE_BYTES || body.len() > MAX_BODY_BYTES {
        return Err(SubmitError::InvalidContent);
    }
    #[cfg(target_arch = "wasm32")]
    {
        // The host borrows the slices for this call and validates both ranges.
        SubmitError::from_status(unsafe {
            show(
                title.as_ptr(),
                title.len() as u32,
                body.as_ptr(),
                body.len() as u32,
            )
        })
    }
    #[cfg(not(target_arch = "wasm32"))]
    Err(SubmitError::Unsupported)
}

/// Ask Mintley to show one short toast when this app completes.
pub fn toast(message: &str) -> Result<(), SubmitError> {
    if message.trim().is_empty() || message.len() > MAX_TOAST_BYTES {
        return Err(SubmitError::InvalidContent);
    }
    #[cfg(target_arch = "wasm32")]
    {
        SubmitError::from_status(unsafe { notify(message.as_ptr(), message.len() as u32) })
    }
    #[cfg(not(target_arch = "wasm32"))]
    Err(SubmitError::Unsupported)
}

use core::{
    future::Future,
    pin::Pin,
    task::{Context, Poll},
};
pub use mintley_api::{
    Permission,
    request::{MAX_PAYLOAD_BYTES, Response, Status},
};

/// The reserved entry-point result indicating that the app is waiting.
pub const PENDING: i32 = i32::MIN;

#[cfg(target_arch = "wasm32")]
#[link(wasm_import_module = "mintley")]
unsafe extern "C" {
    fn request(operation: i32, data: *const u8, len: u32) -> i32;
    fn poll_request(id: u32, data: *mut u8, capacity: u32) -> i32;
    fn cancel_request(id: u32);
}

/// An outstanding request. IDs are unique within a running instance.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RequestId(u32);

/// Submit one bounded service request. The host copies `payload` immediately.
pub fn submit(operation: Permission, payload: &[u8]) -> Result<RequestId, Status> {
    if payload.len() > MAX_PAYLOAD_BYTES {
        return Err(Status::Invalid);
    }
    #[cfg(target_arch = "wasm32")]
    {
        let result = unsafe { request(operation as i32, payload.as_ptr(), payload.len() as u32) };
        if result > 0 {
            Ok(RequestId(result as u32))
        } else {
            Err(Status::from_code(result)
                .filter(|s| *s != Status::Success)
                .unwrap_or(Status::Failed))
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = (operation, payload);
        Err(Status::Unsupported)
    }
}

/// Poll an ID once per host turn. `None` means the request is still pending.
/// A completed request is consumed; do not poll it again.
pub fn poll(id: RequestId) -> Option<Response> {
    #[cfg(target_arch = "wasm32")]
    {
        let mut bytes = [0; MAX_PAYLOAD_BYTES];
        let code = unsafe { poll_request(id.0, bytes.as_mut_ptr(), bytes.len() as u32) };
        if code == 0 {
            return None;
        }
        let (status, len) = if code > 0 {
            let len = (code - 1) as usize;
            if len > bytes.len() {
                (Status::Failed, 0)
            } else {
                (Status::Success, len)
            }
        } else {
            (Status::from_code(code).unwrap_or(Status::Failed), 0)
        };
        Response::new(id.0, status, &bytes[..len])
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        Response::new(id.0, Status::Unsupported, &[])
    }
}

/// Cancel a pending request and release its host-side slot.
pub fn cancel(id: RequestId) {
    #[cfg(target_arch = "wasm32")]
    unsafe {
        cancel_request(id.0)
    }
    #[cfg(not(target_arch = "wasm32"))]
    let _ = id;
}

/// A request future; dropping it cancels any in-flight request.
pub struct RequestFuture<'a> {
    operation: Permission,
    payload: &'a [u8],
    id: Option<RequestId>,
    done: bool,
}

impl Future for RequestFuture<'_> {
    type Output = Result<Response, Status>;
    fn poll(mut self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<Self::Output> {
        if self.done {
            return Poll::Ready(Err(Status::Invalid));
        }
        let id = match self.id {
            Some(id) => id,
            None => match submit(self.operation, self.payload) {
                Ok(id) => {
                    self.id = Some(id);
                    id
                }
                Err(error) => {
                    self.done = true;
                    return Poll::Ready(Err(error));
                }
            },
        };
        match poll(id) {
            None => Poll::Pending,
            Some(response) => {
                self.id = None;
                self.done = true;
                if response.status == Status::Success {
                    Poll::Ready(Ok(response))
                } else {
                    Poll::Ready(Err(response.status))
                }
            }
        }
    }
}
impl Drop for RequestFuture<'_> {
    fn drop(&mut self) {
        if let Some(id) = self.id.take() {
            cancel(id);
        }
    }
}

/// Create a future for a permissioned operation. Payload semantics belong to the service.
pub fn request_async(operation: Permission, payload: &[u8]) -> RequestFuture<'_> {
    RequestFuture {
        operation,
        payload,
        id: None,
        done: false,
    }
}

macro_rules! operations {
    ($($name:ident => $permission:ident),* $(,)?) => {$ (
        pub fn $name(payload: &[u8]) -> RequestFuture<'_> {
            request_async(Permission::$permission, payload)
        }
    )*};
}
operations! {
    internet => Internet,
    local_network => LocalNetwork,
    notifications => Notifications,
    shared_storage => SharedStorage,
    bluetooth => Bluetooth,
    device_information => DeviceInformation,
    background_execution => BackgroundExecution,
    prevent_sleep => PreventSleep,
}

// One pinned future belongs to one Wasm instance. Mintley calls its exported
// entry serially; no host pointer into this storage survives a call.
#[repr(C, align(16))]
struct FutureStorage([u8; 2048]);
static mut FUTURE_STORAGE: FutureStorage = FutureStorage([0; 2048]);
static mut FUTURE_INITIALIZED: bool = false;

/// Poll an app future once. Use [`async_main!`] to export the entry point.
/// The future must fit in 2048 bytes and be aligned to at most 16 bytes.
///
/// # Safety
/// Calls for an instance must be serialized, and all calls while a future is
/// pending must use the same future type. The caller must not re-enter this
/// function while that future is being polled.
#[doc(hidden)]
pub unsafe fn run_async<F: Future<Output = i32>>(make: impl FnOnce() -> F) -> i32 {
    if core::mem::size_of::<F>() > 2048 || core::mem::align_of::<F>() > 16 {
        return 1;
    }
    // The host serializes calls into an instance. The future stays pinned until
    // completion and its storage is private to this Wasm instance.
    unsafe {
        let ptr = core::ptr::addr_of_mut!(FUTURE_STORAGE).cast::<F>();
        if !FUTURE_INITIALIZED {
            ptr.write(make());
            FUTURE_INITIALIZED = true;
        }
        let mut cx = Context::from_waker(core::task::Waker::noop());
        match Pin::new_unchecked(&mut *ptr).poll(&mut cx) {
            Poll::Pending => PENDING,
            Poll::Ready(value) => {
                core::ptr::drop_in_place(ptr);
                FUTURE_INITIALIZED = false;
                value
            }
        }
    }
}

/// Export an async function `async fn app() -> i32` as `mintley_main`.
#[macro_export]
macro_rules! async_main {
    ($app:path) => {
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn mintley_main() -> i32 {
            unsafe { $crate::run_async($app) }
        }
    };
}
