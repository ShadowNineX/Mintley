use std::{
    ffi::c_void,
    slice,
    sync::atomic::{AtomicI32, Ordering},
};

use esp_idf_sys::wamr;
use mintley::os::app_ui::{
    MAX_BODY_BYTES, MAX_TITLE_BYTES, MAX_TOAST_BYTES, Page, SubmitError, Toast,
};

pub(super) struct Ui {
    foreground: bool,
    pub(super) page: Option<Page>,
    pub(super) toast: Option<Toast>,
    pub(super) reads_time: bool,
}

impl Ui {
    pub(super) fn new(foreground: bool) -> Self {
        Self {
            foreground,
            page: None,
            toast: None,
            reads_time: false,
        }
    }
}

static LOCAL_MINUTE: AtomicI32 = AtomicI32::new(-1);

pub(in crate::os::app_runtime) fn set_minute(minute: u16) {
    LOCAL_MINUTE.store(i32::from(minute), Ordering::Relaxed);
}

pub(super) fn symbols() -> Box<[wamr::NativeSymbol; 3]> {
    Box::new([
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
