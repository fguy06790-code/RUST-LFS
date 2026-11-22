//! Minimal Win32 API compatibility layer (kernel32.dll, msvcrt.dll)
//! plus dynamic plugin loader for the optional graphical package (`libpeloader_gui.so`).

use std::collections::HashMap;
use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int, c_void};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::sys;

static TRACE: AtomicBool = AtomicBool::new(false);
static HEADLESS: AtomicBool = AtomicBool::new(false);
static LAST_ERROR: AtomicU32 = AtomicU32::new(0);
static IMAGE_BASE: AtomicUsize = AtomicUsize::new(0);

static START_TIME: OnceLock<Instant> = OnceLock::new();
static CMD_LINE: OnceLock<CString> = OnceLock::new();
static VALLOC_MAP: OnceLock<Mutex<HashMap<usize, usize>>> = OnceLock::new();
static GUI_PLUGIN: OnceLock<Option<GuiPlugin>> = OnceLock::new();

type GuiResolveFn = extern "C" fn(*const c_char, *const c_char) -> usize;
type GuiSetTraceFn = extern "C" fn(c_int);

#[derive(Clone, Copy)]
struct GuiPlugin {
    resolve: GuiResolveFn,
}

pub fn set_trace(enabled: bool) {
    TRACE.store(enabled, Ordering::Relaxed);
}

pub fn set_headless(enabled: bool) {
    HEADLESS.store(enabled, Ordering::Relaxed);
}

pub fn set_image_base(base: usize) {
    IMAGE_BASE.store(base, Ordering::Relaxed);
}

pub fn set_command_line(cmdline: String) {
    let sanitized = cmdline.replace('\0', " ");
    if let Ok(cstr) = CString::new(sanitized) {
        let _ = CMD_LINE.set(cstr);
    }
    let _ = START_TIME.set(Instant::now());
}

fn trace_enabled() -> bool {
    TRACE.load(Ordering::Relaxed)
}

fn elapsed() -> Duration {
    START_TIME.get_or_init(Instant::now).elapsed()
}

fn valloc_map() -> &'static Mutex<HashMap<usize, usize>> {
    VALLOC_MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

unsafe fn read_cstr(ptr: *const c_char) -> String {
    if ptr.is_null() {
        return String::new();
    }
    CStr::from_ptr(ptr).to_string_lossy().into_owned()
}

fn load_gui_plugin() -> Option<GuiPlugin> {
    *GUI_PLUGIN.get_or_init(|| {
        let mut candidates: Vec<String> = Vec::new();
        if let Ok(custom) = std::env::var("PELOADER_GUI_LIB") {
            if !custom.is_empty() {
                candidates.push(custom);
            }
        }
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                candidates.push(dir.join("libpeloader_gui.so").to_string_lossy().into_owned());
                candidates.push(
                    dir.join("../lib/peloader/libpeloader_gui.so")
                        .to_string_lossy()
                        .into_owned(),
                );
            }
        }
        candidates.push("/usr/lib/peloader/libpeloader_gui.so".to_string());
        candidates.push("/usr/local/lib/peloader/libpeloader_gui.so".to_string());
        candidates.push("./libpeloader_gui.so".to_string());

        for path in candidates {
            let cpath = match CString::new(path.as_str()) {
                Ok(c) => c,
                Err(_) => continue,
            };
            unsafe {
                let handle = sys::dlopen(cpath.as_ptr(), sys::RTLD_NOW | sys::RTLD_LOCAL);
                if handle.is_null() {
                    continue;
                }
                let sym_name = CString::new("peloader_gui_resolve").unwrap();
                let sym = sys::dlsym(handle, sym_name.as_ptr());
                if sym.is_null() {
                    continue;
                }
                let resolve: GuiResolveFn = core::mem::transmute(sym);

                let trace_sym_name = CString::new("peloader_gui_set_trace").unwrap();
                let trace_sym = sys::dlsym(handle, trace_sym_name.as_ptr());
                if !trace_sym.is_null() {
                    let set_gui_trace: GuiSetTraceFn = core::mem::transmute(trace_sym);
                    set_gui_trace(if trace_enabled() { 1 } else { 0 });
                }

                if trace_enabled() {
                    eprintln!("[peloader] loaded graphical plugin: {}", path);
                }
                return Some(GuiPlugin { resolve });
            }
        }
        None
    })
}

pub fn has_gui_plugin() -> bool {
    load_gui_plugin().is_some()
}

pub fn resolve_builtin(dll_name: &str, func_name: &str) -> Option<Result<usize, String>> {
    let dll = dll_name.to_ascii_lowercase();
    let dll_stem = dll.strip_suffix(".dll").unwrap_or(&dll);

    match dll_stem {
        "kernel32" | "kernelbase" => Some(resolve_kernel32(func_name)),
        "ntdll" => Some(resolve_ntdll(func_name)),
        "msvcrt" | "ucrtbase" | "api-ms-win-crt-stdio-l1-1-0" | "api-ms-win-crt-heap-l1-1-0"
        | "api-ms-win-crt-string-l1-1-0" | "api-ms-win-crt-runtime-l1-1-0" => {
            Some(resolve_msvcrt(func_name))
        }
        "user32" | "gdi32" => Some(resolve_gui_dll(dll_stem, func_name)),
        _ => None,
    }
}

fn resolve_ntdll(func: &str) -> Result<usize, String> {
    let addr = match func {
        "RtlZeroMemory" => nt_rtl_zero_memory as *const () as usize,
        "RtlCopyMemory" => crt_memcpy as *const () as usize,
        "RtlMoveMemory" => nt_rtl_move_memory as *const () as usize,
        "RtlFillMemory" => nt_rtl_fill_memory as *const () as usize,
        "RtlAllocateHeap" => k32_heap_alloc as *const () as usize,
        "RtlFreeHeap" => k32_heap_free as *const () as usize,
        "RtlGetLastWin32Error" => k32_get_last_error as *const () as usize,
        "RtlSetLastWin32Error" => k32_set_last_error as *const () as usize,
        "NtTerminateProcess" => nt_terminate_process as *const () as usize,
        "NtDelayExecution" => nt_delay_execution as *const () as usize,
        "NtQueryPerformanceCounter" => nt_query_performance_counter as *const () as usize,
        "NtClose" => nt_close as *const () as usize,
        "DbgPrint" => nt_dbg_print as *const () as usize,
        _ => return Err(format!("unimplemented ntdll.dll function: {}", func)),
    };
    Ok(addr)
}

fn resolve_kernel32(func: &str) -> Result<usize, String> {
    let addr = match func {
        "GetStdHandle" => k32_get_std_handle as *const () as usize,
        "WriteFile" => k32_write_file as *const () as usize,
        "WriteConsoleA" => k32_write_console_a as *const () as usize,
        "ReadFile" => k32_read_file as *const () as usize,
        "ExitProcess" => k32_exit_process as *const () as usize,
        "GetLastError" => k32_get_last_error as *const () as usize,
        "SetLastError" => k32_set_last_error as *const () as usize,
        "GetProcessHeap" => k32_get_process_heap as *const () as usize,
        "HeapAlloc" => k32_heap_alloc as *const () as usize,
        "HeapFree" => k32_heap_free as *const () as usize,
        "VirtualAlloc" => k32_virtual_alloc as *const () as usize,
        "VirtualFree" => k32_virtual_free as *const () as usize,
        "Sleep" => k32_sleep as *const () as usize,
        "GetTickCount" => k32_get_tick_count as *const () as usize,
        "GetTickCount64" => k32_get_tick_count64 as *const () as usize,
        "QueryPerformanceCounter" => k32_query_performance_counter as *const () as usize,
        "QueryPerformanceFrequency" => k32_query_performance_frequency as *const () as usize,
        "GetCommandLineA" => k32_get_command_line_a as *const () as usize,
        "GetModuleHandleA" => k32_get_module_handle_a as *const () as usize,
        "LoadLibraryA" => k32_load_library_a as *const () as usize,
        "GetProcAddress" => k32_get_proc_address as *const () as usize,
        "FreeLibrary" => k32_free_library as *const () as usize,
        "lstrlenA" => k32_lstrlen_a as *const () as usize,
        _ => return Err(format!("unimplemented kernel32.dll function: {}", func)),
    };
    Ok(addr)
}

fn resolve_msvcrt(func: &str) -> Result<usize, String> {
    let addr = match func {
        "puts" => crt_puts as *const () as usize,
        "putchar" => crt_putchar as *const () as usize,
        "exit" | "_exit" => crt_exit as *const () as usize,
        "malloc" => crt_malloc as *const () as usize,
        "calloc" => crt_calloc as *const () as usize,
        "free" => crt_free as *const () as usize,
        "strlen" => crt_strlen as *const () as usize,
        "memcpy" => crt_memcpy as *const () as usize,
        "memset" => crt_memset as *const () as usize,
        _ => return Err(format!("unimplemented msvcrt.dll function: {}", func)),
    };
    Ok(addr)
}

fn resolve_gui_dll(dll_stem: &str, func: &str) -> Result<usize, String> {
    if !HEADLESS.load(Ordering::Relaxed) {
        if let Some(plugin) = load_gui_plugin() {
            let c_dll = CString::new(dll_stem).map_err(|_| "invalid dll name")?;
            let c_func = CString::new(func).map_err(|_| "invalid func name")?;
            let addr = (plugin.resolve)(c_dll.as_ptr(), c_func.as_ptr());
            if addr != 0 {
                return Ok(addr);
            }
            return Err(format!(
                "unimplemented {}.dll function in peloader-gui: {}",
                dll_stem, func
            ));
        }
    }

    if HEADLESS.load(Ordering::Relaxed) && dll_stem == "user32" && func == "MessageBoxA" {
        return Ok(headless_message_box_a as *const () as usize);
    }

    Err(format!(
        "PE imports {}.dll!{}, which requires the graphical BLFS add-on package `peloader-gui` \
         (install /usr/lib/peloader/libpeloader_gui.so or pass --headless for text-only MessageBoxA)",
        dll_stem, func
    ))
}

// ---------------------------------------------------------------------------
// kernel32.dll implementations (Windows x64 ABI: extern "win64")
// ---------------------------------------------------------------------------

const STD_INPUT_HANDLE: u32 = (-10i32) as u32;
const STD_OUTPUT_HANDLE: u32 = (-11i32) as u32;
const STD_ERROR_HANDLE: u32 = (-12i32) as u32;
const INVALID_HANDLE_VALUE: isize = -1;

const HEAP_ZERO_MEMORY: u32 = 0x0000_0008;

const PAGE_NOACCESS: u32 = 0x01;
const PAGE_READONLY: u32 = 0x02;
const PAGE_READWRITE: u32 = 0x04;
const PAGE_EXECUTE: u32 = 0x10;
const PAGE_EXECUTE_READ: u32 = 0x20;
const PAGE_EXECUTE_READWRITE: u32 = 0x40;

extern "win64" fn k32_get_std_handle(n_std_handle: u32) -> isize {
    if trace_enabled() {
        eprintln!("[win32] GetStdHandle(0x{:x})", n_std_handle);
    }
    match n_std_handle {
        STD_INPUT_HANDLE => 0,
        STD_OUTPUT_HANDLE => 1,
        STD_ERROR_HANDLE => 2,
        _ => INVALID_HANDLE_VALUE,
    }
}

extern "win64" fn k32_write_file(
    handle: isize,
    buf: *const u8,
    len: u32,
    written: *mut u32,
    _overlapped: *mut c_void,
) -> i32 {
    if trace_enabled() {
        eprintln!("[win32] WriteFile(handle={}, len={})", handle, len);
    }
    if handle < 0 || buf.is_null() {
        LAST_ERROR.store(6, Ordering::Relaxed); // ERROR_INVALID_HANDLE
        return 0;
    }
    let n = unsafe { sys::write(handle as c_int, buf as *const c_void, len as usize) };
    if n < 0 {
        LAST_ERROR.store(29, Ordering::Relaxed); // ERROR_WRITE_FAULT
        return 0;
    }
    if !written.is_null() {
        unsafe {
            *written = n as u32;
        }
    }
    1
}

extern "win64" fn k32_write_console_a(
    handle: isize,
    buf: *const u8,
    len: u32,
    written: *mut u32,
    reserved: *mut c_void,
) -> i32 {
    k32_write_file(handle, buf, len, written, reserved)
}

extern "win64" fn k32_read_file(
    handle: isize,
    buf: *mut u8,
    len: u32,
    read_out: *mut u32,
    _overlapped: *mut c_void,
) -> i32 {
    if trace_enabled() {
        eprintln!("[win32] ReadFile(handle={}, len={})", handle, len);
    }
    if handle < 0 || buf.is_null() {
        LAST_ERROR.store(6, Ordering::Relaxed);
        return 0;
    }
    let n = unsafe { sys::read(handle as c_int, buf as *mut c_void, len as usize) };
    if n < 0 {
        LAST_ERROR.store(30, Ordering::Relaxed); // ERROR_READ_FAULT
        return 0;
    }
    if !read_out.is_null() {
        unsafe {
            *read_out = n as u32;
        }
    }
    1
}

extern "win64" fn k32_exit_process(exit_code: u32) -> ! {
    if trace_enabled() {
        eprintln!("[win32] ExitProcess({})", exit_code);
    }
    std::process::exit(exit_code as i32);
}

extern "win64" fn k32_get_last_error() -> u32 {
    LAST_ERROR.load(Ordering::Relaxed)
}

extern "win64" fn k32_set_last_error(err: u32) {
    LAST_ERROR.store(err, Ordering::Relaxed);
}

extern "win64" fn k32_get_process_heap() -> usize {
    1
}

extern "win64" fn k32_heap_alloc(_heap: usize, flags: u32, bytes: usize) -> *mut c_void {
    let size = bytes.max(1);
    unsafe {
        if flags & HEAP_ZERO_MEMORY != 0 {
            sys::calloc(1, size)
        } else {
            sys::malloc(size)
        }
    }
}

extern "win64" fn k32_heap_free(_heap: usize, _flags: u32, mem: *mut c_void) -> i32 {
    if !mem.is_null() {
        unsafe { sys::free(mem) };
    }
    1
}

extern "win64" fn k32_virtual_alloc(
    addr: *mut c_void,
    size: usize,
    _alloc_type: u32,
    protect: u32,
) -> *mut c_void {
    if size == 0 {
        return core::ptr::null_mut();
    }
    let aligned = (size + 4095) & !4095;
    let prot = match protect & 0xFF {
        PAGE_NOACCESS => sys::PROT_NONE,
        PAGE_READONLY => sys::PROT_READ,
        PAGE_READWRITE => sys::PROT_READ | sys::PROT_WRITE,
        PAGE_EXECUTE => sys::PROT_EXEC,
        PAGE_EXECUTE_READ => sys::PROT_READ | sys::PROT_EXEC,
        PAGE_EXECUTE_READWRITE => sys::PROT_READ | sys::PROT_WRITE | sys::PROT_EXEC,
        _ => sys::PROT_READ | sys::PROT_WRITE,
    };

    let ptr = unsafe {
        sys::mmap(
            addr,
            aligned,
            prot,
            sys::MAP_PRIVATE | sys::MAP_ANONYMOUS,
            -1,
            0,
        )
    };
    if ptr == sys::map_failed() {
        LAST_ERROR.store(8, Ordering::Relaxed); // ERROR_NOT_ENOUGH_MEMORY
        return core::ptr::null_mut();
    }
    if let Ok(mut map) = valloc_map().lock() {
        map.insert(ptr as usize, aligned);
    }
    ptr
}

extern "win64" fn k32_virtual_free(addr: *mut c_void, size: usize, _free_type: u32) -> i32 {
    if addr.is_null() {
        return 0;
    }
    let len = valloc_map()
        .lock()
        .ok()
        .and_then(|mut map| map.remove(&(addr as usize)))
        .unwrap_or(size);
    if len == 0 {
        return 0;
    }
    unsafe { if sys::munmap(addr, len) == 0 { 1 } else { 0 } }
}

extern "win64" fn k32_sleep(ms: u32) {
    if trace_enabled() {
        eprintln!("[win32] Sleep({}ms)", ms);
    }
    std::thread::sleep(Duration::from_millis(ms as u64));
}

extern "win64" fn k32_get_tick_count() -> u32 {
    elapsed().as_millis() as u32
}

extern "win64" fn k32_get_tick_count64() -> u64 {
    elapsed().as_millis() as u64
}

extern "win64" fn k32_query_performance_counter(out: *mut i64) -> i32 {
    if out.is_null() {
        return 0;
    }
    unsafe {
        *out = elapsed().as_nanos() as i64;
    }
    1
}

extern "win64" fn k32_query_performance_frequency(out: *mut i64) -> i32 {
    if out.is_null() {
        return 0;
    }
    unsafe {
        *out = 1_000_000_000;
    }
    1
}

extern "win64" fn k32_get_command_line_a() -> *const c_char {
    CMD_LINE
        .get_or_init(|| CString::new("program.exe").unwrap())
        .as_ptr()
}

extern "win64" fn k32_get_module_handle_a(module_name: *const c_char) -> usize {
    if module_name.is_null() {
        return IMAGE_BASE.load(Ordering::Relaxed);
    }
    let name = unsafe { read_cstr(module_name) };
    crate::loader::find_loaded_module_base(&name).unwrap_or(0)
}

extern "win64" fn k32_load_library_a(lib_name: *const c_char) -> usize {
    if lib_name.is_null() {
        LAST_ERROR.store(87, Ordering::Relaxed);
        return 0;
    }
    let name = unsafe { read_cstr(lib_name) };
    if trace_enabled() {
        eprintln!("[win32] LoadLibraryA({:?})", name);
    }
    match crate::loader::load_dll_by_name(&name, trace_enabled()) {
        Ok(base) => base,
        Err(e) => {
            if trace_enabled() {
                eprintln!("[win32] LoadLibraryA({:?}) failed: {}", name, e);
            }
            LAST_ERROR.store(126, Ordering::Relaxed); // ERROR_MOD_NOT_FOUND
            0
        }
    }
}

extern "win64" fn k32_get_proc_address(module: usize, proc_name: *const c_char) -> usize {
    if module == 0 || proc_name.is_null() {
        return 0;
    }
    let raw = proc_name as usize;
    if raw <= 0xFFFF {
        let ord = raw as u16;
        if trace_enabled() {
            eprintln!("[win32] GetProcAddress(0x{:x}, #{})", module, ord);
        }
        crate::loader::get_export_by_ordinal(module, ord).unwrap_or(0)
    } else {
        let name = unsafe { read_cstr(proc_name) };
        if trace_enabled() {
            eprintln!("[win32] GetProcAddress(0x{:x}, {:?})", module, name);
        }
        crate::loader::get_export_by_name(module, &name).unwrap_or(0)
    }
}

extern "win64" fn k32_free_library(_module: usize) -> i32 {
    1
}

// ---------------------------------------------------------------------------
// ntdll.dll shims (bridge for LiberNT / ReactOS / MinGW userspace DLLs)
// ---------------------------------------------------------------------------

extern "win64" fn nt_rtl_zero_memory(dst: *mut u8, len: usize) {
    if !dst.is_null() && len > 0 {
        unsafe { core::ptr::write_bytes(dst, 0, len) };
    }
}

extern "win64" fn nt_rtl_move_memory(dst: *mut u8, src: *const u8, len: usize) {
    if !dst.is_null() && !src.is_null() && len > 0 {
        unsafe { core::ptr::copy(src, dst, len) };
    }
}

extern "win64" fn nt_rtl_fill_memory(dst: *mut u8, len: usize, fill: u8) {
    if !dst.is_null() && len > 0 {
        unsafe { core::ptr::write_bytes(dst, fill, len) };
    }
}

extern "win64" fn nt_terminate_process(_handle: isize, exit_status: i32) -> i32 {
    std::process::exit(exit_status);
}

extern "win64" fn nt_delay_execution(_alertable: u8, interval: *const i64) -> i32 {
    if !interval.is_null() {
        let ticks = unsafe { *interval };
        // Negative values are relative intervals in 100-nanosecond units
        if ticks < 0 {
            let nanos = (-ticks) as u64 * 100;
            std::thread::sleep(Duration::from_nanos(nanos));
        }
    }
    0 // STATUS_SUCCESS
}

extern "win64" fn nt_query_performance_counter(counter: *mut i64, freq: *mut i64) -> i32 {
    if !counter.is_null() {
        unsafe { *counter = elapsed().as_nanos() as i64 };
    }
    if !freq.is_null() {
        unsafe { *freq = 1_000_000_000 };
    }
    0
}

extern "win64" fn nt_close(_handle: isize) -> i32 {
    0
}

extern "win64" fn nt_dbg_print(msg: *const c_char) -> u32 {
    if !msg.is_null() {
        let text = unsafe { read_cstr(msg) };
        eprint!("[ntdll::DbgPrint] {}", text);
    }
    0
}

extern "win64" fn k32_lstrlen_a(s: *const c_char) -> i32 {
    if s.is_null() {
        return 0;
    }
    unsafe { CStr::from_ptr(s).to_bytes().len() as i32 }
}

// ---------------------------------------------------------------------------
// msvcrt.dll implementations (Windows x64 ABI: extern "win64")
// ---------------------------------------------------------------------------

extern "win64" fn crt_puts(s: *const c_char) -> i32 {
    if s.is_null() {
        return -1;
    }
    let text = unsafe { read_cstr(s) };
    println!("{}", text);
    0
}

extern "win64" fn crt_putchar(c: i32) -> i32 {
    let b = c as u8;
    unsafe {
        sys::write(1, &b as *const u8 as *const c_void, 1);
    }
    c
}

extern "win64" fn crt_exit(code: i32) -> ! {
    std::process::exit(code);
}

extern "win64" fn crt_malloc(size: usize) -> *mut c_void {
    unsafe { sys::malloc(size.max(1)) }
}

extern "win64" fn crt_calloc(n: usize, size: usize) -> *mut c_void {
    unsafe { sys::calloc(n.max(1), size.max(1)) }
}

extern "win64" fn crt_free(ptr: *mut c_void) {
    if !ptr.is_null() {
        unsafe { sys::free(ptr) };
    }
}

extern "win64" fn crt_strlen(s: *const c_char) -> usize {
    if s.is_null() {
        return 0;
    }
    unsafe { CStr::from_ptr(s).to_bytes().len() }
}

extern "win64" fn crt_memcpy(dst: *mut u8, src: *const u8, n: usize) -> *mut u8 {
    if !dst.is_null() && !src.is_null() && n > 0 {
        unsafe { core::ptr::copy_nonoverlapping(src, dst, n) };
    }
    dst
}

extern "win64" fn crt_memset(dst: *mut u8, val: i32, n: usize) -> *mut u8 {
    if !dst.is_null() && n > 0 {
        unsafe { core::ptr::write_bytes(dst, val as u8, n) };
    }
    dst
}

// ---------------------------------------------------------------------------
// Headless fallback for MessageBoxA when --headless is passed
// ---------------------------------------------------------------------------

extern "win64" fn headless_message_box_a(
    _hwnd: usize,
    text: *const c_char,
    caption: *const c_char,
    _u_type: u32,
) -> i32 {
    let title = unsafe { read_cstr(caption) };
    let body = unsafe { read_cstr(text) };
    println!("+--------------------------------------------------+");
    println!("| [MessageBoxA] {}", title);
    println!("+--------------------------------------------------+");
    println!("| {}", body);
    println!("+--------------------------------------------------+");
    1 // IDOK
}
