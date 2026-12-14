use std::{
    ffi::c_void,
    slice,
    sync::atomic::{AtomicI32, Ordering},
};

use esp_idf_sys::wamr;
use mintley::api::{
    Permission,
    request::{MAX_PAYLOAD_BYTES, Request, Response, Status},
};
use mintley::os::app_ui::{
    MAX_BODY_BYTES, MAX_TITLE_BYTES, MAX_TOAST_BYTES, Page, SubmitError, Toast,
};

pub(super) struct Ui {
    foreground: bool,
    pub(super) page: Option<Page>,
    pub(super) toast: Option<Toast>,
    pub(super) reads_time: bool,
    pub(super) request: Option<Request>,
    pub(super) response: Option<Response>,
    next_id: u32,
}

impl Ui {
    pub(super) fn new(foreground: bool) -> Self {
        Self {
            foreground,
            page: None,
            toast: None,
            reads_time: false,
            request: None,
            response: None,
            next_id: 1,
        }
    }
}

static LOCAL_MINUTE: AtomicI32 = AtomicI32::new(-1);

pub(in crate::os::app_runtime) fn set_minute(minute: u16) {
    LOCAL_MINUTE.store(i32::from(minute), Ordering::Relaxed);
}

pub(super) fn symbols() -> Box<[wamr::NativeSymbol; 6]> {
    Box::new([
        wamr::NativeSymbol {
            symbol: c"request".as_ptr(),
            func_ptr: request as *mut c_void,
            signature: c"(iii)i".as_ptr(),
            attachment: std::ptr::null_mut(),
        },
        wamr::NativeSymbol {
            symbol: c"poll_request".as_ptr(),
            func_ptr: poll_request as *mut c_void,
            signature: c"(iii)i".as_ptr(),
            attachment: std::ptr::null_mut(),
        },
        wamr::NativeSymbol {
            symbol: c"cancel_request".as_ptr(),
            func_ptr: cancel_request as *mut c_void,
            signature: c"(i)".as_ptr(),
            attachment: std::ptr::null_mut(),
        },
        wamr::NativeSymbol {
            symbol: c"notify".as_ptr(),
            func_ptr: notify as *mut c_void,
            signature: c"(ii)i".as_ptr(),
            attachment: std::ptr::null_mut(),
        },
        wamr::NativeSymbol {
            symbol: c"show".as_ptr(),
            func_ptr: show as *mut c_void,
            signature: c"(iiii)i".as_ptr(),
            attachment: std::ptr::null_mut(),
        },
        wamr::NativeSymbol {
            symbol: c"local_minutes".as_ptr(),
            func_ptr: local_minutes as *mut c_void,
            signature: c"()i".as_ptr(),
            attachment: std::ptr::null_mut(),
        },
    ])
}

unsafe extern "C" fn local_minutes(env: wamr::wasm_exec_env_t) -> i32 {
    let instance = unsafe { wamr::wasm_runtime_get_module_inst(env) };
    if let Some(ui) = unsafe {
        wamr::wasm_runtime_get_custom_data(instance)
            .cast::<Ui>()
            .as_mut()
    } {
        ui.reads_time = true;
    }
    LOCAL_MINUTE.load(Ordering::Relaxed)
}

unsafe extern "C" fn notify(env: wamr::wasm_exec_env_t, offset: u32, length: u32) -> i32 {
    let instance = unsafe { wamr::wasm_runtime_get_module_inst(env) };
    let Some(ui) = (unsafe {
        wamr::wasm_runtime_get_custom_data(instance)
            .cast::<Ui>()
            .as_mut()
    }) else {
        return SubmitError::InvalidContent as i32;
    };
    if ui.toast.is_some() {
        return SubmitError::AlreadySubmitted as i32;
    }
    let mut buffer = [0; MAX_TOAST_BYTES];
    let toast = guest_text(instance, offset, length, &mut buffer).and_then(Toast::new);
    let Some(toast) = toast else {
        return SubmitError::InvalidContent as i32;
    };
    ui.toast = Some(toast);
    0
}

unsafe extern "C" fn show(
    env: wamr::wasm_exec_env_t,
    title_offset: u32,
    title_len: u32,
    body_offset: u32,
    body_len: u32,
) -> i32 {
    let instance = unsafe { wamr::wasm_runtime_get_module_inst(env) };
    let Some(ui) = (unsafe {
        wamr::wasm_runtime_get_custom_data(instance)
            .cast::<Ui>()
            .as_mut()
    }) else {
        return SubmitError::InvalidContent as i32;
    };
    if !ui.foreground {
        return SubmitError::NotForeground as i32;
    }
    if ui.page.is_some() {
        return SubmitError::AlreadySubmitted as i32;
    }
    let (mut title, mut body) = ([0; MAX_TITLE_BYTES], [0; MAX_BODY_BYTES]);
    let page = (|| {
        Page::new(
            guest_text(instance, title_offset, title_len, &mut title)?,
            guest_text(instance, body_offset, body_len, &mut body)?,
        )
    })();
    let Some(page) = page else {
        return SubmitError::InvalidContent as i32;
    };
    ui.page = Some(page);
    0
}

fn guest_text(
    instance: wamr::wasm_module_inst_t,
    offset: u32,
    length: u32,
    buffer: &mut [u8],
) -> Option<&str> {
    let bytes = buffer.get_mut(..length as usize)?;
    if bytes.is_empty() {
        return Some("");
    }
    // The calling guest is suspended until this host call returns.
    unsafe {
        if !wamr::wasm_runtime_validate_app_addr(instance, u64::from(offset), u64::from(length)) {
            return None;
        }
        let pointer = wamr::wasm_runtime_addr_app_to_native(instance, u64::from(offset));
        if pointer.is_null() {
            return None;
        }
        bytes.copy_from_slice(slice::from_raw_parts(pointer.cast::<u8>(), bytes.len()));
    }
    std::str::from_utf8(bytes).ok()
}

unsafe extern "C" fn request(
    env: wamr::wasm_exec_env_t,
    operation: i32,
    offset: u32,
    length: u32,
) -> i32 {
    let instance = unsafe { wamr::wasm_runtime_get_module_inst(env) };
    let Some(ui) = (unsafe {
        wamr::wasm_runtime_get_custom_data(instance)
            .cast::<Ui>()
            .as_mut()
    }) else {
        return Status::Failed as i32;
    };
    if ui.request.is_some() || ui.response.is_some() {
        return Status::Capacity as i32;
    }
    let operation = match operation {
        0 => Permission::Internet,
        1 => Permission::LocalNetwork,
        2 => Permission::Notifications,
        3 => Permission::SharedStorage,
        4 => Permission::Bluetooth,
        5 => Permission::DeviceInformation,
        6 => Permission::BackgroundExecution,
        7 => Permission::PreventSleep,
        _ => return Status::Invalid as i32,
    };
    if length as usize > MAX_PAYLOAD_BYTES {
        return Status::Invalid as i32;
    }
    let mut bytes = [0; MAX_PAYLOAD_BYTES];
    if length > 0 {
        unsafe {
            if !wamr::wasm_runtime_validate_app_addr(instance, u64::from(offset), u64::from(length))
            {
                return Status::Invalid as i32;
            }
            let ptr = wamr::wasm_runtime_addr_app_to_native(instance, u64::from(offset));
            if ptr.is_null() {
                return Status::Invalid as i32;
            }
            bytes[..length as usize]
                .copy_from_slice(slice::from_raw_parts(ptr.cast::<u8>(), length as usize));
        }
    }
    let id = ui.next_id;
    ui.next_id = if id == i32::MAX as u32 { 1 } else { id + 1 };
    ui.request = Request::new(id, operation, &bytes[..length as usize]);
    id as i32
}

unsafe extern "C" fn poll_request(
    env: wamr::wasm_exec_env_t,
    id: u32,
    offset: u32,
    capacity: u32,
) -> i32 {
    let instance = unsafe { wamr::wasm_runtime_get_module_inst(env) };
    let Some(ui) = (unsafe {
        wamr::wasm_runtime_get_custom_data(instance)
            .cast::<Ui>()
            .as_mut()
    }) else {
        return Status::Failed as i32;
    };
    if ui.request.as_ref().is_some_and(|request| request.id == id) {
        return 0;
    }
    let Some(response) = ui.response.as_ref().filter(|response| response.id == id) else {
        return Status::Invalid as i32;
    };
    if response.status != Status::Success {
        let status = response.status as i32;
        ui.response = None;
        return status;
    }
    let data = response.payload();
    if data.len() > capacity as usize {
        return Status::Invalid as i32;
    }
    if !data.is_empty() {
        unsafe {
            if !wamr::wasm_runtime_validate_app_addr(instance, u64::from(offset), data.len() as u64)
            {
                return Status::Invalid as i32;
            }
            let ptr = wamr::wasm_runtime_addr_app_to_native(instance, u64::from(offset));
            if ptr.is_null() {
                return Status::Invalid as i32;
            }
            ptr.cast::<u8>()
                .copy_from_nonoverlapping(data.as_ptr(), data.len());
        }
    }
    let result = data.len() as i32 + 1;
    ui.response = None;
    result
}

unsafe extern "C" fn cancel_request(env: wamr::wasm_exec_env_t, id: u32) {
    let instance = unsafe { wamr::wasm_runtime_get_module_inst(env) };
    if let Some(ui) = unsafe {
        wamr::wasm_runtime_get_custom_data(instance)
            .cast::<Ui>()
            .as_mut()
    } {
        if ui.request.as_ref().is_some_and(|request| request.id == id) {
            ui.request = None;
        }
        if ui
            .response
            .as_ref()
            .is_some_and(|response| response.id == id)
        {
            ui.response = None;
        }
    }
}
