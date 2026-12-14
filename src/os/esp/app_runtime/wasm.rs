mod ui;

pub(super) use ui::set_minute;

use std::{
    ffi::{CStr, c_void},
    ptr,
    sync::{
        Mutex,
        mpsc::{self, SyncSender},
    },
    thread,
};

use esp_idf_sys::{self as sys, wamr};
use mintley::os::{
    app_ui::{Page, Toast},
    apps::{Failure, MAX_MODULE_BYTES},
};

const POOL_BYTES: u32 = 384 * 1024;
const MAX_INSTANCES: usize = 2;
const GUEST_STACK_BYTES: u32 = 8 * 1024;
const WORKER_STACK_BYTES: usize = 12 * 1024;
const LINEAR_MEMORY_PAGES: u32 = 1;
const INSTRUCTION_LIMIT: i32 = 25_000;
const IMPORT_SECTION: u8 = 2;
const MEMORY_SECTION: u8 = 5;
const EXPORT_SECTION: u8 = 7;
const START_SECTION: u8 = 8;
const I32_TYPE: wamr::wasm_valkind_t = wamr::wasm_valkind_enum_WASM_I32 as _;

// WAMR and its raw handles live exclusively on one long-lived worker. The
// bounded queue contains owned commands, never guest pointers or service I/O.
type Command = Box<dyn FnOnce(&mut Option<Engine>) + Send>;
static RUNTIME: Mutex<Option<SyncSender<Command>>> = Mutex::new(None);
const COMMAND_CAPACITY: usize = 4;

fn with_engine<T: Send + 'static>(
    f: impl FnOnce(&mut Engine) -> Result<T, Failure> + Send + 'static,
) -> Result<T, Failure> {
    let sender = {
        let mut runtime = RUNTIME.lock().map_err(|_| Failure::Unavailable)?;
        if runtime.is_none() {
            let (send, receive) = mpsc::sync_channel::<Command>(COMMAND_CAPACITY);
            thread::Builder::new()
                .name("mintley-app".into())
                .stack_size(WORKER_STACK_BYTES)
                .spawn(move || {
                    let mut engine = None;
                    while let Ok(command) = receive.recv() {
                        command(&mut engine);
                    }
                })
                .map_err(|_| Failure::Memory)?;
            *runtime = Some(send);
        }
        runtime.as_ref().unwrap().clone()
    };
    let (reply, result) = mpsc::sync_channel(1);
    sender
        .send(Box::new(move |engine| {
            let outcome = if engine.is_none() {
                match Engine::start() {
                    Ok(started) => {
                        *engine = Some(started);
                        f(engine.as_mut().unwrap())
                    }
                    Err(error) => Err(error),
                }
            } else {
                f(engine.as_mut().unwrap())
            };
            let _ = reply.send(outcome);
        }))
        .map_err(|_| Failure::Unavailable)?;
    result.recv().map_err(|_| Failure::Unavailable)?
}

fn copy_image(image: &[u8]) -> Result<Vec<u8>, Failure> {
    let mut copy = Vec::new();
    copy.try_reserve_exact(image.len())
        .map_err(|_| Failure::Memory)?;
    copy.extend_from_slice(image);
    Ok(copy)
}

pub(crate) fn validate(image: &[u8]) -> Result<(), Failure> {
    preflight(image)?;
    let image = copy_image(image)?;
    with_engine(move |_| {
        let instance = Instance::load(&image)?;
        instance.entry().map(|_| ())
    })
}

pub(super) struct Output {
    pub(super) value: i32,
    pub(super) page: Option<Page>,
    pub(super) toast: Option<Toast>,
    pub(super) reads_time: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Handle(u32);

pub(super) enum Turn {
    Pending {
        request: mintley::api::request::Request,
        page: Option<Page>,
        toast: Option<Toast>,
    },
    Complete(Output),
}

pub(super) fn start(image: &[u8], foreground: bool) -> Result<(Handle, Turn), Failure> {
    start_entry(image, foreground, Entry::Main)
}

/// Start a fresh background service instance without invoking the launch entry.
pub(super) fn start_service(image: &[u8], service: u32) -> Result<(Handle, Turn), Failure> {
    start_entry(image, false, Entry::Service(service))
}

fn start_entry(image: &[u8], foreground: bool, entry: Entry) -> Result<(Handle, Turn), Failure> {
    preflight(image)?;
    let image = copy_image(image)?;
    with_engine(move |engine| {
        if engine.guests.len() >= MAX_INSTANCES {
            return Err(Failure::Capacity);
        }
        let instance = Instance::load(&image)?;
        let mut guest = Guest {
            instance,
            ui: ui::Ui::new(foreground),
            entry,
        };
        let turn = guest.turn()?;
        let handle = Handle(engine.next_id);
        engine.next_id = engine.next_id.wrapping_add(1).max(1);
        if matches!(turn, Turn::Pending { .. }) {
            engine.guests.push((handle, guest));
        }
        Ok((handle, turn))
    })
}

pub(super) fn resume(
    handle: Handle,
    response: mintley::api::request::Response,
) -> Result<Turn, Failure> {
    with_engine(move |engine| {
        let index = engine
            .guests
            .iter()
            .position(|(id, _)| *id == handle)
            .ok_or(Failure::Unavailable)?;
        let guest = &mut engine.guests[index].1;
        if guest.ui.request.as_ref().map(|request| request.id) != Some(response.id) {
            return Err(Failure::Invalid);
        }
        guest.ui.request = None;
        guest.ui.response = Some(response);
        let result = guest.turn();
        if !matches!(&result, Ok(Turn::Pending { .. })) {
            engine.guests.swap_remove(index);
        }
        result
    })
}

pub(super) fn cancel(handle: Handle) {
    let _ = with_engine(move |engine| {
        if let Some(index) = engine.guests.iter().position(|(id, _)| *id == handle) {
            engine.guests.swap_remove(index);
        }
        Ok(())
    });
}

// Legacy synchronous callers cannot keep a guest pending.
pub(super) fn run(image: &[u8], foreground: bool) -> Result<Output, Failure> {
    let (handle, turn) = start(image, foreground)?;
    match turn {
        Turn::Complete(output) => Ok(output),
        Turn::Pending { .. } => {
            cancel(handle);
            Err(Failure::Unavailable)
        }
    }
}

struct Guest {
    instance: Instance,
    ui: ui::Ui,
    entry: Entry,
}
#[derive(Clone, Copy)]
enum Entry {
    Main,
    Service(u32),
}
impl Guest {
    fn turn(&mut self) -> Result<Turn, Failure> {
        let entry = self.instance.find_entry(self.entry)?;
        let output = self.instance.call(entry, self.entry, &mut self.ui)?;
        if output.value == i32::MIN {
            let request = self.ui.request.clone().ok_or(Failure::Invalid)?;
            Ok(Turn::Pending {
                request,
                page: output.page,
                toast: output.toast,
            })
        } else {
            if self.ui.request.is_some() || self.ui.response.is_some() {
                return Err(Failure::Invalid);
            }
            Ok(Turn::Complete(output))
        }
    }
}

struct Engine {
    pool: *mut c_void,
    arena: wamr::mem_allocator_t,
    initialized: bool,
    symbols: Box<[wamr::NativeSymbol; 6]>,
    guests: Vec<(Handle, Guest)>,
    next_id: u32,
}

struct Instance {
    bytecode: *mut c_void,
    module: wamr::wasm_module_t,
    instance: wamr::wasm_module_inst_t,
}

impl Engine {
    fn start() -> Result<Self, Failure> {
        // These allocation calls transfer ownership of a buffer exactly the
        // size recorded in POOL_BYTES. Drop frees it after WAMR is torn down.
        let mut pool = unsafe {
            sys::heap_caps_malloc(
                POOL_BYTES as usize,
                sys::MALLOC_CAP_SPIRAM | sys::MALLOC_CAP_8BIT,
            )
        };
        if pool.is_null() {
            pool = unsafe { sys::heap_caps_malloc(POOL_BYTES as usize, sys::MALLOC_CAP_8BIT) };
        }
        if pool.is_null() {
            return Err(Failure::Unavailable);
        }

        let mut runtime = Self {
            pool,
            arena: ptr::null_mut(),
            initialized: false,
            symbols: ui::symbols(),
            guests: Vec::new(),
            next_id: 1,
        };
        // The arena borrows the pool until Runtime::drop.
        runtime.arena = unsafe { wamr::mem_allocator_create(runtime.pool, POOL_BYTES) };
        if runtime.arena.is_null() {
            return Err(Failure::Unavailable);
        }
        let mut options = wamr::RuntimeInitArgs {
            mem_alloc_type: wamr::mem_alloc_type_t_Alloc_With_Allocator,
            running_mode: wamr::RunningMode_Mode_Interp,
            native_module_name: c"mintley".as_ptr(),
            native_symbols: runtime.symbols.as_mut_ptr(),
            n_native_symbols: runtime.symbols.len() as u32,
            ..Default::default()
        };
        // The allocator variant is valid as zero-initialized C pointers. The
        // callbacks use the usage and user-data ABI selected by WAMR's CMake.
        let allocator = unsafe { &mut options.mem_alloc_option.allocator };
        allocator.malloc_func = allocate as *mut c_void;
        allocator.realloc_func = resize as *mut c_void;
        allocator.free_func = release as *mut c_void;
        allocator.user_data = runtime.arena;
        runtime.initialized = unsafe { wamr::wasm_runtime_full_init(&mut options) };
        if !runtime.initialized {
            return Err(Failure::Unavailable);
        }
        Ok(runtime)
    }
}

impl Instance {
    fn load(image: &[u8]) -> Result<Self, Failure> {
        let mut instance = Self {
            bytecode: ptr::null_mut(),
            module: ptr::null_mut(),
            instance: ptr::null_mut(),
        };
        instance.load_inner(image)?;
        Ok(instance)
    }

    fn load_inner(&mut self, image: &[u8]) -> Result<(), Failure> {
        // Preflight limited image length to MAX_MODULE_BYTES. The classic
        // interpreter mutates its own copy and borrows it until unload.
        let size = image.len() as u32;
        let mut error = [0; 128];
        unsafe {
            self.bytecode = wamr::wasm_runtime_malloc(size);
            if self.bytecode.is_null() {
                return Err(Failure::Memory);
            }
            ptr::copy_nonoverlapping(image.as_ptr(), self.bytecode.cast(), image.len());
            self.module = wamr::wasm_runtime_load(
                self.bytecode.cast(),
                size,
                error.as_mut_ptr(),
                error.len() as u32,
            );
        }
        if self.module.is_null() {
            return Err(Failure::Invalid);
        }
        let limits = wamr::InstantiationArgs {
            default_stack_size: GUEST_STACK_BYTES,
            host_managed_heap_size: 0,
            max_memory_pages: LINEAR_MEMORY_PAGES,
        };
        // Preflight restricts imports and rejects start sections and initializer
        // exports before instantiation so none can run outside the budget.
        self.instance = unsafe {
            wamr::wasm_runtime_instantiate_ex(
                self.module,
                &limits,
                error.as_mut_ptr(),
                error.len() as u32,
            )
        };
        if self.instance.is_null() {
            return Err(Failure::Invalid);
        }
        Ok(())
    }

    fn entry(&self) -> Result<wamr::wasm_function_inst_t, Failure> {
        self.find_entry(Entry::Main)
    }

    fn find_entry(&self, which: Entry) -> Result<wamr::wasm_function_inst_t, Failure> {
        // A loaded instance owns this function and all of its type metadata.
        unsafe {
            let (name, count) = match which {
                Entry::Main => (c"mintley_main", 0),
                Entry::Service(_) => (c"mintley_service", 1),
            };
            let entry = wamr::wasm_runtime_lookup_function(self.instance, name.as_ptr());
            if entry.is_null()
                || wamr::wasm_func_get_param_count(entry, self.instance) != count
                || wamr::wasm_func_get_result_count(entry, self.instance) != 1
            {
                return Err(Failure::Invalid);
            }
            let mut result_type = 0;
            wamr::wasm_func_get_result_types(entry, self.instance, &mut result_type);
            if result_type != I32_TYPE {
                return Err(Failure::Invalid);
            }
            if count == 1 {
                let mut parameter_type = 0;
                wamr::wasm_func_get_param_types(entry, self.instance, &mut parameter_type);
                if parameter_type != I32_TYPE {
                    return Err(Failure::Invalid);
                }
            }
            Ok(entry)
        }
    }

    fn call(
        &mut self,
        entry: wamr::wasm_function_inst_t,
        which: Entry,
        ui: &mut ui::Ui,
    ) -> Result<Output, Failure> {
        // The checked entry accepts zero arguments and writes one i32 result.
        unsafe {
            let exec_env = wamr::wasm_runtime_create_exec_env(self.instance, GUEST_STACK_BYTES);
            if exec_env.is_null() {
                return Err(Failure::Memory);
            }
            wamr::wasm_runtime_set_instruction_count_limit(exec_env, INSTRUCTION_LIMIT);
            let mut value = wamr::wasm_val_t {
                kind: I32_TYPE,
                ..Default::default()
            };
            wamr::wasm_runtime_set_custom_data(self.instance, ptr::from_mut(&mut *ui).cast());
            let mut parameter = wamr::wasm_val_t {
                kind: I32_TYPE,
                ..Default::default()
            };
            let (count, args) = match which {
                Entry::Main => (0, ptr::null_mut()),
                Entry::Service(id) => {
                    parameter.of.i32_ = id as i32;
                    (1, ptr::from_mut(&mut parameter))
                }
            };
            let succeeded =
                wamr::wasm_runtime_call_wasm_a(exec_env, entry, 1, &mut value, count, args);
            wamr::wasm_runtime_set_custom_data(self.instance, ptr::null_mut());
            wamr::wasm_runtime_destroy_exec_env(exec_env);
            if succeeded {
                return Ok(Output {
                    value: value.of.i32_,
                    page: ui.page.take(),
                    toast: ui.toast.take(),
                    reads_time: ui.reads_time,
                });
            }
            let exception = wamr::wasm_runtime_get_exception(self.instance);
            if exception.is_null() {
                return Err(Failure::Trap);
            }
            // WAMR owns the NUL-terminated exception until the instance drops.
            Err(match CStr::from_ptr(exception).to_bytes() {
                b"Exception: instruction limit exceeded" => Failure::Budget,
                b"Exception: out of bounds memory access" => Failure::Memory,
                _ => Failure::Trap,
            })
        }
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        unsafe {
            if !self.instance.is_null() {
                wamr::wasm_runtime_deinstantiate(self.instance);
            }
            if !self.module.is_null() {
                wamr::wasm_runtime_unload(self.module);
            }
            if !self.bytecode.is_null() {
                wamr::wasm_runtime_free(self.bytecode);
            }
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.guests.clear();
        unsafe {
            if self.initialized {
                wamr::wasm_runtime_destroy();
            }
            if !self.arena.is_null() {
                wamr::mem_allocator_destroy(self.arena);
            }
            sys::heap_caps_free(self.pool);
        }
    }
}

unsafe extern "C" fn allocate(
    usage: wamr::mem_alloc_usage_t,
    arena: *mut c_void,
    size: u32,
) -> *mut c_void {
    // WAMR passes back Runtime::start's arena pointer until runtime teardown.
    let buffer = unsafe { wamr::mem_allocator_malloc(arena, size) };
    if !buffer.is_null() && usage == wamr::mem_alloc_usage_t_Alloc_For_LinearMemory {
        unsafe { buffer.cast::<u8>().write_bytes(0, size as usize) };
    }
    buffer
}

unsafe extern "C" fn resize(
    usage: wamr::mem_alloc_usage_t,
    _reserved: bool,
    arena: *mut c_void,
    buffer: *mut c_void,
    size: u32,
) -> *mut c_void {
    if buffer.is_null() {
        unsafe { allocate(usage, arena, size) }
    } else if usage == wamr::mem_alloc_usage_t_Alloc_For_LinearMemory {
        // A one-page guest cannot grow after its initial allocation.
        ptr::null_mut()
    } else {
        unsafe { wamr::mem_allocator_realloc(arena, buffer, size) }
    }
}

unsafe extern "C" fn release(
    _usage: wamr::mem_alloc_usage_t,
    arena: *mut c_void,
    buffer: *mut c_void,
) {
    if !buffer.is_null() {
        unsafe { wamr::mem_allocator_free(arena, buffer) };
    }
}

fn take<'a>(input: &mut &'a [u8], count: usize) -> Result<&'a [u8], Failure> {
    let (value, remaining) = input.split_at_checked(count).ok_or(Failure::Invalid)?;
    *input = remaining;
    Ok(value)
}

fn unsigned_leb(input: &mut &[u8]) -> Result<u32, Failure> {
    let mut value = 0;
    for shift in (0..=28).step_by(7) {
        let byte = take(input, 1)?[0];
        if shift == 28 && byte > 0x0f {
            return Err(Failure::Invalid);
        }
        value |= u32::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Ok(value);
        }
    }
    Err(Failure::Invalid)
}

fn check_exports(mut section: &[u8]) -> Result<(), Failure> {
    let count = unsigned_leb(&mut section)?;
    for _ in 0..count {
        let len = unsigned_leb(&mut section)? as usize;
        let name = take(&mut section, len)?;
        let kind = take(&mut section, 1)?[0];
        unsigned_leb(&mut section)?;
        if name.contains(&0)
            || (kind == 0
                && matches!(
                    name,
                    b"__post_instantiate" | b"__wasm_call_ctors" | b"_initialize"
                ))
        {
            return Err(Failure::Invalid);
        }
    }
    if !section.is_empty() {
        return Err(Failure::Invalid);
    }
    Ok(())
}

fn check_imports(mut section: &[u8]) -> Result<(), Failure> {
    let count = unsigned_leb(&mut section)?;
    if count > 6 {
        return Err(Failure::Invalid);
    }
    let mut seen = 0;
    for _ in 0..count {
        let module_length = unsigned_leb(&mut section)? as usize;
        let module = take(&mut section, module_length)?;
        let name_length = unsigned_leb(&mut section)? as usize;
        let name = take(&mut section, name_length)?;
        let kind = take(&mut section, 1)?[0];
        let bit = match (module, name, kind) {
            (b"mintley", b"notify", 0) => 1,
            (b"mintley", b"show", 0) => 2,
            (b"mintley", b"local_minutes", 0) => 4,
            (b"mintley", b"request", 0) => 8,
            (b"mintley", b"poll_request", 0) => 16,
            (b"mintley", b"cancel_request", 0) => 32,
            _ => return Err(Failure::Invalid),
        };
        if seen & bit != 0 {
            return Err(Failure::Invalid);
        }
        seen |= bit;
        // WAMR checks the type against the registered host function signature.
        unsigned_leb(&mut section)?;
    }
    if !section.is_empty() {
        return Err(Failure::Invalid);
    }
    Ok(())
}

fn check_memory(mut section: &[u8]) -> Result<(), Failure> {
    match unsigned_leb(&mut section)? {
        0 if section.is_empty() => return Ok(()),
        1 => (),
        _ => return Err(Failure::Invalid),
    }
    let flags = unsigned_leb(&mut section)?;
    let minimum = unsigned_leb(&mut section)?;
    let maximum = match flags {
        0 => LINEAR_MEMORY_PAGES,
        1 => unsigned_leb(&mut section)?,
        _ => return Err(Failure::Invalid),
    };
    if !section.is_empty() || (flags == 1 && maximum < minimum) {
        return Err(Failure::Invalid);
    }
    if minimum > LINEAR_MEMORY_PAGES || maximum > LINEAR_MEMORY_PAGES {
        return Err(Failure::Memory);
    }
    Ok(())
}

fn preflight(image: &[u8]) -> Result<(), Failure> {
    if image.len() > MAX_MODULE_BYTES {
        return Err(Failure::Invalid);
    }
    let mut input = image
        .strip_prefix(b"\0asm\x01\0\0\0")
        .ok_or(Failure::Invalid)?;
    while !input.is_empty() {
        let kind = take(&mut input, 1)?[0];
        let size = unsigned_leb(&mut input)? as usize;
        let section = take(&mut input, size)?;
        match kind {
            START_SECTION => return Err(Failure::Invalid),
            IMPORT_SECTION => check_imports(section)?,
            EXPORT_SECTION => check_exports(section)?,
            MEMORY_SECTION => check_memory(section)?,
            _ => (),
        }
    }
    Ok(())
}
