//! kernel32.dll / kernelbase.dll (and the api-ms-win-core-* API sets) implemented on
//! Linux: errors, processes & threads, memory & heaps, synchronization, time, system
//! information, environment and modules. File / console I/O lives in `kernel32_io`,
//! code pages & locales in `kernel32_nls`.
#![allow(clippy::missing_safety_doc)]

use std::collections::HashMap;
use std::ffi::CString;
use std::os::raw::{c_char, c_void};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::handles::{self, Obj, Signal, WaitKind};
use crate::winpath::{self, ansi_ptr_to_string, copy_out_ansi, copy_out_wide, wide_ptr_to_string};
use crate::{loader, nt, sys, win32};

pub const ERROR_FILE_NOT_FOUND: u32 = 2;
pub const ERROR_PATH_NOT_FOUND: u32 = 3;
pub const ERROR_ACCESS_DENIED: u32 = 5;
pub const ERROR_INVALID_HANDLE: u32 = 6;
pub const ERROR_NOT_ENOUGH_MEMORY: u32 = 8;
pub const ERROR_NO_MORE_FILES: u32 = 18;
pub const ERROR_NOT_SUPPORTED: u32 = 50;
pub const ERROR_FILE_EXISTS: u32 = 80;
pub const ERROR_INVALID_PARAMETER: u32 = 87;
pub const ERROR_BROKEN_PIPE: u32 = 109;
pub const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
pub const ERROR_MOD_NOT_FOUND: u32 = 126;
pub const ERROR_PROC_NOT_FOUND: u32 = 127;
pub const ERROR_DIR_NOT_EMPTY: u32 = 145;
pub const ERROR_ALREADY_EXISTS: u32 = 183;
pub const ERROR_ENVVAR_NOT_FOUND: u32 = 203;
pub const ERROR_NO_MORE_ITEMS: u32 = 259;
pub const ERROR_NOT_OWNER: u32 = 288;
pub const ERROR_PRIVILEGE_NOT_HELD: u32 = 1314;
pub const ERROR_TIMEOUT: u32 = 1460;
pub const APPMODEL_ERROR_NO_PACKAGE: u32 = 15700;

const WAIT_OBJECT_0: u32 = 0;
const WAIT_TIMEOUT: u32 = 0x102;
const WAIT_FAILED: u32 = 0xFFFF_FFFF;
const INFINITE: u32 = 0xFFFF_FFFF;
const STILL_ACTIVE: u32 = 259;

/// 100-ns intervals between 1601-01-01 and 1970-01-01.
pub const FILETIME_UNIX_EPOCH: u64 = 116_444_736_000_000_000;

macro_rules! a {
    ($f:expr) => {
        $f as *const () as usize
    };
}

pub fn trace(msg: impl FnOnce() -> String) {
    if win32::trace_enabled() {
        eprintln!("[win32] {}", msg());
    }
}

unsafe fn put<T>(p: *mut T, v: T) {
    if !p.is_null() {
        core::ptr::write_unaligned(p, v);
    }
}

pub fn fail<T>(err: u32, ret: T) -> T {
    nt::set_last_error(err);
    ret
}

pub fn io_error_code(e: &std::io::Error) -> u32 {
    match e.raw_os_error() {
        Some(2) => ERROR_FILE_NOT_FOUND,
        Some(20) => ERROR_PATH_NOT_FOUND,
        Some(13) | Some(1) | Some(30) => ERROR_ACCESS_DENIED,
        Some(17) => ERROR_ALREADY_EXISTS,
        Some(39) => ERROR_DIR_NOT_EMPTY,
        Some(12) => ERROR_NOT_ENOUGH_MEMORY,
        Some(32) => ERROR_BROKEN_PIPE,
        Some(9) => ERROR_INVALID_HANDLE,
        Some(22) => ERROR_INVALID_PARAMETER,
        _ => match e.kind() {
            std::io::ErrorKind::NotFound => ERROR_FILE_NOT_FOUND,
            std::io::ErrorKind::PermissionDenied => ERROR_ACCESS_DENIED,
            std::io::ErrorKind::AlreadyExists => ERROR_ALREADY_EXISTS,
            _ => ERROR_ACCESS_DENIED,
        },
    }
}

fn start_instant() -> Instant {
    static START: OnceLock<Instant> = OnceLock::new();
    *START.get_or_init(Instant::now)
}

pub fn filetime_now() -> u64 {
    let d = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    FILETIME_UNIX_EPOCH + d.as_secs() * 10_000_000 + (d.subsec_nanos() / 100) as u64
}

pub fn filetime_from_system(t: SystemTime) -> u64 {
    match t.duration_since(UNIX_EPOCH) {
        Ok(d) => FILETIME_UNIX_EPOCH + d.as_secs() * 10_000_000 + (d.subsec_nanos() / 100) as u64,
        Err(_) => FILETIME_UNIX_EPOCH,
    }
}

// ---------------------------------------------------------------------------
// Errors & debugging
// ---------------------------------------------------------------------------

extern "win64" fn get_last_error() -> u32 {
    nt::last_error()
}

extern "win64" fn set_last_error(err: u32) {
    nt::set_last_error(err);
}

static ERROR_MODE: AtomicUsize = AtomicUsize::new(0);
static UNHANDLED_FILTER: AtomicUsize = AtomicUsize::new(0);

extern "win64" fn set_error_mode(mode: u32) -> u32 {
    ERROR_MODE.swap(mode as usize, Ordering::Relaxed) as u32
}

extern "win64" fn get_error_mode() -> u32 {
    ERROR_MODE.load(Ordering::Relaxed) as u32
}

extern "win64" fn set_unhandled_exception_filter(filter: usize) -> usize {
    UNHANDLED_FILTER.swap(filter, Ordering::Relaxed)
}

pub fn unhandled_exception_filter_ptr() -> usize {
    UNHANDLED_FILTER.load(Ordering::Relaxed)
}

extern "win64" fn unhandled_exception_filter(_info: *mut c_void) -> i32 {
    1 // EXCEPTION_EXECUTE_HANDLER: let the caller terminate
}

extern "win64" fn is_debugger_present() -> i32 {
    0
}

extern "win64" fn output_debug_string_a(s: *const c_char) {
    if win32::trace_enabled() || std::env::var_os("PELOADER_DEBUG_OUTPUT").is_some() {
        eprint!("[debug] {}", unsafe { ansi_ptr_to_string(s) });
    }
}

extern "win64" fn output_debug_string_w(s: *const u16) {
    if win32::trace_enabled() || std::env::var_os("PELOADER_DEBUG_OUTPUT").is_some() {
        eprint!("[debug] {}", unsafe { wide_ptr_to_string(s) });
    }
}

extern "win64" fn debug_break() {
    unsafe {
        sys::raise(sys::SIGTRAP);
    }
}

extern "win64" fn fatal_app_exit_a(_action: u32, msg: *const c_char) {
    eprintln!("peloader: FatalAppExit: {}", unsafe {
        ansi_ptr_to_string(msg)
    });
    exit_process(255);
}

extern "win64" fn fatal_app_exit_w(_action: u32, msg: *const u16) {
    eprintln!("peloader: FatalAppExit: {}", unsafe {
        wide_ptr_to_string(msg)
    });
    exit_process(255);
}

// ---------------------------------------------------------------------------
// Process & threads
// ---------------------------------------------------------------------------

pub extern "win64" fn exit_process(code: u32) -> ! {
    trace(|| format!("ExitProcess({})", code));
    loader::detach_all_dlls();
    crate::crt::flush_all();
    unsafe { sys::_exit(code as i32) }
}

extern "win64" fn terminate_process(h: usize, code: u32) -> i32 {
    if h == handles::CURRENT_PROCESS {
        unsafe { sys::_exit(code as i32) }
    }
    let child = handles::with(h, |o| match o {
        Obj::Process(_, c, _) => Some(c.clone()),
        _ => None,
    })
    .flatten();
    match child {
        Some(c) => {
            if let Some(ch) = c.lock().unwrap().as_mut() {
                let _ = ch.kill();
            }
            1
        }
        None => fail(ERROR_INVALID_HANDLE, 0),
    }
}

extern "win64" fn get_current_process() -> usize {
    handles::CURRENT_PROCESS
}

extern "win64" fn get_current_thread() -> usize {
    handles::CURRENT_THREAD
}

extern "win64" fn get_current_process_id() -> u32 {
    unsafe { sys::getpid() as u32 }
}

extern "win64" fn get_current_thread_id() -> u32 {
    sys::gettid()
}

extern "win64" fn get_process_id(h: usize) -> u32 {
    if h == handles::CURRENT_PROCESS {
        return get_current_process_id();
    }
    handles::with(h, |o| match o {
        Obj::Process(_, _, pid) => *pid,
        _ => 0,
    })
    .unwrap_or(0)
}

extern "win64" fn get_thread_id(h: usize) -> u32 {
    if h == handles::CURRENT_THREAD {
        return sys::gettid();
    }
    THREAD_IDS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&h).copied())
        .unwrap_or(0)
}

extern "win64" fn get_exit_code_process(h: usize, code: *mut u32) -> i32 {
    if h == handles::CURRENT_PROCESS {
        unsafe { put(code, STILL_ACTIVE) };
        return 1;
    }
    let st = handles::with(h, |o| match o {
        Obj::Process(sig, child, _) => Some((sig.clone(), child.clone())),
        _ => None,
    })
    .flatten();
    let Some((sig, child)) = st else {
        return fail(ERROR_INVALID_HANDLE, 0);
    };
    let mut c = child.lock().unwrap();
    if let Some(ch) = c.as_mut() {
        if let Ok(Some(status)) = ch.try_wait() {
            let mut s = sig.state.lock().unwrap();
            s.signaled = true;
            s.exit_code = status.code().unwrap_or(1) as u32;
        }
    }
    unsafe { put(code, sig.state.lock().unwrap().exit_code) };
    1
}

static THREAD_IDS: Mutex<Option<HashMap<usize, u32>>> = Mutex::new(None);
static SUSPENDED: Mutex<Option<HashMap<usize, Arc<Signal>>>> = Mutex::new(None);

/// Lazily created map inside a `static Mutex<Option<HashMap>>`.
trait MapExt<K, V> {
    fn get_map(&mut self) -> &mut HashMap<K, V>;
}
impl<K, V> MapExt<K, V> for Option<HashMap<K, V>> {
    fn get_map(&mut self) -> &mut HashMap<K, V> {
        self.get_or_insert_with(HashMap::new)
    }
}

const CREATE_SUSPENDED: u32 = 0x4;

extern "win64" fn create_thread(
    _attrs: *mut c_void,
    stack_size: usize,
    start: usize,
    param: usize,
    flags: u32,
    tid_out: *mut u32,
) -> usize {
    let done = Signal::new(false, true);
    let h = handles::insert(Obj::Waitable(WaitKind::Thread, done.clone()));
    let gate = if flags & CREATE_SUSPENDED != 0 {
        let g = Signal::new(false, true);
        SUSPENDED.lock().unwrap().get_map().insert(h, g.clone());
        Some(g)
    } else {
        None
    };
    let (tx, rx) = std::sync::mpsc::channel::<u32>();
    let builder = std::thread::Builder::new().stack_size(stack_size.max(1 << 20));
    let spawned = builder.spawn(move || {
        nt::init_thread();
        CURRENT_THREAD_SIGNAL.with(|c| *c.borrow_mut() = Some(done.clone()));
        let _ = tx.send(sys::gettid());
        if let Some(g) = gate {
            let mut s = g.state.lock().unwrap();
            while !s.signaled {
                s = g.cond.wait(s).unwrap();
            }
        }
        loader::notify_thread(true);
        let f: extern "win64" fn(usize) -> u32 = unsafe { core::mem::transmute(start) };
        let code = f(param);
        loader::notify_thread(false);
        finish_thread(&done, code);
    });
    if spawned.is_err() {
        handles::remove(h);
        return fail(ERROR_NOT_ENOUGH_MEMORY, 0);
    }
    let tid = rx.recv().unwrap_or(0);
    THREAD_IDS.lock().unwrap().get_map().insert(h, tid);
    unsafe { put(tid_out, tid) };
    trace(|| {
        format!(
            "CreateThread(start=0x{:x}) -> handle 0x{:x} tid {}",
            start, h, tid
        )
    });
    h
}

fn finish_thread(done: &Arc<Signal>, code: u32) {
    let mut s = done.state.lock().unwrap();
    s.signaled = true;
    s.exit_code = code;
    done.cond.notify_all();
}

extern "win64" fn resume_thread(h: usize) -> u32 {
    let gate = SUSPENDED.lock().unwrap().get_map().remove(&h);
    match gate {
        Some(g) => {
            let mut s = g.state.lock().unwrap();
            s.signaled = true;
            g.cond.notify_all();
            1
        }
        None => 0,
    }
}

extern "win64" fn suspend_thread(_h: usize) -> u32 {
    fail(ERROR_NOT_SUPPORTED, u32::MAX)
}

thread_local! {
    /// The handle state of the current thread when it was started by CreateThread.
    static CURRENT_THREAD_SIGNAL: std::cell::RefCell<Option<Arc<Signal>>> = const { std::cell::RefCell::new(None) };
}

extern "win64" fn exit_thread(code: u32) -> ! {
    // ExitThread on the main thread ends the process (as on Windows once it is the last
    // thread). A CreateThread thread signals its handle with the exit code, sends
    // DLL_THREAD_DETACH, and then parks: unwinding through peloader's own frames is not
    // possible from here, and the handle is what waiters observe.
    let sig = CURRENT_THREAD_SIGNAL.with(|c| c.borrow_mut().take());
    match sig {
        None => exit_process(code),
        Some(s) => {
            loader::notify_thread(false);
            finish_thread(&s, code);
            loop {
                std::thread::park();
            }
        }
    }
}

extern "win64" fn get_exit_code_thread(h: usize, code: *mut u32) -> i32 {
    match handles::waitable(h) {
        Some((_, sig)) => {
            unsafe { put(code, sig.state.lock().unwrap().exit_code) };
            1
        }
        None => fail(ERROR_INVALID_HANDLE, 0),
    }
}

extern "win64" fn sleep(ms: u32) {
    if ms == INFINITE {
        loop {
            std::thread::park();
        }
    }
    std::thread::sleep(Duration::from_millis(ms as u64));
}

extern "win64" fn sleep_ex(ms: u32, _alertable: i32) -> u32 {
    sleep(ms);
    0
}

extern "win64" fn switch_to_thread() -> i32 {
    std::thread::yield_now();
    1
}

fn wait_signal(kind: WaitKind, sig: &Arc<Signal>, ms: u32) -> u32 {
    let deadline = if ms == INFINITE {
        None
    } else {
        Some(Instant::now() + Duration::from_millis(ms as u64))
    };
    let tid = sys::gettid();
    let mut s = sig.state.lock().unwrap();
    loop {
        let ready = match kind {
            WaitKind::Event | WaitKind::Thread | WaitKind::Process => s.signaled,
            WaitKind::Mutex => s.owner == 0 || s.owner == tid,
            WaitKind::Semaphore => s.count > 0,
        };
        if ready {
            match kind {
                WaitKind::Event if !s.manual_reset => s.signaled = false,
                WaitKind::Mutex => {
                    s.owner = tid;
                    s.recursion += 1;
                }
                WaitKind::Semaphore => s.count -= 1,
                _ => {}
            }
            return WAIT_OBJECT_0;
        }
        match deadline {
            None => s = sig.cond.wait(s).unwrap(),
            Some(d) => {
                let now = Instant::now();
                if now >= d {
                    return WAIT_TIMEOUT;
                }
                s = sig.cond.wait_timeout(s, d - now).unwrap().0;
            }
        }
    }
}

fn wait_process(
    sig: &Arc<Signal>,
    child: &Arc<Mutex<Option<std::process::Child>>>,
    ms: u32,
) -> u32 {
    let deadline = Instant::now()
        + Duration::from_millis(if ms == INFINITE {
            u64::MAX / 4
        } else {
            ms as u64
        });
    loop {
        {
            let mut c = child.lock().unwrap();
            if let Some(ch) = c.as_mut() {
                match ch.try_wait() {
                    Ok(Some(status)) => {
                        let mut s = sig.state.lock().unwrap();
                        s.signaled = true;
                        s.exit_code = status.code().unwrap_or(1) as u32;
                        return WAIT_OBJECT_0;
                    }
                    Ok(None) => {}
                    Err(_) => return WAIT_FAILED,
                }
            } else {
                return WAIT_OBJECT_0;
            }
        }
        if Instant::now() >= deadline {
            return WAIT_TIMEOUT;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

pub fn wait_one(h: usize, ms: u32) -> u32 {
    if h == handles::CURRENT_PROCESS || h == handles::CURRENT_THREAD {
        if ms == INFINITE {
            loop {
                std::thread::park();
            }
        }
        std::thread::sleep(Duration::from_millis(ms as u64));
        return WAIT_TIMEOUT;
    }
    let proc_state = handles::with(h, |o| match o {
        Obj::Process(s, c, _) => Some((s.clone(), c.clone())),
        _ => None,
    })
    .flatten();
    if let Some((s, c)) = proc_state {
        return wait_process(&s, &c, ms);
    }
    match handles::waitable(h) {
        Some((kind, sig)) => wait_signal(kind, &sig, ms),
        None => {
            // Files and other objects are always "signaled".
            if handles::exists(h) {
                WAIT_OBJECT_0
            } else {
                fail(ERROR_INVALID_HANDLE, WAIT_FAILED)
            }
        }
    }
}

extern "win64" fn wait_for_single_object(h: usize, ms: u32) -> u32 {
    wait_one(h, ms)
}

extern "win64" fn wait_for_single_object_ex(h: usize, ms: u32, _alertable: i32) -> u32 {
    wait_one(h, ms)
}

extern "win64" fn wait_for_multiple_objects(
    count: u32,
    hs: *const usize,
    wait_all: i32,
    ms: u32,
) -> u32 {
    if hs.is_null() || count == 0 || count > 64 {
        return fail(ERROR_INVALID_PARAMETER, WAIT_FAILED);
    }
    let list: Vec<usize> = unsafe { core::slice::from_raw_parts(hs, count as usize) }.to_vec();
    let deadline = if ms == INFINITE {
        None
    } else {
        Some(Instant::now() + Duration::from_millis(ms as u64))
    };
    let mut done = vec![false; list.len()];
    loop {
        for (i, h) in list.iter().enumerate() {
            if !done[i] && wait_one(*h, 0) == WAIT_OBJECT_0 {
                if wait_all == 0 {
                    return WAIT_OBJECT_0 + i as u32;
                }
                done[i] = true;
            }
        }
        if wait_all != 0 && done.iter().all(|d| *d) {
            return WAIT_OBJECT_0;
        }
        if let Some(d) = deadline {
            if Instant::now() >= d {
                return WAIT_TIMEOUT;
            }
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

extern "win64" fn wait_for_multiple_objects_ex(
    count: u32,
    hs: *const usize,
    wait_all: i32,
    ms: u32,
    _alertable: i32,
) -> u32 {
    wait_for_multiple_objects(count, hs, wait_all, ms)
}

extern "win64" fn is_wow64_process(_h: usize, out: *mut i32) -> i32 {
    unsafe { put(out, 0) };
    1
}

extern "win64" fn return_true() -> i32 {
    1
}

extern "win64" fn return_false() -> i32 {
    0
}

extern "win64" fn return_zero() -> usize {
    0
}

extern "win64" fn get_priority_class(_h: usize) -> u32 {
    0x20 // NORMAL_PRIORITY_CLASS
}

extern "win64" fn get_thread_priority(_h: usize) -> i32 {
    0
}

extern "win64" fn get_process_affinity_mask(
    _h: usize,
    proc_mask: *mut usize,
    sys_mask: *mut usize,
) -> i32 {
    let n = unsafe { sys::sysconf(sys::SC_NPROCESSORS_ONLN) }.clamp(1, 64) as u32;
    let mask = if n >= 64 {
        usize::MAX
    } else {
        (1usize << n) - 1
    };
    unsafe {
        put(proc_mask, mask);
        put(sys_mask, mask);
    }
    1
}

extern "win64" fn get_process_times(
    _h: usize,
    c: *mut u64,
    e: *mut u64,
    k: *mut u64,
    u: *mut u64,
) -> i32 {
    unsafe {
        put(c, filetime_now());
        put(e, 0);
        put(k, 0);
        put(u, start_instant().elapsed().as_nanos() as u64 / 100);
    }
    1
}

// --- TLS / FLS ---------------------------------------------------------------

extern "win64" fn tls_alloc() -> u32 {
    nt::tls_alloc().unwrap_or(0xFFFF_FFFF)
}

extern "win64" fn tls_free(idx: u32) -> i32 {
    nt::tls_free(idx) as i32
}

extern "win64" fn tls_get_value(idx: u32) -> usize {
    match nt::tls_get(idx) {
        Some(v) => {
            nt::set_last_error(0);
            v
        }
        None => fail(ERROR_INVALID_PARAMETER, 0),
    }
}

extern "win64" fn tls_set_value(idx: u32, val: usize) -> i32 {
    if nt::tls_set(idx, val) {
        1
    } else {
        fail(ERROR_INVALID_PARAMETER, 0)
    }
}

static FLS_NEXT: AtomicUsize = AtomicUsize::new(1);

thread_local! {
    static FLS_VALUES: std::cell::RefCell<HashMap<u32, usize>> = std::cell::RefCell::new(HashMap::new());
}

extern "win64" fn fls_alloc(_callback: usize) -> u32 {
    FLS_NEXT.fetch_add(1, Ordering::Relaxed) as u32
}

extern "win64" fn fls_free(idx: u32) -> i32 {
    FLS_VALUES.with(|m| m.borrow_mut().remove(&idx));
    1
}

extern "win64" fn fls_get_value(idx: u32) -> usize {
    nt::set_last_error(0);
    FLS_VALUES.with(|m| m.borrow().get(&idx).copied().unwrap_or(0))
}

extern "win64" fn fls_set_value(idx: u32, val: usize) -> i32 {
    FLS_VALUES.with(|m| m.borrow_mut().insert(idx, val));
    1
}

extern "win64" fn is_thread_a_fiber() -> i32 {
    0
}

// --- System information -------------------------------------------------------

extern "win64" fn is_processor_feature_present(feature: u32) -> i32 {
    // PF_XMMI_INSTRUCTIONS_AVAILABLE(6), PF_XMMI64(10), PF_NX(12), PF_SSE3(13),
    // PF_COMPARE_EXCHANGE128(14), PF_FASTFAIL_AVAILABLE(23), PF_RDRAND(28)...
    matches!(feature, 3 | 6 | 8 | 10 | 12 | 13 | 14 | 17 | 20 | 23) as i32
}

extern "win64" fn get_system_info(si: *mut u8) {
    if si.is_null() {
        return;
    }
    let cpus = unsafe { sys::sysconf(sys::SC_NPROCESSORS_ONLN) }.clamp(1, 64) as u32;
    unsafe {
        core::ptr::write_bytes(si, 0, 48);
        put(si as *mut u16, 9); // PROCESSOR_ARCHITECTURE_AMD64
        put(si.add(4) as *mut u32, 4096);
        put(si.add(8) as *mut usize, 0x10000);
        put(si.add(16) as *mut usize, 0x7FFF_FFFE_FFFF);
        put(
            si.add(24) as *mut usize,
            if cpus >= 64 {
                usize::MAX
            } else {
                (1usize << cpus) - 1
            },
        );
        put(si.add(32) as *mut u32, cpus);
        put(si.add(36) as *mut u32, 8664); // PROCESSOR_AMD_X8664
        put(si.add(40) as *mut u32, 0x10000);
        put(si.add(44) as *mut u16, 6);
    }
}

extern "win64" fn get_version() -> u32 {
    (nt::OS_BUILD << 16) | (nt::OS_MINOR << 8) | nt::OS_MAJOR
}

unsafe fn fill_version_info(p: *mut u8, wide: bool) -> i32 {
    if p.is_null() {
        return fail(ERROR_INVALID_PARAMETER, 0);
    }
    let size = *(p as *const u32);
    put(p.add(4) as *mut u32, nt::OS_MAJOR);
    put(p.add(8) as *mut u32, nt::OS_MINOR);
    put(p.add(12) as *mut u32, nt::OS_BUILD);
    put(p.add(16) as *mut u32, 2);
    let csd = if wide { 256 } else { 128 };
    core::ptr::write_bytes(p.add(20), 0, csd);
    let ex_size = if wide { 284 } else { 156 };
    if size as usize >= ex_size {
        let off = 20 + csd;
        core::ptr::write_bytes(p.add(off), 0, 8);
        put(p.add(off + 6), 1u8); // VER_NT_WORKSTATION
    }
    1
}

extern "win64" fn get_version_ex_a(p: *mut u8) -> i32 {
    unsafe { fill_version_info(p, false) }
}

extern "win64" fn get_version_ex_w(p: *mut u8) -> i32 {
    unsafe { fill_version_info(p, true) }
}

extern "win64" fn ver_set_condition_mask(mask: u64, type_mask: u32, condition: u8) -> u64 {
    let mut m = mask;
    for bit in 0..8 {
        if type_mask & (1 << bit) != 0 {
            m |= (condition as u64 & 7) << (bit * 3);
        }
    }
    m
}

/// Compares an OSVERSIONINFOEX(W) request with peloader's Windows version, as
/// VerifyVersionInfo / RtlVerifyVersionInfo do. `wide` selects the W layout.
pub unsafe fn version_matches(info: *const u8, type_mask: u32, cond: u64, wide: bool) -> bool {
    let rd32 = |o: usize| core::ptr::read_unaligned(info.add(o) as *const u32);
    let rd16 = |o: usize| core::ptr::read_unaligned(info.add(o) as *const u16);
    let tail = if wide { 276 } else { 148 };
    let cond_of = |bit: u32| ((cond >> (bit.trailing_zeros() * 3)) & 7) as u8;
    let check = |ours: std::cmp::Ordering, c: u8| -> bool {
        use std::cmp::Ordering::*;
        match c {
            1 => ours == Equal,
            2 => ours == Greater,
            3 => ours != Less,
            4 => ours == Less,
            5 => ours != Greater,
            _ => true,
        }
    };
    // Major / minor / service pack compare as one version, using the first given condition.
    let fields: [(u32, u32, u32); 4] = [
        (0x02, nt::OS_MAJOR, rd32(4)),
        (0x01, nt::OS_MINOR, rd32(8)),
        (0x20, 0, rd16(tail) as u32),
        (0x10, 0, rd16(tail + 2) as u32),
    ];
    let used: Vec<&(u32, u32, u32)> = fields.iter().filter(|f| type_mask & f.0 != 0).collect();
    if let Some(first) = used.first() {
        let ours: Vec<u32> = used.iter().map(|f| f.1).collect();
        let want: Vec<u32> = used.iter().map(|f| f.2).collect();
        if !check(ours.cmp(&want), cond_of(first.0)) {
            return false;
        }
    }
    if type_mask & 0x04 != 0 && !check(nt::OS_BUILD.cmp(&rd32(12)), cond_of(0x04)) {
        return false;
    }
    if type_mask & 0x08 != 0 && !check(2u32.cmp(&rd32(16)), cond_of(0x08)) {
        return false;
    }
    if type_mask & 0x80 != 0 && !check(1u8.cmp(&*info.add(tail + 6)), cond_of(0x80)) {
        return false;
    }
    if type_mask & 0x40 != 0 {
        let ours = 0x0100u16; // VER_SUITE_SINGLEUSERTS
        let want = rd16(tail + 4);
        let ok = if cond_of(0x40) == 7 {
            ours & want != 0
        } else {
            ours & want == want
        };
        if !ok {
            return false;
        }
    }
    true
}

const ERROR_OLD_WIN_VERSION: u32 = 1150;

extern "win64" fn verify_version_info_w(info: *const u8, type_mask: u32, cond: u64) -> i32 {
    if info.is_null() || type_mask == 0 || cond == 0 {
        return fail(ERROR_INVALID_PARAMETER, 0);
    }
    if unsafe { version_matches(info, type_mask, cond, true) } {
        1
    } else {
        fail(ERROR_OLD_WIN_VERSION, 0)
    }
}

extern "win64" fn verify_version_info_a(info: *const u8, type_mask: u32, cond: u64) -> i32 {
    if info.is_null() || type_mask == 0 || cond == 0 {
        return fail(ERROR_INVALID_PARAMETER, 0);
    }
    if unsafe { version_matches(info, type_mask, cond, false) } {
        1
    } else {
        fail(ERROR_OLD_WIN_VERSION, 0)
    }
}

/// FindStringOrdinal: ordinal (binary) search, optionally case-insensitive.
extern "win64" fn find_string_ordinal(
    flags: u32,
    src: *const u16,
    src_len: i32,
    val: *const u16,
    val_len: i32,
    ignore_case: i32,
) -> i32 {
    if src.is_null() || val.is_null() {
        return fail(ERROR_INVALID_PARAMETER, -1);
    }
    let len = |p: *const u16, n: i32| -> usize {
        if n >= 0 {
            n as usize
        } else {
            let mut k = 0;
            while unsafe { *p.add(k) } != 0 {
                k += 1;
            }
            k
        }
    };
    let s = unsafe { core::slice::from_raw_parts(src, len(src, src_len)) };
    let v = unsafe { core::slice::from_raw_parts(val, len(val, val_len)) };
    let fold = |c: u16| -> u16 {
        if ignore_case != 0 {
            char::from_u32(c as u32)
                .map(|ch| ch.to_uppercase().next().unwrap_or(ch) as u32)
                .filter(|u| *u <= 0xFFFF)
                .map_or(c, |u| u as u16)
        } else {
            c
        }
    };
    let eq_at = |i: usize| {
        v.iter()
            .enumerate()
            .all(|(k, c)| fold(s[i + k]) == fold(*c))
    };
    nt::set_last_error(0);
    if v.len() > s.len() {
        return -1;
    }
    let last = s.len() - v.len();
    let found = match flags {
        0x0010_0000 => eq_at(0).then_some(0),       // FIND_STARTSWITH
        0x0020_0000 => eq_at(last).then_some(last), // FIND_ENDSWITH
        0x0080_0000 => (0..=last).rev().find(|i| eq_at(*i)), // FIND_FROMEND
        _ => (0..=last).find(|i| eq_at(*i)),        // FIND_FROMSTART
    };
    found.map_or(-1, |i| i as i32)
}

/// IsTextUnicode: BOM check plus the byte statistics test Windows uses.
extern "win64" fn is_text_unicode(buf: *const u8, size: i32, result: *mut i32) -> i32 {
    const ASCII16: i32 = 0x1;
    const STATISTICS: i32 = 0x2;
    const SIGNATURE: i32 = 0x8;
    const REVERSE_STATISTICS: i32 = 0x20;
    const REVERSE_SIGNATURE: i32 = 0x80;
    const ODD_LENGTH: i32 = 0x200;
    const NULL_BYTES: i32 = 0x1000;
    let want = if result.is_null() {
        -1
    } else {
        unsafe { *result }
    };
    if buf.is_null() || size < 2 {
        if !result.is_null() {
            unsafe { *result = 0 };
        }
        return 0;
    }
    let b = unsafe { core::slice::from_raw_parts(buf, (size as usize).min(512)) };
    let mut out = 0;
    if size & 1 != 0 {
        out |= ODD_LENGTH;
    }
    if b.starts_with(&[0xFF, 0xFE]) {
        out |= SIGNATURE;
    } else if b.starts_with(&[0xFE, 0xFF]) {
        out |= REVERSE_SIGNATURE;
    }
    let units = b.len() / 2;
    let zero_hi = b
        .as_chunks::<2>()
        .0
        .iter()
        .filter(|c| c[1] == 0 && c[0] != 0)
        .count();
    let zero_lo = b
        .as_chunks::<2>()
        .0
        .iter()
        .filter(|c| c[0] == 0 && c[1] != 0)
        .count();
    if b.contains(&0) {
        out |= NULL_BYTES;
    }
    if units > 0 && zero_hi == units {
        out |= ASCII16;
    }
    if units > 0 && zero_hi * 2 > units {
        out |= STATISTICS;
    }
    if units > 0 && zero_lo * 2 > units {
        out |= REVERSE_STATISTICS;
    }
    let out = out & want;
    if !result.is_null() {
        unsafe { *result = out };
    }
    (out & (SIGNATURE | STATISTICS | ASCII16) != 0 && out & (ODD_LENGTH | REVERSE_SIGNATURE) == 0)
        as i32
}

/// Get{Thread,User,System,Process}PreferredUILanguages: one language, en-US.
extern "win64" fn get_preferred_ui_languages(
    flags: u32,
    num: *mut u32,
    buf: *mut u16,
    cch: *mut u32,
) -> i32 {
    if cch.is_null() {
        return fail(ERROR_INVALID_PARAMETER, 0);
    }
    let lang: &[u16] = if flags & 0x4 != 0 {
        &[b'0' as u16, b'4' as u16, b'0' as u16, b'9' as u16, 0, 0] // MUI_LANGUAGE_ID
    } else {
        &[
            b'e' as u16,
            b'n' as u16,
            b'-' as u16,
            b'U' as u16,
            b'S' as u16,
            0,
            0,
        ]
    };
    unsafe {
        if !num.is_null() {
            *num = 1;
        }
        if !buf.is_null() {
            if (*cch as usize) < lang.len() {
                *cch = lang.len() as u32;
                return fail(ERROR_INSUFFICIENT_BUFFER, 0);
            }
            core::ptr::copy_nonoverlapping(lang.as_ptr(), buf, lang.len());
        }
        *cch = lang.len() as u32;
    }
    1
}

extern "win64" fn set_thread_preferred_ui_languages(
    _flags: u32,
    _langs: *const u16,
    num: *mut u32,
) -> i32 {
    if !num.is_null() {
        unsafe { *num = 1 };
    }
    1
}

/// ApiSetQueryApiSetPresence: an API set "exists" when peloader provides that DLL.
extern "win64" fn api_set_query_api_set_presence(name: *const u8, present: *mut u8) -> u32 {
    if name.is_null() || present.is_null() {
        return 0xC000_000D; // STATUS_INVALID_PARAMETER
    }
    unsafe {
        let len = core::ptr::read_unaligned(name as *const u16) as usize / 2;
        let buf = core::ptr::read_unaligned(name.add(8) as *const *const u16);
        let s = if buf.is_null() {
            String::new()
        } else {
            String::from_utf16_lossy(core::slice::from_raw_parts(buf, len))
        };
        *present = (crate::win32::dll_kind(&s) != crate::win32::DllKind::None) as u8;
    }
    0
}

extern "win64" fn get_tick_count() -> u32 {
    start_instant().elapsed().as_millis() as u32
}

extern "win64" fn get_tick_count64() -> u64 {
    start_instant().elapsed().as_millis() as u64
}

extern "win64" fn query_performance_counter(out: *mut i64) -> i32 {
    unsafe { put(out, start_instant().elapsed().as_nanos() as i64 / 100) };
    1
}

extern "win64" fn query_performance_frequency(out: *mut i64) -> i32 {
    unsafe { put(out, 10_000_000) };
    1
}

extern "win64" fn query_unbiased_interrupt_time(out: *mut u64) -> i32 {
    unsafe { put(out, start_instant().elapsed().as_nanos() as u64 / 100) };
    1
}

extern "win64" fn get_system_time_as_file_time(out: *mut u64) {
    unsafe { put(out, filetime_now()) };
}

/// Days since 1970-01-01 -> (year, month, day), proleptic Gregorian.
pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

pub fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// FILETIME -> SYSTEMTIME fields.
pub fn filetime_to_systemtime(ft: u64) -> [u16; 8] {
    let units = ft as i128 - FILETIME_UNIX_EPOCH as i128;
    let secs = units.div_euclid(10_000_000) as i64;
    let ms = (units.rem_euclid(10_000_000) / 10_000) as u16;
    let days = secs.div_euclid(86_400);
    let sod = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    let dow = (days + 4).rem_euclid(7) as u16; // 1970-01-01 was a Thursday
    [
        y as u16,
        m as u16,
        dow,
        d as u16,
        (sod / 3600) as u16,
        (sod % 3600 / 60) as u16,
        (sod % 60) as u16,
        ms,
    ]
}

pub fn systemtime_to_filetime(st: &[u16; 8]) -> Option<u64> {
    if st[1] == 0
        || st[1] > 12
        || st[3] == 0
        || st[3] > 31
        || st[4] > 23
        || st[5] > 59
        || st[6] > 59
    {
        return None;
    }
    let days = days_from_civil(st[0] as i64, st[1] as u32, st[3] as u32);
    let secs = days * 86_400 + st[4] as i64 * 3600 + st[5] as i64 * 60 + st[6] as i64;
    let units = secs as i128 * 10_000_000 + st[7] as i128 * 10_000 + FILETIME_UNIX_EPOCH as i128;
    if units < 0 {
        None
    } else {
        Some(units as u64)
    }
}

/// Seconds east of UTC for the local time zone at `unix_secs`.
pub fn local_offset_secs(unix_secs: i64) -> i64 {
    let mut tm = sys::Tm::zeroed();
    unsafe {
        if sys::localtime_r(&unix_secs, &mut tm).is_null() {
            return 0;
        }
    }
    tm.tm_gmtoff
}

unsafe fn write_systemtime(out: *mut u16, st: [u16; 8]) {
    if !out.is_null() {
        core::ptr::copy_nonoverlapping(st.as_ptr(), out, 8);
    }
}

unsafe fn read_systemtime(p: *const u16) -> [u16; 8] {
    let mut st = [0u16; 8];
    core::ptr::copy_nonoverlapping(p, st.as_mut_ptr(), 8);
    st
}

extern "win64" fn get_system_time(out: *mut u16) {
    unsafe { write_systemtime(out, filetime_to_systemtime(filetime_now())) };
}

fn local_filetime(utc: u64) -> u64 {
    let unix = (utc as i64 - FILETIME_UNIX_EPOCH as i64) / 10_000_000;
    (utc as i64 + local_offset_secs(unix) * 10_000_000) as u64
}

extern "win64" fn get_local_time(out: *mut u16) {
    unsafe { write_systemtime(out, filetime_to_systemtime(local_filetime(filetime_now()))) };
}

extern "win64" fn set_time_denied(_st: *const u16) -> i32 {
    fail(ERROR_PRIVILEGE_NOT_HELD, 0)
}

extern "win64" fn file_time_to_system_time(ft: *const u64, st: *mut u16) -> i32 {
    if ft.is_null() || st.is_null() {
        return fail(ERROR_INVALID_PARAMETER, 0);
    }
    unsafe { write_systemtime(st, filetime_to_systemtime(core::ptr::read_unaligned(ft))) };
    1
}

extern "win64" fn system_time_to_file_time(st: *const u16, ft: *mut u64) -> i32 {
    if st.is_null() || ft.is_null() {
        return fail(ERROR_INVALID_PARAMETER, 0);
    }
    match systemtime_to_filetime(&unsafe { read_systemtime(st) }) {
        Some(v) => {
            unsafe { put(ft, v) };
            1
        }
        None => fail(ERROR_INVALID_PARAMETER, 0),
    }
}

extern "win64" fn file_time_to_local_file_time(ft: *const u64, local: *mut u64) -> i32 {
    if ft.is_null() || local.is_null() {
        return fail(ERROR_INVALID_PARAMETER, 0);
    }
    unsafe { put(local, local_filetime(core::ptr::read_unaligned(ft))) };
    1
}

extern "win64" fn local_file_time_to_file_time(local: *const u64, ft: *mut u64) -> i32 {
    if ft.is_null() || local.is_null() {
        return fail(ERROR_INVALID_PARAMETER, 0);
    }
    let l = unsafe { core::ptr::read_unaligned(local) };
    let unix = (l as i64 - FILETIME_UNIX_EPOCH as i64) / 10_000_000;
    unsafe { put(ft, (l as i64 - local_offset_secs(unix) * 10_000_000) as u64) };
    1
}

extern "win64" fn system_time_to_tz_local(
    _tz: *const c_void,
    utc: *const u16,
    local: *mut u16,
) -> i32 {
    if utc.is_null() || local.is_null() {
        return fail(ERROR_INVALID_PARAMETER, 0);
    }
    match systemtime_to_filetime(&unsafe { read_systemtime(utc) }) {
        Some(ft) => {
            unsafe { write_systemtime(local, filetime_to_systemtime(local_filetime(ft))) };
            1
        }
        None => fail(ERROR_INVALID_PARAMETER, 0),
    }
}

extern "win64" fn tz_local_to_system_time(
    _tz: *const c_void,
    local: *const u16,
    utc: *mut u16,
) -> i32 {
    if utc.is_null() || local.is_null() {
        return fail(ERROR_INVALID_PARAMETER, 0);
    }
    match systemtime_to_filetime(&unsafe { read_systemtime(local) }) {
        Some(l) => {
            let unix = (l as i64 - FILETIME_UNIX_EPOCH as i64) / 10_000_000;
            let ft = (l as i64 - local_offset_secs(unix) * 10_000_000) as u64;
            unsafe { write_systemtime(utc, filetime_to_systemtime(ft)) };
            1
        }
        None => fail(ERROR_INVALID_PARAMETER, 0),
    }
}

extern "win64" fn get_time_zone_information(tzi: *mut u8) -> u32 {
    if tzi.is_null() {
        return fail(ERROR_INVALID_PARAMETER, 0xFFFF_FFFF);
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;
    let bias = -(local_offset_secs(now) / 60) as i32;
    unsafe {
        core::ptr::write_bytes(tzi, 0, 172);
        put(tzi as *mut i32, bias);
        for (i, ch) in "Local Time".encode_utf16().enumerate() {
            put(tzi.add(4 + i * 2) as *mut u16, ch);
            put(tzi.add(88 + i * 2) as *mut u16, ch);
        }
    }
    0 // TIME_ZONE_ID_UNKNOWN (no DST rules exposed)
}

extern "win64" fn get_dynamic_time_zone_information(tzi: *mut u8) -> u32 {
    if !tzi.is_null() {
        unsafe { core::ptr::write_bytes(tzi, 0, 432) };
    }
    get_time_zone_information(tzi)
}

extern "win64" fn compare_file_time(a: *const u64, b: *const u64) -> i32 {
    let (x, y) = unsafe { (core::ptr::read_unaligned(a), core::ptr::read_unaligned(b)) };
    match x.cmp(&y) {
        std::cmp::Ordering::Less => -1,
        std::cmp::Ordering::Equal => 0,
        std::cmp::Ordering::Greater => 1,
    }
}

fn hostname() -> String {
    let mut buf = [0u8; 256];
    unsafe {
        if sys::gethostname(buf.as_mut_ptr() as *mut c_char, buf.len()) != 0 {
            return "SEAL-LINUX".into();
        }
    }
    let end = buf.iter().position(|b| *b == 0).unwrap_or(buf.len());
    String::from_utf8_lossy(&buf[..end]).to_uppercase()
}

extern "win64" fn get_computer_name_a(buf: *mut c_char, size: *mut u32) -> i32 {
    if size.is_null() {
        return fail(ERROR_INVALID_PARAMETER, 0);
    }
    let n = unsafe { copy_out_ansi(&hostname(), buf, *size) };
    unsafe {
        if n >= *size {
            *size = n;
            return fail(ERROR_INSUFFICIENT_BUFFER, 0);
        }
        *size = n;
    }
    1
}

extern "win64" fn get_computer_name_w(buf: *mut u16, size: *mut u32) -> i32 {
    if size.is_null() {
        return fail(ERROR_INVALID_PARAMETER, 0);
    }
    let n = unsafe { copy_out_wide(&hostname(), buf, *size) };
    unsafe {
        if n >= *size {
            *size = n;
            return fail(ERROR_INSUFFICIENT_BUFFER, 0);
        }
        *size = n;
    }
    1
}

extern "win64" fn get_computer_name_ex_w(_fmt: u32, buf: *mut u16, size: *mut u32) -> i32 {
    get_computer_name_w(buf, size)
}

extern "win64" fn get_computer_name_ex_a(_fmt: u32, buf: *mut c_char, size: *mut u32) -> i32 {
    get_computer_name_a(buf, size)
}

extern "win64" fn get_system_directory_a(buf: *mut c_char, size: u32) -> u32 {
    unsafe { copy_out_ansi("C:\\windows\\system32", buf, size) }
}

extern "win64" fn get_system_directory_w(buf: *mut u16, size: u32) -> u32 {
    unsafe { copy_out_wide("C:\\windows\\system32", buf, size) }
}

extern "win64" fn get_windows_directory_a(buf: *mut c_char, size: u32) -> u32 {
    unsafe { copy_out_ansi("C:\\windows", buf, size) }
}

extern "win64" fn get_windows_directory_w(buf: *mut u16, size: u32) -> u32 {
    unsafe { copy_out_wide("C:\\windows", buf, size) }
}

extern "win64" fn global_memory_status_ex(p: *mut u8) -> i32 {
    if p.is_null() {
        return fail(ERROR_INVALID_PARAMETER, 0);
    }
    let pages = unsafe { sys::sysconf(sys::SC_PHYS_PAGES) }.max(1) as u64;
    let avail = unsafe { sys::sysconf(sys::SC_AVPHYS_PAGES) }.max(0) as u64;
    let total = pages * 4096;
    let free = avail * 4096;
    unsafe {
        put(
            p.add(4) as *mut u32,
            (100 - free * 100 / total.max(1)) as u32,
        );
        put(p.add(8) as *mut u64, total);
        put(p.add(16) as *mut u64, free);
        put(p.add(24) as *mut u64, total);
        put(p.add(32) as *mut u64, free);
        put(p.add(40) as *mut u64, 0x7FFF_FFFE_0000);
        put(p.add(48) as *mut u64, 0x7FFF_0000_0000);
        put(p.add(56) as *mut u64, 0);
    }
    1
}

extern "win64" fn global_memory_status(p: *mut u8) {
    if p.is_null() {
        return;
    }
    let mut ex = [0u8; 64];
    ex[0] = 64;
    global_memory_status_ex(ex.as_mut_ptr());
    unsafe {
        put(
            p.add(4) as *mut u32,
            u32::from_le_bytes(ex[4..8].try_into().unwrap()),
        );
        for (i, off) in [8usize, 16, 24, 32, 40, 48].iter().enumerate() {
            let v = u64::from_le_bytes(ex[*off..*off + 8].try_into().unwrap());
            put(p.add(8 + i * 8) as *mut usize, v as usize);
        }
    }
}

extern "win64" fn beep(_freq: u32, _dur: u32) -> i32 {
    print!("\x07");
    1
}

extern "win64" fn get_current_package_id(_len: *mut u32, _buf: *mut u8) -> u32 {
    APPMODEL_ERROR_NO_PACKAGE
}

extern "win64" fn app_policy_get_process_termination_method(
    _token: usize,
    policy: *mut u32,
) -> u32 {
    unsafe { put(policy, 0) }; // AppPolicyProcessTerminationMethod_ExitProcess
    0
}

extern "win64" fn get_large_page_minimum() -> usize {
    0
}

// ---------------------------------------------------------------------------
// Pointer encoding, misc
// ---------------------------------------------------------------------------

extern "win64" fn identity_pointer(p: usize) -> usize {
    p
}

// ---------------------------------------------------------------------------
// Memory
// ---------------------------------------------------------------------------

const MEM_COMMIT: u32 = 0x1000;
const MEM_RESERVE: u32 = 0x2000;
const MEM_DECOMMIT: u32 = 0x4000;
const MEM_RELEASE: u32 = 0x8000;
const MEM_FREE: u32 = 0x10000;
const MEM_PRIVATE: u32 = 0x20000;
const MEM_MAPPED: u32 = 0x40000;
const MEM_IMAGE: u32 = 0x1000000;

pub const PAGE_NOACCESS: u32 = 0x01;
pub const PAGE_READONLY: u32 = 0x02;
pub const PAGE_READWRITE: u32 = 0x04;
pub const PAGE_WRITECOPY: u32 = 0x08;
pub const PAGE_EXECUTE: u32 = 0x10;
pub const PAGE_EXECUTE_READ: u32 = 0x20;
pub const PAGE_EXECUTE_READWRITE: u32 = 0x40;
pub const PAGE_EXECUTE_WRITECOPY: u32 = 0x80;

pub fn win_prot_to_unix(protect: u32) -> i32 {
    match protect & 0xFF {
        PAGE_NOACCESS => sys::PROT_NONE,
        PAGE_READONLY => sys::PROT_READ,
        PAGE_READWRITE | PAGE_WRITECOPY => sys::PROT_READ | sys::PROT_WRITE,
        PAGE_EXECUTE => sys::PROT_EXEC | sys::PROT_READ,
        PAGE_EXECUTE_READ => sys::PROT_READ | sys::PROT_EXEC,
        PAGE_EXECUTE_READWRITE | PAGE_EXECUTE_WRITECOPY => {
            sys::PROT_READ | sys::PROT_WRITE | sys::PROT_EXEC
        }
        _ => sys::PROT_READ | sys::PROT_WRITE,
    }
}

fn unix_prot_to_win(r: bool, w: bool, x: bool) -> u32 {
    match (r, w, x) {
        (false, false, false) => PAGE_NOACCESS,
        (_, false, false) => PAGE_READONLY,
        (_, true, false) => PAGE_READWRITE,
        (_, false, true) => PAGE_EXECUTE_READ,
        (_, true, true) => PAGE_EXECUTE_READWRITE,
    }
}

/// Reserved regions created by VirtualAlloc: base -> size.
static REGIONS: Mutex<Option<HashMap<usize, usize>>> = Mutex::new(None);

fn region_containing(addr: usize) -> Option<(usize, usize)> {
    let g = REGIONS.lock().unwrap();
    g.as_ref()?
        .iter()
        .find(|(b, s)| addr >= **b && addr < **b + **s)
        .map(|(b, s)| (*b, *s))
}

extern "win64" fn virtual_alloc(
    addr: *mut c_void,
    size: usize,
    alloc_type: u32,
    protect: u32,
) -> *mut c_void {
    if size == 0 {
        return fail(ERROR_INVALID_PARAMETER, core::ptr::null_mut());
    }
    let prot = win_prot_to_unix(protect);
    let a = addr as usize;
    // Committing pages inside an existing reservation.
    if a != 0 {
        if let Some((base, rsize)) = region_containing(a) {
            let start = a & !0xFFF;
            let end = ((a + size + 0xFFF) & !0xFFF).min(base + rsize);
            let rc = unsafe { sys::mprotect(start as *mut c_void, end - start, prot) };
            return if rc == 0 {
                start as *mut c_void
            } else {
                fail(ERROR_INVALID_PARAMETER, core::ptr::null_mut())
            };
        }
    }
    let len = (size + 0xFFF) & !0xFFF;
    let map_prot = if alloc_type & MEM_COMMIT != 0 {
        prot
    } else {
        sys::PROT_NONE
    };
    let mut flags = sys::MAP_PRIVATE | sys::MAP_ANONYMOUS | sys::MAP_NORESERVE;
    if a != 0 {
        flags |= sys::MAP_FIXED_NOREPLACE;
    }
    let mut p = unsafe { sys::mmap((a & !0xFFFF) as *mut c_void, len, map_prot, flags, -1, 0) };
    if p == sys::map_failed() && a != 0 {
        return fail(ERROR_INVALID_PARAMETER, core::ptr::null_mut());
    }
    if p == sys::map_failed() {
        p = core::ptr::null_mut();
    }
    if p.is_null() {
        return fail(ERROR_NOT_ENOUGH_MEMORY, core::ptr::null_mut());
    }
    REGIONS.lock().unwrap().get_map().insert(p as usize, len);
    trace(|| {
        format!(
            "VirtualAlloc(0x{:x}, {}, 0x{:x}, 0x{:x}) -> {:p}",
            a, size, alloc_type, protect, p
        )
    });
    p
}

extern "win64" fn virtual_free(addr: *mut c_void, size: usize, free_type: u32) -> i32 {
    if addr.is_null() {
        return fail(ERROR_INVALID_PARAMETER, 0);
    }
    let a = addr as usize;
    if free_type & MEM_RELEASE != 0 {
        let len = REGIONS.lock().unwrap().get_map().remove(&a);
        let len = match len {
            Some(l) => l,
            None => return fail(ERROR_INVALID_PARAMETER, 0),
        };
        return (unsafe { sys::munmap(addr, len) } == 0) as i32;
    }
    if free_type & MEM_DECOMMIT != 0 {
        let len = if size == 0 {
            region_containing(a).map(|(b, s)| b + s - a).unwrap_or(0)
        } else {
            (size + 0xFFF) & !0xFFF
        };
        unsafe {
            sys::madvise(addr, len, sys::MADV_DONTNEED);
            sys::mprotect(addr, len, sys::PROT_NONE);
        }
        return 1;
    }
    fail(ERROR_INVALID_PARAMETER, 0)
}

/// One line of /proc/self/maps: (start, end, r, w, x, backed-by-file).
fn find_mapping(addr: usize) -> Option<(usize, usize, bool, bool, bool, bool)> {
    let maps = std::fs::read_to_string("/proc/self/maps").ok()?;
    for line in maps.lines() {
        let mut parts = line.split_whitespace();
        let range = parts.next()?;
        let perms = parts.next()?;
        let (s, e) = range.split_once('-')?;
        let s = usize::from_str_radix(s, 16).ok()?;
        let e = usize::from_str_radix(e, 16).ok()?;
        if addr >= s && addr < e {
            let inode = line.split_whitespace().nth(4).unwrap_or("0");
            let p = perms.as_bytes();
            return Some((s, e, p[0] == b'r', p[1] == b'w', p[2] == b'x', inode != "0"));
        }
    }
    None
}

extern "win64" fn virtual_protect(
    addr: *mut c_void,
    size: usize,
    new_prot: u32,
    old: *mut u32,
) -> i32 {
    let a = addr as usize;
    let start = a & !0xFFF;
    let end = (a + size.max(1) + 0xFFF) & !0xFFF;
    let prev = find_mapping(a)
        .map(|(_, _, r, w, x, _)| unix_prot_to_win(r, w, x))
        .unwrap_or(PAGE_READWRITE);
    let rc = unsafe {
        sys::mprotect(
            start as *mut c_void,
            end - start,
            win_prot_to_unix(new_prot),
        )
    };
    if rc != 0 {
        return fail(ERROR_INVALID_PARAMETER, 0);
    }
    unsafe { put(old, prev) };
    1
}

extern "win64" fn virtual_query(addr: *const c_void, mbi: *mut u8, len: usize) -> usize {
    if mbi.is_null() || len < 48 {
        return fail(ERROR_INSUFFICIENT_BUFFER, 0);
    }
    let a = addr as usize;
    let page = a & !0xFFF;
    unsafe { core::ptr::write_bytes(mbi, 0, 48) };
    match find_mapping(a) {
        Some((s, e, r, w, x, file)) => {
            let prot = unix_prot_to_win(r, w, x);
            let alloc_base = loader::module_base_for_address(a)
                .or_else(|| region_containing(a).map(|(b, _)| b))
                .unwrap_or(s);
            let is_image = loader::module_base_for_address(a).is_some();
            unsafe {
                put(mbi as *mut usize, page);
                put(mbi.add(8) as *mut usize, alloc_base);
                put(mbi.add(16) as *mut u32, PAGE_EXECUTE_READWRITE);
                put(mbi.add(24) as *mut usize, e - page);
                put(
                    mbi.add(32) as *mut u32,
                    if prot == PAGE_NOACCESS && !is_image {
                        MEM_RESERVE
                    } else {
                        MEM_COMMIT
                    },
                );
                put(mbi.add(36) as *mut u32, prot);
                put(
                    mbi.add(40) as *mut u32,
                    if is_image {
                        MEM_IMAGE
                    } else if file {
                        MEM_MAPPED
                    } else {
                        MEM_PRIVATE
                    },
                );
            }
        }
        None => unsafe {
            put(mbi as *mut usize, page);
            put(mbi.add(24) as *mut usize, 0x1000);
            put(mbi.add(32) as *mut u32, MEM_FREE);
            put(mbi.add(36) as *mut u32, PAGE_NOACCESS);
        },
    }
    48
}

extern "win64" fn flush_instruction_cache(_p: usize, _a: usize, _s: usize) -> i32 {
    1
}

// --- Heaps --------------------------------------------------------------------

const HEAP_ZERO_MEMORY: u32 = 0x8;
const HEAP_REALLOC_IN_PLACE_ONLY: u32 = 0x10;
static NEXT_HEAP: AtomicUsize = AtomicUsize::new(nt::PROCESS_HEAP + 0x1000);

extern "win64" fn get_process_heap() -> usize {
    nt::PROCESS_HEAP
}

extern "win64" fn get_process_heaps(n: u32, out: *mut usize) -> u32 {
    if n >= 1 && !out.is_null() {
        unsafe { *out = nt::PROCESS_HEAP };
    }
    1
}

extern "win64" fn heap_create(_opts: u32, _init: usize, _max: usize) -> usize {
    NEXT_HEAP.fetch_add(0x1000, Ordering::Relaxed)
}

pub extern "win64" fn heap_alloc(_heap: usize, flags: u32, bytes: usize) -> *mut c_void {
    let size = bytes.max(1);
    let p = unsafe {
        if flags & HEAP_ZERO_MEMORY != 0 {
            sys::calloc(1, size)
        } else {
            sys::malloc(size)
        }
    };
    if p.is_null() {
        nt::set_last_error(ERROR_NOT_ENOUGH_MEMORY);
    }
    p
}

pub extern "win64" fn heap_re_alloc(
    heap: usize,
    flags: u32,
    mem: *mut c_void,
    bytes: usize,
) -> *mut c_void {
    if mem.is_null() {
        return heap_alloc(heap, flags, bytes);
    }
    if flags & HEAP_REALLOC_IN_PLACE_ONLY != 0 {
        let cur = unsafe { sys::malloc_usable_size(mem) };
        return if bytes <= cur {
            mem
        } else {
            fail(ERROR_NOT_ENOUGH_MEMORY, core::ptr::null_mut())
        };
    }
    let old = unsafe { sys::malloc_usable_size(mem) };
    let p = unsafe { sys::realloc(mem, bytes.max(1)) };
    if p.is_null() {
        return fail(ERROR_NOT_ENOUGH_MEMORY, core::ptr::null_mut());
    }
    if flags & HEAP_ZERO_MEMORY != 0 && bytes > old {
        unsafe { core::ptr::write_bytes((p as *mut u8).add(old), 0, bytes - old) };
    }
    p
}

pub extern "win64" fn heap_free(_heap: usize, _flags: u32, mem: *mut c_void) -> i32 {
    if !mem.is_null() {
        unsafe { sys::free(mem) };
    }
    1
}

pub extern "win64" fn heap_size(_heap: usize, _flags: u32, mem: *const c_void) -> usize {
    if mem.is_null() {
        return usize::MAX;
    }
    unsafe { sys::malloc_usable_size(mem as *mut c_void) }
}

extern "win64" fn heap_compact(_heap: usize, _flags: u32) -> usize {
    0
}

extern "win64" fn heap_walk(_heap: usize, _entry: *mut c_void) -> i32 {
    fail(ERROR_NO_MORE_ITEMS, 0)
}

extern "win64" fn heap_query_information(
    _heap: usize,
    class: u32,
    info: *mut u32,
    len: usize,
    ret_len: *mut usize,
) -> i32 {
    if class == 0 && len >= 4 {
        unsafe {
            put(info, 2); // low-fragmentation heap
            put(ret_len, 4);
        }
        return 1;
    }
    fail(ERROR_INVALID_PARAMETER, 0)
}

const LMEM_ZEROINIT: u32 = 0x40;

extern "win64" fn local_alloc(flags: u32, bytes: usize) -> *mut c_void {
    heap_alloc(
        0,
        if flags & LMEM_ZEROINIT != 0 {
            HEAP_ZERO_MEMORY
        } else {
            0
        },
        bytes,
    )
}

extern "win64" fn local_re_alloc(mem: *mut c_void, bytes: usize, flags: u32) -> *mut c_void {
    heap_re_alloc(
        0,
        if flags & LMEM_ZEROINIT != 0 {
            HEAP_ZERO_MEMORY
        } else {
            0
        },
        mem,
        bytes,
    )
}

extern "win64" fn local_free(mem: *mut c_void) -> *mut c_void {
    heap_free(0, 0, mem);
    core::ptr::null_mut()
}

extern "win64" fn local_size(mem: *const c_void) -> usize {
    heap_size(0, 0, mem)
}

extern "win64" fn local_lock(mem: *mut c_void) -> *mut c_void {
    mem
}

extern "win64" fn local_unlock(_mem: *mut c_void) -> i32 {
    1
}

// ---------------------------------------------------------------------------
// Synchronization
// ---------------------------------------------------------------------------

/// A re-entrant lock backing one CRITICAL_SECTION (keyed by its address).
struct ReLock {
    state: Mutex<(u32, u32)>, // (owner tid, recursion)
    cond: Condvar,
}

fn cs_locks() -> &'static Mutex<HashMap<usize, Arc<ReLock>>> {
    static M: OnceLock<Mutex<HashMap<usize, Arc<ReLock>>>> = OnceLock::new();
    M.get_or_init(|| Mutex::new(HashMap::new()))
}

fn cs_lock(cs: usize) -> Arc<ReLock> {
    cs_locks()
        .lock()
        .unwrap()
        .entry(cs)
        .or_insert_with(|| {
            Arc::new(ReLock {
                state: Mutex::new((0, 0)),
                cond: Condvar::new(),
            })
        })
        .clone()
}

unsafe fn cs_publish(cs: usize, owner: u32, recursion: u32) {
    // RecursionCount @12, OwningThread @16 (some programs read these)
    put((cs + 12) as *mut i32, recursion as i32);
    put((cs + 16) as *mut usize, owner as usize);
    put((cs + 8) as *mut i32, if owner == 0 { -1 } else { 0 });
}

const CRITICAL_SECTION_NO_DEBUG_INFO: u32 = 0x0100_0000;

/// Sets up a CRITICAL_SECTION. Like Windows, a RTL_CRITICAL_SECTION_DEBUG block is
/// allocated unless the caller opts out (Wine-derived DLLs such as LiberNT's msvcrt
/// write a lock name into `DebugInfo->Spare[0]` right after initialization).
fn init_cs(cs: *mut u8, flags: u32) {
    if cs.is_null() {
        return;
    }
    unsafe {
        core::ptr::write_bytes(cs, 0, 40);
        put(cs.add(8) as *mut i32, -1);
        if flags & CRITICAL_SECTION_NO_DEBUG_INFO == 0 {
            let debug = sys::calloc(1, 64) as *mut u8;
            if !debug.is_null() {
                put(debug.add(8) as *mut usize, cs as usize); // CriticalSection
                put(cs as *mut usize, debug as usize); // DebugInfo
            }
        }
    }
    cs_locks().lock().unwrap().remove(&(cs as usize));
}

extern "win64" fn initialize_critical_section(cs: *mut u8) {
    init_cs(cs, 0);
}

extern "win64" fn initialize_critical_section_ex(cs: *mut u8, _spin: u32, flags: u32) -> i32 {
    init_cs(cs, flags);
    1
}

extern "win64" fn initialize_critical_section_and_spin_count(cs: *mut u8, _spin: u32) -> i32 {
    initialize_critical_section(cs);
    1
}

pub fn enter_cs(cs: usize, try_only: bool) -> bool {
    let l = cs_lock(cs);
    let tid = sys::gettid();
    let mut s = l.state.lock().unwrap();
    loop {
        if s.0 == 0 || s.0 == tid {
            s.0 = tid;
            s.1 += 1;
            unsafe { cs_publish(cs, tid, s.1) };
            return true;
        }
        if try_only {
            return false;
        }
        s = l.cond.wait(s).unwrap();
    }
}

/// Releases one level; returns the recursion count that was held before (for condvars).
pub fn leave_cs(cs: usize, fully: bool) -> u32 {
    let l = cs_lock(cs);
    let mut s = l.state.lock().unwrap();
    if s.0 != sys::gettid() || s.1 == 0 {
        return 0;
    }
    let held = s.1;
    s.1 = if fully { 0 } else { s.1 - 1 };
    if s.1 == 0 {
        s.0 = 0;
        l.cond.notify_one();
    }
    unsafe { cs_publish(cs, s.0, s.1) };
    held
}

extern "win64" fn enter_critical_section(cs: *mut u8) {
    if !cs.is_null() {
        enter_cs(cs as usize, false);
    }
}

extern "win64" fn try_enter_critical_section(cs: *mut u8) -> i32 {
    (!cs.is_null() && enter_cs(cs as usize, true)) as i32
}

extern "win64" fn leave_critical_section(cs: *mut u8) {
    if !cs.is_null() {
        leave_cs(cs as usize, false);
    }
}

extern "win64" fn delete_critical_section(cs: *mut u8) {
    if !cs.is_null() {
        cs_locks().lock().unwrap().remove(&(cs as usize));
    }
}

extern "win64" fn set_critical_section_spin_count(_cs: *mut u8, _spin: u32) -> u32 {
    0
}

// --- Events, mutexes, semaphores ---------------------------------------------

/// Named events, mutexes and semaphores, shared by every handle opened with that name.
type NamedObjects = HashMap<String, (WaitKind, Arc<Signal>)>;

fn named_objects() -> &'static Mutex<NamedObjects> {
    static M: OnceLock<Mutex<NamedObjects>> = OnceLock::new();
    M.get_or_init(|| Mutex::new(HashMap::new()))
}

fn create_waitable(
    kind: WaitKind,
    name: Option<String>,
    make: impl FnOnce() -> Arc<Signal>,
) -> usize {
    if let Some(n) = name.filter(|n| !n.is_empty()) {
        let mut objs = named_objects().lock().unwrap();
        if let Some((k, s)) = objs.get(&n) {
            nt::set_last_error(ERROR_ALREADY_EXISTS);
            return handles::insert(Obj::Waitable(*k, s.clone()));
        }
        let s = make();
        objs.insert(n, (kind, s.clone()));
        nt::set_last_error(0);
        return handles::insert(Obj::Waitable(kind, s));
    }
    nt::set_last_error(0);
    handles::insert(Obj::Waitable(kind, make()))
}

fn opt_name_a(p: *const c_char) -> Option<String> {
    if p.is_null() {
        None
    } else {
        Some(unsafe { ansi_ptr_to_string(p) })
    }
}

fn opt_name_w(p: *const u16) -> Option<String> {
    if p.is_null() {
        None
    } else {
        Some(unsafe { wide_ptr_to_string(p) })
    }
}

extern "win64" fn create_event_a(
    _sa: *mut c_void,
    manual: i32,
    initial: i32,
    name: *const c_char,
) -> usize {
    create_waitable(WaitKind::Event, opt_name_a(name), || {
        Signal::new(initial != 0, manual != 0)
    })
}

extern "win64" fn create_event_w(
    _sa: *mut c_void,
    manual: i32,
    initial: i32,
    name: *const u16,
) -> usize {
    create_waitable(WaitKind::Event, opt_name_w(name), || {
        Signal::new(initial != 0, manual != 0)
    })
}

extern "win64" fn create_event_ex_w(
    _sa: *mut c_void,
    name: *const u16,
    flags: u32,
    _access: u32,
) -> usize {
    // CREATE_EVENT_MANUAL_RESET = 1, CREATE_EVENT_INITIAL_SET = 2
    create_waitable(WaitKind::Event, opt_name_w(name), || {
        Signal::new(flags & 2 != 0, flags & 1 != 0)
    })
}

extern "win64" fn create_event_ex_a(
    _sa: *mut c_void,
    name: *const c_char,
    flags: u32,
    _access: u32,
) -> usize {
    create_waitable(WaitKind::Event, opt_name_a(name), || {
        Signal::new(flags & 2 != 0, flags & 1 != 0)
    })
}

fn open_named(name: Option<String>) -> usize {
    let objs = named_objects().lock().unwrap();
    match name.and_then(|n| objs.get(&n).cloned()) {
        Some((k, s)) => {
            drop(objs);
            handles::insert(Obj::Waitable(k, s))
        }
        None => fail(ERROR_FILE_NOT_FOUND, 0),
    }
}

extern "win64" fn open_event_a(_access: u32, _inherit: i32, name: *const c_char) -> usize {
    open_named(opt_name_a(name))
}

extern "win64" fn open_event_w(_access: u32, _inherit: i32, name: *const u16) -> usize {
    open_named(opt_name_w(name))
}

fn set_signal(h: usize, value: bool, pulse: bool) -> i32 {
    match handles::waitable(h) {
        Some((WaitKind::Event, sig)) => {
            let mut s = sig.state.lock().unwrap();
            s.signaled = value;
            if value {
                if s.manual_reset {
                    sig.cond.notify_all();
                } else {
                    sig.cond.notify_one();
                }
            }
            if pulse {
                drop(s);
                std::thread::yield_now();
                sig.state.lock().unwrap().signaled = false;
            }
            1
        }
        _ => fail(ERROR_INVALID_HANDLE, 0),
    }
}

extern "win64" fn set_event(h: usize) -> i32 {
    set_signal(h, true, false)
}

extern "win64" fn reset_event(h: usize) -> i32 {
    set_signal(h, false, false)
}

extern "win64" fn pulse_event(h: usize) -> i32 {
    set_signal(h, true, true)
}

fn new_mutex(owned: bool) -> Arc<Signal> {
    let s = Signal::new(false, false);
    if owned {
        let mut st = s.state.lock().unwrap();
        st.owner = sys::gettid();
        st.recursion = 1;
    }
    s
}

extern "win64" fn create_mutex_a(_sa: *mut c_void, owned: i32, name: *const c_char) -> usize {
    create_waitable(WaitKind::Mutex, opt_name_a(name), || new_mutex(owned != 0))
}

extern "win64" fn create_mutex_w(_sa: *mut c_void, owned: i32, name: *const u16) -> usize {
    create_waitable(WaitKind::Mutex, opt_name_w(name), || new_mutex(owned != 0))
}

extern "win64" fn create_mutex_ex_w(
    _sa: *mut c_void,
    name: *const u16,
    flags: u32,
    _access: u32,
) -> usize {
    create_waitable(WaitKind::Mutex, opt_name_w(name), || {
        new_mutex(flags & 1 != 0)
    })
}

extern "win64" fn open_mutex_w(_access: u32, _inherit: i32, name: *const u16) -> usize {
    open_named(opt_name_w(name))
}

extern "win64" fn release_mutex(h: usize) -> i32 {
    match handles::waitable(h) {
        Some((WaitKind::Mutex, sig)) => {
            let mut s = sig.state.lock().unwrap();
            if s.owner != sys::gettid() {
                return fail(ERROR_NOT_OWNER, 0);
            }
            s.recursion -= 1;
            if s.recursion == 0 {
                s.owner = 0;
                sig.cond.notify_one();
            }
            1
        }
        _ => fail(ERROR_INVALID_HANDLE, 0),
    }
}

fn new_semaphore(initial: i32, max: i32) -> Arc<Signal> {
    let s = Signal::new(false, false);
    {
        let mut st = s.state.lock().unwrap();
        st.count = initial as i64;
        st.max = max as i64;
    }
    s
}

extern "win64" fn create_semaphore_a(
    _sa: *mut c_void,
    initial: i32,
    max: i32,
    name: *const c_char,
) -> usize {
    create_waitable(WaitKind::Semaphore, opt_name_a(name), || {
        new_semaphore(initial, max)
    })
}

extern "win64" fn create_semaphore_w(
    _sa: *mut c_void,
    initial: i32,
    max: i32,
    name: *const u16,
) -> usize {
    create_waitable(WaitKind::Semaphore, opt_name_w(name), || {
        new_semaphore(initial, max)
    })
}

extern "win64" fn create_semaphore_ex_w(
    _sa: *mut c_void,
    initial: i32,
    max: i32,
    name: *const u16,
    _f: u32,
    _a: u32,
) -> usize {
    create_waitable(WaitKind::Semaphore, opt_name_w(name), || {
        new_semaphore(initial, max)
    })
}

extern "win64" fn release_semaphore(h: usize, n: i32, prev: *mut i32) -> i32 {
    match handles::waitable(h) {
        Some((WaitKind::Semaphore, sig)) => {
            let mut s = sig.state.lock().unwrap();
            if s.count + n as i64 > s.max {
                return fail(298, 0); // ERROR_TOO_MANY_POSTS
            }
            unsafe { put(prev, s.count as i32) };
            s.count += n as i64;
            sig.cond.notify_all();
            1
        }
        _ => fail(ERROR_INVALID_HANDLE, 0),
    }
}

// --- SRW locks & condition variables (keyed by address) -----------------------

struct Srw {
    state: Mutex<(u32, bool)>, // (readers, writer)
    cond: Condvar,
}

fn srw(addr: usize) -> Arc<Srw> {
    static M: OnceLock<Mutex<HashMap<usize, Arc<Srw>>>> = OnceLock::new();
    M.get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap()
        .entry(addr)
        .or_insert_with(|| {
            Arc::new(Srw {
                state: Mutex::new((0, false)),
                cond: Condvar::new(),
            })
        })
        .clone()
}

extern "win64" fn initialize_srw_lock(p: *mut usize) {
    unsafe { put(p, 0) };
}

fn srw_acquire(addr: usize, exclusive: bool, try_only: bool) -> bool {
    let l = srw(addr);
    let mut s = l.state.lock().unwrap();
    loop {
        let ok = if exclusive { !s.1 && s.0 == 0 } else { !s.1 };
        if ok {
            if exclusive {
                s.1 = true;
            } else {
                s.0 += 1;
            }
            return true;
        }
        if try_only {
            return false;
        }
        s = l.cond.wait(s).unwrap();
    }
}

fn srw_release(addr: usize, exclusive: bool) {
    let l = srw(addr);
    let mut s = l.state.lock().unwrap();
    if exclusive {
        s.1 = false;
    } else if s.0 > 0 {
        s.0 -= 1;
    }
    l.cond.notify_all();
}

extern "win64" fn acquire_srw_exclusive(p: *mut usize) {
    srw_acquire(p as usize, true, false);
}

extern "win64" fn acquire_srw_shared(p: *mut usize) {
    srw_acquire(p as usize, false, false);
}

extern "win64" fn try_acquire_srw_exclusive(p: *mut usize) -> u8 {
    srw_acquire(p as usize, true, true) as u8
}

extern "win64" fn try_acquire_srw_shared(p: *mut usize) -> u8 {
    srw_acquire(p as usize, false, true) as u8
}

extern "win64" fn release_srw_exclusive(p: *mut usize) {
    srw_release(p as usize, true);
}

extern "win64" fn release_srw_shared(p: *mut usize) {
    srw_release(p as usize, false);
}

struct CondVar {
    gen: Mutex<u64>,
    cond: Condvar,
}

fn condvar(addr: usize) -> Arc<CondVar> {
    static M: OnceLock<Mutex<HashMap<usize, Arc<CondVar>>>> = OnceLock::new();
    M.get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap()
        .entry(addr)
        .or_insert_with(|| {
            Arc::new(CondVar {
                gen: Mutex::new(0),
                cond: Condvar::new(),
            })
        })
        .clone()
}

extern "win64" fn initialize_condition_variable(p: *mut usize) {
    unsafe { put(p, 0) };
}

fn cv_wait(cv: usize, ms: u32, release: impl FnOnce(), reacquire: impl FnOnce()) -> bool {
    let c = condvar(cv);
    let g = c.gen.lock().unwrap();
    let start_gen = *g;
    release();
    let mut timed_out = false;
    let mut g = g;
    if ms == INFINITE {
        while *g == start_gen {
            g = c.cond.wait(g).unwrap();
        }
    } else {
        let deadline = Instant::now() + Duration::from_millis(ms as u64);
        while *g == start_gen {
            let now = Instant::now();
            if now >= deadline {
                timed_out = true;
                break;
            }
            g = c.cond.wait_timeout(g, deadline - now).unwrap().0;
        }
    }
    drop(g);
    reacquire();
    !timed_out
}

extern "win64" fn sleep_condition_variable_cs(cv: *mut usize, cs: *mut u8, ms: u32) -> i32 {
    let cs = cs as usize;
    let held = std::cell::Cell::new(0u32);
    let ok = cv_wait(
        cv as usize,
        ms,
        || held.set(leave_cs(cs, true)),
        || {
            for _ in 0..held.get().max(1) {
                enter_cs(cs, false);
            }
        },
    );
    if ok {
        1
    } else {
        fail(ERROR_TIMEOUT, 0)
    }
}

extern "win64" fn sleep_condition_variable_srw(
    cv: *mut usize,
    lock: *mut usize,
    ms: u32,
    flags: u32,
) -> i32 {
    let shared = flags & 1 != 0; // CONDITION_VARIABLE_LOCKMODE_SHARED
    let l = lock as usize;
    let ok = cv_wait(
        cv as usize,
        ms,
        || srw_release(l, !shared),
        || {
            srw_acquire(l, !shared, false);
        },
    );
    if ok {
        1
    } else {
        fail(ERROR_TIMEOUT, 0)
    }
}

fn cv_wake(cv: usize, all: bool) {
    let c = condvar(cv);
    let mut g = c.gen.lock().unwrap();
    *g += 1;
    if all {
        c.cond.notify_all();
    } else {
        c.cond.notify_one();
    }
}

extern "win64" fn wake_condition_variable(cv: *mut usize) {
    cv_wake(cv as usize, false);
}

extern "win64" fn wake_all_condition_variable(cv: *mut usize) {
    cv_wake(cv as usize, true);
}

// --- WaitOnAddress -------------------------------------------------------------

extern "win64" fn wait_on_address(
    addr: *const u8,
    compare: *const u8,
    size: usize,
    ms: u32,
) -> i32 {
    let deadline = if ms == INFINITE {
        None
    } else {
        Some(Instant::now() + Duration::from_millis(ms as u64))
    };
    loop {
        let same = unsafe {
            core::slice::from_raw_parts(addr, size) == core::slice::from_raw_parts(compare, size)
        };
        if !same {
            return 1;
        }
        if let Some(d) = deadline {
            if Instant::now() >= d {
                return fail(ERROR_TIMEOUT, 0);
            }
        }
        std::thread::sleep(Duration::from_micros(200));
    }
}

extern "win64" fn wake_by_address(_addr: *const u8) {}

// --- One-time initialization ------------------------------------------------------

static INIT_ONCE_LOCK: Mutex<()> = Mutex::new(());

extern "win64" fn init_once_execute_once(
    once: *mut usize,
    func: usize,
    param: usize,
    ctx: *mut usize,
) -> i32 {
    if once.is_null() {
        return 0;
    }
    let _g = INIT_ONCE_LOCK.lock().unwrap();
    unsafe {
        if *once & 3 == 2 {
            put(ctx, *once & !3);
            return 1;
        }
        let f: extern "win64" fn(*mut usize, usize, *mut usize) -> i32 = core::mem::transmute(func);
        let mut out: usize = 0;
        let ok = f(once, param, &mut out);
        if ok != 0 {
            *once = (out & !3) | 2;
            put(ctx, out);
        }
        ok
    }
}

extern "win64" fn init_once_begin_initialize(
    once: *mut usize,
    _flags: u32,
    pending: *mut i32,
    ctx: *mut usize,
) -> i32 {
    unsafe {
        if *once & 3 == 2 {
            put(pending, 0);
            put(ctx, *once & !3);
        } else {
            put(pending, 1);
        }
    }
    1
}

extern "win64" fn init_once_complete(once: *mut usize, _flags: u32, ctx: usize) -> i32 {
    unsafe { *once = (ctx & !3) | 2 };
    1
}

// --- Interlocked singly linked lists -------------------------------------------

static SLIST_LOCK: Mutex<()> = Mutex::new(());

extern "win64" fn initialize_slist_head(head: *mut u64) {
    unsafe {
        put(head, 0);
        put(head.add(1), 0);
    }
}

extern "win64" fn interlocked_push_entry_slist(head: *mut usize, entry: *mut usize) -> usize {
    let _g = SLIST_LOCK.lock().unwrap();
    unsafe {
        let old = *head;
        *entry = old;
        *head = entry as usize;
        *head.add(1) += 1;
        old
    }
}

extern "win64" fn interlocked_pop_entry_slist(head: *mut usize) -> usize {
    let _g = SLIST_LOCK.lock().unwrap();
    unsafe {
        let first = *head;
        if first != 0 {
            *head = *(first as *const usize);
            *head.add(1) -= 1;
        }
        first
    }
}

extern "win64" fn interlocked_flush_slist(head: *mut usize) -> usize {
    let _g = SLIST_LOCK.lock().unwrap();
    unsafe {
        let first = *head;
        *head = 0;
        *head.add(1) = 0;
        first
    }
}

extern "win64" fn query_depth_slist(head: *const usize) -> u16 {
    unsafe { *head.add(1) as u16 }
}

// ---------------------------------------------------------------------------
// Environment & command line
// ---------------------------------------------------------------------------

fn env_block_wide() -> &'static Mutex<Vec<u16>> {
    static B: OnceLock<Mutex<Vec<u16>>> = OnceLock::new();
    B.get_or_init(|| Mutex::new(build_env_block_wide()))
}

pub fn build_env_block_wide() -> Vec<u16> {
    let mut vars: Vec<(String, String)> = std::env::vars().collect();
    vars.sort_by_key(|a| a.0.to_uppercase());
    let mut block = Vec::new();
    for (k, v) in vars {
        block.extend(format!("{}={}", k, v).encode_utf16());
        block.push(0);
    }
    block.push(0);
    block
}

/// The process environment block as UTF-16 (kept alive for PEB->ProcessParameters).
pub fn environment_block_ptr() -> usize {
    env_block_wide().lock().unwrap().as_ptr() as usize
}

extern "win64" fn get_environment_strings_w() -> *mut u16 {
    let block = build_env_block_wide();
    let p = heap_alloc(0, 0, block.len() * 2) as *mut u16;
    if !p.is_null() {
        unsafe { core::ptr::copy_nonoverlapping(block.as_ptr(), p, block.len()) };
    }
    p
}

extern "win64" fn get_environment_strings_a() -> *mut c_char {
    let mut block = Vec::new();
    let mut vars: Vec<(String, String)> = std::env::vars().collect();
    vars.sort_by_key(|a| a.0.to_uppercase());
    for (k, v) in vars {
        block.extend_from_slice(format!("{}={}", k, v).as_bytes());
        block.push(0);
    }
    block.push(0);
    let p = heap_alloc(0, 0, block.len()) as *mut c_char;
    if !p.is_null() {
        unsafe { core::ptr::copy_nonoverlapping(block.as_ptr() as *const c_char, p, block.len()) };
    }
    p
}

extern "win64" fn free_environment_strings(p: *mut c_void) -> i32 {
    heap_free(0, 0, p)
}

fn env_lookup(name: &str) -> Option<String> {
    std::env::var(name).ok().or_else(|| {
        let up = name.to_uppercase();
        std::env::vars()
            .find(|(k, _)| k.to_uppercase() == up)
            .map(|(_, v)| v)
    })
}

extern "win64" fn get_environment_variable_a(
    name: *const c_char,
    buf: *mut c_char,
    size: u32,
) -> u32 {
    let n = unsafe { ansi_ptr_to_string(name) };
    match env_lookup(&n) {
        Some(v) => unsafe { copy_out_ansi(&v, buf, size) },
        None => fail(ERROR_ENVVAR_NOT_FOUND, 0),
    }
}

extern "win64" fn get_environment_variable_w(name: *const u16, buf: *mut u16, size: u32) -> u32 {
    let n = unsafe { wide_ptr_to_string(name) };
    match env_lookup(&n) {
        Some(v) => unsafe { copy_out_wide(&v, buf, size) },
        None => fail(ERROR_ENVVAR_NOT_FOUND, 0),
    }
}

fn set_env(name: String, value: Option<String>) -> i32 {
    if name.is_empty() || name.contains('=') || name.contains('\0') {
        return fail(ERROR_INVALID_PARAMETER, 0);
    }
    match value {
        Some(v) => std::env::set_var(&name, v),
        None => std::env::remove_var(&name),
    }
    *env_block_wide().lock().unwrap() = build_env_block_wide();
    1
}

extern "win64" fn set_environment_variable_a(name: *const c_char, value: *const c_char) -> i32 {
    set_env(unsafe { ansi_ptr_to_string(name) }, opt_name_a(value))
}

extern "win64" fn set_environment_variable_w(name: *const u16, value: *const u16) -> i32 {
    set_env(unsafe { wide_ptr_to_string(name) }, opt_name_w(value))
}

pub fn expand_env(src: &str) -> String {
    let mut out = String::new();
    let mut rest = src;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('%') {
            Some(end) => {
                let name = &after[..end];
                match env_lookup(name) {
                    Some(v) if !name.is_empty() => out.push_str(&v),
                    _ => {
                        out.push('%');
                        out.push_str(name);
                        out.push('%');
                    }
                }
                rest = &after[end + 1..];
            }
            None => {
                out.push('%');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

extern "win64" fn expand_environment_strings_a(
    src: *const c_char,
    dst: *mut c_char,
    size: u32,
) -> u32 {
    let s = expand_env(&unsafe { ansi_ptr_to_string(src) });
    let need = s.len() as u32 + 1;
    if !dst.is_null() && need <= size {
        unsafe { copy_out_ansi(&s, dst, size) };
    }
    need
}

extern "win64" fn expand_environment_strings_w(src: *const u16, dst: *mut u16, size: u32) -> u32 {
    let s = expand_env(&unsafe { wide_ptr_to_string(src) });
    let need = s.encode_utf16().count() as u32 + 1;
    if !dst.is_null() && need <= size {
        unsafe { copy_out_wide(&s, dst, size) };
    }
    need
}

struct CmdLine {
    a: CString,
    w: Vec<u16>,
}

static CMDLINE: OnceLock<CmdLine> = OnceLock::new();

pub fn set_command_line(line: &str) {
    let _ = CMDLINE.set(CmdLine {
        a: CString::new(line.replace('\0', " ")).unwrap_or_default(),
        w: winpath::to_wide_nul(line),
    });
}

pub fn command_line() -> String {
    CMDLINE
        .get()
        .map(|c| c.a.to_string_lossy().into_owned())
        .unwrap_or_default()
}

extern "win64" fn get_command_line_a() -> *const c_char {
    CMDLINE.get().map(|c| c.a.as_ptr()).unwrap_or(c"".as_ptr())
}

extern "win64" fn get_command_line_w() -> *const u16 {
    static EMPTY: [u16; 1] = [0];
    CMDLINE
        .get()
        .map(|c| c.w.as_ptr())
        .unwrap_or(EMPTY.as_ptr())
}

unsafe fn fill_startup_info(p: *mut u8, wide: bool) {
    if p.is_null() {
        return;
    }
    core::ptr::write_bytes(p, 0, 104);
    put(p as *mut u32, 104);
    let _ = wide;
    put(p.add(80) as *mut usize, handles::std_handle(0));
    put(p.add(88) as *mut usize, handles::std_handle(1));
    put(p.add(96) as *mut usize, handles::std_handle(2));
}

extern "win64" fn get_startup_info_a(p: *mut u8) {
    unsafe { fill_startup_info(p, false) }
}

extern "win64" fn get_startup_info_w(p: *mut u8) {
    unsafe { fill_startup_info(p, true) }
}

// ---------------------------------------------------------------------------
// Modules
// ---------------------------------------------------------------------------

extern "win64" fn get_module_handle_a(name: *const c_char) -> usize {
    let n = opt_name_a(name);
    loader::get_module_handle(n.as_deref())
}

extern "win64" fn get_module_handle_w(name: *const u16) -> usize {
    let n = opt_name_w(name);
    loader::get_module_handle(n.as_deref())
}

const GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS: u32 = 0x4;

fn module_handle_ex(flags: u32, name: Option<String>, raw: usize, out: *mut usize) -> i32 {
    let h = if flags & GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS != 0 {
        loader::module_base_for_address(raw).unwrap_or(0)
    } else {
        loader::get_module_handle(name.as_deref())
    };
    unsafe { put(out, h) };
    if h == 0 {
        fail(ERROR_MOD_NOT_FOUND, 0)
    } else {
        1
    }
}

extern "win64" fn get_module_handle_ex_a(flags: u32, name: *const c_char, out: *mut usize) -> i32 {
    let n = if flags & GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS != 0 {
        None
    } else {
        opt_name_a(name)
    };
    module_handle_ex(flags, n, name as usize, out)
}

extern "win64" fn get_module_handle_ex_w(flags: u32, name: *const u16, out: *mut usize) -> i32 {
    let n = if flags & GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS != 0 {
        None
    } else {
        opt_name_w(name)
    };
    module_handle_ex(flags, n, name as usize, out)
}

extern "win64" fn get_module_file_name_a(module: usize, buf: *mut c_char, size: u32) -> u32 {
    match loader::module_file_name(module) {
        Some(p) => {
            let n = unsafe { copy_out_ansi(&p, buf, size) };
            if n >= size {
                if size > 0 && !buf.is_null() {
                    let b = p.as_bytes();
                    let m = (size - 1) as usize;
                    unsafe {
                        core::ptr::copy_nonoverlapping(
                            b.as_ptr() as *const c_char,
                            buf,
                            m.min(b.len()),
                        );
                        *buf.add(m.min(b.len())) = 0;
                    }
                }
                return fail(ERROR_INSUFFICIENT_BUFFER, size);
            }
            n
        }
        None => fail(ERROR_MOD_NOT_FOUND, 0),
    }
}

extern "win64" fn get_module_file_name_w(module: usize, buf: *mut u16, size: u32) -> u32 {
    match loader::module_file_name(module) {
        Some(p) => {
            let n = unsafe { copy_out_wide(&p, buf, size) };
            if n >= size {
                if size > 0 && !buf.is_null() {
                    let w: Vec<u16> = p.encode_utf16().collect();
                    let m = (size - 1) as usize;
                    unsafe {
                        core::ptr::copy_nonoverlapping(w.as_ptr(), buf, m.min(w.len()));
                        *buf.add(m.min(w.len())) = 0;
                    }
                }
                return fail(ERROR_INSUFFICIENT_BUFFER, size);
            }
            n
        }
        None => fail(ERROR_MOD_NOT_FOUND, 0),
    }
}

fn load_library(name: String) -> usize {
    trace(|| format!("LoadLibrary({:?})", name));
    match loader::load_library(&name) {
        Ok(base) => base,
        Err(e) => {
            trace(|| format!("LoadLibrary({:?}) failed: {}", name, e));
            fail(ERROR_MOD_NOT_FOUND, 0)
        }
    }
}

extern "win64" fn load_library_a(name: *const c_char) -> usize {
    if name.is_null() {
        return fail(ERROR_INVALID_PARAMETER, 0);
    }
    load_library(unsafe { ansi_ptr_to_string(name) })
}

extern "win64" fn load_library_w(name: *const u16) -> usize {
    if name.is_null() {
        return fail(ERROR_INVALID_PARAMETER, 0);
    }
    load_library(unsafe { wide_ptr_to_string(name) })
}

extern "win64" fn load_library_ex_a(name: *const c_char, _file: usize, _flags: u32) -> usize {
    load_library_a(name)
}

extern "win64" fn load_library_ex_w(name: *const u16, _file: usize, _flags: u32) -> usize {
    load_library_w(name)
}

extern "win64" fn get_proc_address(module: usize, name: *const c_char) -> usize {
    if module == 0 || name.is_null() {
        return fail(ERROR_INVALID_PARAMETER, 0);
    }
    let raw = name as usize;
    let addr = if raw <= 0xFFFF {
        loader::get_proc_address_ordinal(module, raw as u16)
    } else {
        let n = unsafe { ansi_ptr_to_string(name) };
        let a = loader::get_proc_address(module, &n);
        trace(|| {
            format!(
                "GetProcAddress(0x{:x}, {:?}) -> 0x{:x}",
                module,
                n,
                a.unwrap_or(0)
            )
        });
        a
    };
    match addr {
        Some(a) => a,
        None => fail(ERROR_PROC_NOT_FOUND, 0),
    }
}

extern "win64" fn free_library(_module: usize) -> i32 {
    1
}

extern "win64" fn free_library_and_exit_thread(_module: usize, code: u32) {
    exit_thread(code);
}

// ---------------------------------------------------------------------------
// String helpers exported by kernel32 (lstr*)
// ---------------------------------------------------------------------------

extern "win64" fn lstrlen_a(s: *const c_char) -> i32 {
    if s.is_null() {
        return 0;
    }
    unsafe { std::ffi::CStr::from_ptr(s).to_bytes().len() as i32 }
}

extern "win64" fn lstrlen_w(s: *const u16) -> i32 {
    if s.is_null() {
        return 0;
    }
    let mut n = 0;
    unsafe {
        while *s.add(n) != 0 {
            n += 1;
        }
    }
    n as i32
}

extern "win64" fn lstrcpy_a(dst: *mut c_char, src: *const c_char) -> *mut c_char {
    if dst.is_null() || src.is_null() {
        return core::ptr::null_mut();
    }
    let n = lstrlen_a(src) as usize;
    unsafe { core::ptr::copy(src, dst, n + 1) };
    dst
}

extern "win64" fn lstrcpy_w(dst: *mut u16, src: *const u16) -> *mut u16 {
    if dst.is_null() || src.is_null() {
        return core::ptr::null_mut();
    }
    let n = lstrlen_w(src) as usize;
    unsafe { core::ptr::copy(src, dst, n + 1) };
    dst
}

extern "win64" fn lstrcpyn_a(dst: *mut c_char, src: *const c_char, max: i32) -> *mut c_char {
    if dst.is_null() || src.is_null() || max <= 0 {
        return dst;
    }
    let n = (lstrlen_a(src) as usize).min(max as usize - 1);
    unsafe {
        core::ptr::copy(src, dst, n);
        *dst.add(n) = 0;
    }
    dst
}

extern "win64" fn lstrcpyn_w(dst: *mut u16, src: *const u16, max: i32) -> *mut u16 {
    if dst.is_null() || src.is_null() || max <= 0 {
        return dst;
    }
    let n = (lstrlen_w(src) as usize).min(max as usize - 1);
    unsafe {
        core::ptr::copy(src, dst, n);
        *dst.add(n) = 0;
    }
    dst
}

extern "win64" fn lstrcat_a(dst: *mut c_char, src: *const c_char) -> *mut c_char {
    if dst.is_null() || src.is_null() {
        return dst;
    }
    let d = lstrlen_a(dst) as usize;
    lstrcpy_a(unsafe { dst.add(d) }, src);
    dst
}

extern "win64" fn lstrcat_w(dst: *mut u16, src: *const u16) -> *mut u16 {
    if dst.is_null() || src.is_null() {
        return dst;
    }
    let d = lstrlen_w(dst) as usize;
    lstrcpy_w(unsafe { dst.add(d) }, src);
    dst
}

fn cmp_result(o: std::cmp::Ordering) -> i32 {
    match o {
        std::cmp::Ordering::Less => -1,
        std::cmp::Ordering::Equal => 0,
        std::cmp::Ordering::Greater => 1,
    }
}

extern "win64" fn lstrcmp_a(a: *const c_char, b: *const c_char) -> i32 {
    let (x, y) = unsafe { (ansi_ptr_to_string(a), ansi_ptr_to_string(b)) };
    cmp_result(x.cmp(&y))
}

extern "win64" fn lstrcmpi_a(a: *const c_char, b: *const c_char) -> i32 {
    let (x, y) = unsafe { (ansi_ptr_to_string(a), ansi_ptr_to_string(b)) };
    cmp_result(x.to_lowercase().cmp(&y.to_lowercase()))
}

extern "win64" fn lstrcmp_w(a: *const u16, b: *const u16) -> i32 {
    let (x, y) = unsafe { (wide_ptr_to_string(a), wide_ptr_to_string(b)) };
    cmp_result(x.cmp(&y))
}

extern "win64" fn lstrcmpi_w(a: *const u16, b: *const u16) -> i32 {
    let (x, y) = unsafe { (wide_ptr_to_string(a), wide_ptr_to_string(b)) };
    cmp_result(x.to_lowercase().cmp(&y.to_lowercase()))
}

// ---------------------------------------------------------------------------
// FormatMessage
// ---------------------------------------------------------------------------

pub fn system_message(code: u32) -> Option<&'static str> {
    Some(match code {
        0 => "The operation completed successfully.",
        1 => "Incorrect function.",
        2 => "The system cannot find the file specified.",
        3 => "The system cannot find the path specified.",
        4 => "The system cannot open the file.",
        5 => "Access is denied.",
        6 => "The handle is invalid.",
        8 => "Not enough memory resources are available to process this command.",
        18 => "There are no more files.",
        32 => "The process cannot access the file because it is being used by another process.",
        50 => "The request is not supported.",
        80 => "The file exists.",
        87 => "The parameter is incorrect.",
        109 => "The pipe has been ended.",
        120 => "This function is not supported on this system.",
        122 => "The data area passed to a system call is too small.",
        126 => "The specified module could not be found.",
        127 => "The specified procedure could not be found.",
        183 => "Cannot create a file when that file already exists.",
        203 => "The system could not find the environment option that was entered.",
        259 => "No more data is available.",
        1460 => "This operation returned because the timeout period expired.",
        _ => return None,
    })
}

const FORMAT_MESSAGE_ALLOCATE_BUFFER: u32 = 0x100;
const FORMAT_MESSAGE_IGNORE_INSERTS: u32 = 0x200;
const FORMAT_MESSAGE_FROM_STRING: u32 = 0x400;
const FORMAT_MESSAGE_FROM_SYSTEM: u32 = 0x1000;
const FORMAT_MESSAGE_ARGUMENT_ARRAY: u32 = 0x2000;

fn format_message(
    flags: u32,
    src: Option<String>,
    id: u32,
    args: *const usize,
    wide_args: bool,
) -> Option<String> {
    let template = if flags & FORMAT_MESSAGE_FROM_STRING != 0 {
        src?
    } else if flags & FORMAT_MESSAGE_FROM_SYSTEM != 0 {
        match system_message(id) {
            Some(m) => format!("{}\r\n", m),
            None => format!("Unknown error 0x{:08X}.\r\n", id),
        }
    } else {
        return None;
    };
    if flags & FORMAT_MESSAGE_IGNORE_INSERTS != 0 || args.is_null() {
        return Some(template);
    }
    // %1..%99 inserts (strings only; enough for typical messages).
    let mut out = String::new();
    let mut chars = template.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        let mut num = String::new();
        while let Some(d) = chars.peek().filter(|d| d.is_ascii_digit()) {
            num.push(*d);
            chars.next();
        }
        if num.is_empty() {
            match chars.next() {
                Some('n') => out.push_str("\r\n"),
                Some(o) => out.push(o),
                None => {}
            }
            continue;
        }
        if chars.peek() == Some(&'!') {
            while let Some(x) = chars.next() {
                if x == '!' && chars.peek().is_some() {
                    // skip to closing '!'
                    for y in chars.by_ref() {
                        if y == '!' {
                            break;
                        }
                    }
                    break;
                }
            }
        }
        let idx: usize = num.parse().unwrap_or(1).max(1) - 1;
        let p = if flags & FORMAT_MESSAGE_ARGUMENT_ARRAY != 0 {
            unsafe { *args.add(idx) }
        } else {
            // va_list: args points at consecutive 8-byte slots
            unsafe { *(*(args as *const *const usize)).add(idx) }
        };
        let s = unsafe {
            if wide_args {
                wide_ptr_to_string(p as *const u16)
            } else {
                ansi_ptr_to_string(p as *const c_char)
            }
        };
        out.push_str(&s);
    }
    Some(out)
}

extern "win64" fn format_message_a(
    flags: u32,
    src: *const c_void,
    id: u32,
    _lang: u32,
    buf: *mut c_char,
    size: u32,
    args: *const usize,
) -> u32 {
    let template = if flags & FORMAT_MESSAGE_FROM_STRING != 0 {
        Some(unsafe { ansi_ptr_to_string(src as *const c_char) })
    } else {
        None
    };
    let Some(msg) = format_message(flags, template, id, args, false) else {
        return fail(317, 0); // ERROR_MR_MID_NOT_FOUND
    };
    if flags & FORMAT_MESSAGE_ALLOCATE_BUFFER != 0 {
        let p = local_alloc(0, msg.len() + 1) as *mut c_char;
        unsafe {
            copy_out_ansi(&msg, p, msg.len() as u32 + 1);
            put(buf as *mut *mut c_char, p);
        }
        return msg.len() as u32;
    }
    let n = unsafe { copy_out_ansi(&msg, buf, size) };
    if n >= size {
        return fail(ERROR_INSUFFICIENT_BUFFER, 0);
    }
    n
}

extern "win64" fn format_message_w(
    flags: u32,
    src: *const c_void,
    id: u32,
    _lang: u32,
    buf: *mut u16,
    size: u32,
    args: *const usize,
) -> u32 {
    let template = if flags & FORMAT_MESSAGE_FROM_STRING != 0 {
        Some(unsafe { wide_ptr_to_string(src as *const u16) })
    } else {
        None
    };
    let Some(msg) = format_message(flags, template, id, args, true) else {
        return fail(317, 0);
    };
    let len = msg.encode_utf16().count();
    if flags & FORMAT_MESSAGE_ALLOCATE_BUFFER != 0 {
        let p = local_alloc(0, (len + 1) * 2) as *mut u16;
        unsafe {
            copy_out_wide(&msg, p, len as u32 + 1);
            put(buf as *mut *mut u16, p);
        }
        return len as u32;
    }
    let n = unsafe { copy_out_wide(&msg, buf, size) };
    if n >= size {
        return fail(ERROR_INSUFFICIENT_BUFFER, 0);
    }
    n
}

// ---------------------------------------------------------------------------
// Name -> implementation table
// ---------------------------------------------------------------------------

pub fn resolve(name: &str) -> Option<usize> {
    if let Some(a) = crate::kernel32_io::resolve(name) {
        return Some(a);
    }
    if let Some(a) = crate::kernel32_nls::resolve(name) {
        return Some(a);
    }
    if let Some(a) = crate::ntdll::resolve_kernel32_forward(name) {
        return Some(a);
    }
    if let Some(a) = crate::resources::resolve(name) {
        return Some(a);
    }
    Some(match name {
        "GetLastError" => a!(get_last_error),
        "SetLastError" | "RestoreLastError" => a!(set_last_error),
        "SetErrorMode" | "SetThreadErrorMode" => a!(set_error_mode),
        "GetErrorMode" | "GetThreadErrorMode" => a!(get_error_mode),
        "SetUnhandledExceptionFilter" => a!(set_unhandled_exception_filter),
        "UnhandledExceptionFilter" => a!(unhandled_exception_filter),
        "IsDebuggerPresent" => a!(is_debugger_present),
        "CheckRemoteDebuggerPresent" => a!(is_wow64_process),
        "OutputDebugStringA" => a!(output_debug_string_a),
        "OutputDebugStringW" => a!(output_debug_string_w),
        "DebugBreak" => a!(debug_break),
        "FatalAppExitA" => a!(fatal_app_exit_a),
        "FatalAppExitW" => a!(fatal_app_exit_w),
        "FatalExit" | "ExitProcess" => a!(exit_process),
        "TerminateProcess" => a!(terminate_process),
        "GetCurrentProcess" => a!(get_current_process),
        "GetCurrentThread" => a!(get_current_thread),
        "GetCurrentProcessId" => a!(get_current_process_id),
        "GetCurrentThreadId" => a!(get_current_thread_id),
        "GetProcessId" => a!(get_process_id),
        "GetThreadId" => a!(get_thread_id),
        "GetExitCodeProcess" => a!(get_exit_code_process),
        "GetExitCodeThread" => a!(get_exit_code_thread),
        "CreateThread" => a!(create_thread),
        "ResumeThread" => a!(resume_thread),
        "SuspendThread" => a!(suspend_thread),
        "ExitThread" => a!(exit_thread),
        "Sleep" => a!(sleep),
        "SleepEx" => a!(sleep_ex),
        "SwitchToThread" => a!(switch_to_thread),
        "WaitForSingleObject" => a!(wait_for_single_object),
        "WaitForSingleObjectEx" => a!(wait_for_single_object_ex),
        "WaitForMultipleObjects" => a!(wait_for_multiple_objects),
        "WaitForMultipleObjectsEx" => a!(wait_for_multiple_objects_ex),
        "IsWow64Process" => a!(is_wow64_process),
        "GetPriorityClass" => a!(get_priority_class),
        "SetPriorityClass"
        | "SetThreadPriority"
        | "SetThreadPriorityBoost"
        | "SetProcessPriorityBoost"
        | "SetThreadStackGuarantee"
        | "SetProcessAffinityMask"
        | "SetProcessDEPPolicy"
        | "SetThreadAffinityMask"
        | "SetProcessWorkingSetSize"
        | "SetThreadIdealProcessor"
        | "SetProcessShutdownParameters"
        | "SetHandleInformation"
        | "VirtualLock"
        | "VirtualUnlock"
        | "HeapValidate"
        | "HeapLock"
        | "HeapUnlock"
        | "HeapSetInformation"
        | "HeapDestroy"
        | "SetConsoleCtrlHandler"
        | "SetFileApisToANSI"
        | "SetFileApisToOEM"
        | "DisableThreadLibraryCalls"
        | "SetDllDirectoryA"
        | "SetDllDirectoryW"
        | "SetDefaultDllDirectories"
        | "SetSearchPathMode"
        | "LocalUnlock2"
        | "GlobalUnlock"
        | "UnregisterWaitEx"
        | "SetProcessMitigationPolicy"
        | "AreFileApisANSI"
        | "SetThreadDescription"
        | "CloseThreadpoolWork" => a!(return_true),
        "GetThreadPriority" => a!(get_thread_priority),
        "GetProcessAffinityMask" => a!(get_process_affinity_mask),
        "GetProcessTimes" | "GetThreadTimes" => a!(get_process_times),
        "TlsAlloc" => a!(tls_alloc),
        "TlsFree" => a!(tls_free),
        "TlsGetValue" | "TlsGetValue2" => a!(tls_get_value),
        "TlsSetValue" => a!(tls_set_value),
        "FlsAlloc" => a!(fls_alloc),
        "FlsFree" => a!(fls_free),
        "FlsGetValue" | "FlsGetValue2" => a!(fls_get_value),
        "FlsSetValue" => a!(fls_set_value),
        "IsThreadAFiber" => a!(is_thread_a_fiber),
        "IsProcessorFeaturePresent" => a!(is_processor_feature_present),
        "GetSystemInfo" | "GetNativeSystemInfo" => a!(get_system_info),
        "GetVersion" => a!(get_version),
        "GetVersionExA" => a!(get_version_ex_a),
        "GetVersionExW" => a!(get_version_ex_w),
        "VerSetConditionMask" => a!(ver_set_condition_mask),
        "VerifyVersionInfoW" => a!(verify_version_info_w),
        "VerifyVersionInfoA" => a!(verify_version_info_a),
        "FindStringOrdinal" => a!(find_string_ordinal),
        "IsTextUnicode" => a!(is_text_unicode),
        "GetThreadPreferredUILanguages"
        | "GetUserPreferredUILanguages"
        | "GetSystemPreferredUILanguages"
        | "GetProcessPreferredUILanguages" => a!(get_preferred_ui_languages),
        "SetThreadPreferredUILanguages" | "SetProcessPreferredUILanguages" => {
            a!(set_thread_preferred_ui_languages)
        }
        "ApiSetQueryApiSetPresence" => a!(api_set_query_api_set_presence),
        "ResolveDelayLoadedAPI" => a!(crate::loader::resolve_delay_loaded_api),
        "GetTickCount" => a!(get_tick_count),
        "GetTickCount64" => a!(get_tick_count64),
        "QueryPerformanceCounter" => a!(query_performance_counter),
        "QueryPerformanceFrequency" => a!(query_performance_frequency),
        "QueryUnbiasedInterruptTime" | "QueryInterruptTime" => a!(query_unbiased_interrupt_time),
        "GetSystemTimeAsFileTime" | "GetSystemTimePreciseAsFileTime" => {
            a!(get_system_time_as_file_time)
        }
        "GetSystemTime" => a!(get_system_time),
        "GetLocalTime" => a!(get_local_time),
        "SetLocalTime" | "SetSystemTime" => a!(set_time_denied),
        "FileTimeToSystemTime" => a!(file_time_to_system_time),
        "SystemTimeToFileTime" => a!(system_time_to_file_time),
        "FileTimeToLocalFileTime" => a!(file_time_to_local_file_time),
        "LocalFileTimeToFileTime" => a!(local_file_time_to_file_time),
        "SystemTimeToTzSpecificLocalTime" | "SystemTimeToTzSpecificLocalTimeEx" => {
            a!(system_time_to_tz_local)
        }
        "TzSpecificLocalTimeToSystemTime" | "TzSpecificLocalTimeToSystemTimeEx" => {
            a!(tz_local_to_system_time)
        }
        "GetTimeZoneInformation" => a!(get_time_zone_information),
        "GetDynamicTimeZoneInformation" => a!(get_dynamic_time_zone_information),
        "CompareFileTime" => a!(compare_file_time),
        "GetComputerNameA" => a!(get_computer_name_a),
        "GetComputerNameW" => a!(get_computer_name_w),
        "GetComputerNameExA" => a!(get_computer_name_ex_a),
        "GetComputerNameExW" => a!(get_computer_name_ex_w),
        "GetSystemDirectoryA" => a!(get_system_directory_a),
        "GetSystemDirectoryW" => a!(get_system_directory_w),
        "GetWindowsDirectoryA" | "GetSystemWindowsDirectoryA" => a!(get_windows_directory_a),
        "GetWindowsDirectoryW" | "GetSystemWindowsDirectoryW" => a!(get_windows_directory_w),
        "GlobalMemoryStatusEx" => a!(global_memory_status_ex),
        "GlobalMemoryStatus" => a!(global_memory_status),
        "Beep" => a!(beep),
        "GetCurrentPackageId"
        | "GetCurrentPackageFullName"
        | "GetCurrentPackageFamilyName"
        | "GetPackageFamilyName" => a!(get_current_package_id),
        "AppPolicyGetProcessTerminationMethod"
        | "AppPolicyGetThreadInitializationType"
        | "AppPolicyGetShowDeveloperDiagnostic"
        | "AppPolicyGetWindowingModel" => {
            a!(app_policy_get_process_termination_method)
        }
        "GetLargePageMinimum" => a!(get_large_page_minimum),
        "EncodePointer" | "DecodePointer" | "EncodeSystemPointer" | "DecodeSystemPointer" => {
            a!(identity_pointer)
        }
        "VirtualAlloc" => a!(virtual_alloc),
        "VirtualFree" => a!(virtual_free),
        "VirtualProtect" => a!(virtual_protect),
        "VirtualQuery" => a!(virtual_query),
        "FlushInstructionCache" => a!(flush_instruction_cache),
        "GetProcessHeap" => a!(get_process_heap),
        "GetProcessHeaps" => a!(get_process_heaps),
        "HeapCreate" => a!(heap_create),
        "HeapAlloc" => a!(heap_alloc),
        "HeapReAlloc" => a!(heap_re_alloc),
        "HeapFree" => a!(heap_free),
        "HeapSize" => a!(heap_size),
        "HeapCompact" => a!(heap_compact),
        "HeapWalk" => a!(heap_walk),
        "HeapQueryInformation" => a!(heap_query_information),
        "LocalAlloc" | "GlobalAlloc" => a!(local_alloc),
        "LocalReAlloc" | "GlobalReAlloc" => a!(local_re_alloc),
        "LocalFree" | "GlobalFree" => a!(local_free),
        "LocalSize" | "GlobalSize" => a!(local_size),
        "LocalLock" | "GlobalLock" | "LocalHandle" | "GlobalHandle" => a!(local_lock),
        "LocalUnlock" => a!(local_unlock),
        "IsBadReadPtr" | "IsBadWritePtr" | "IsBadCodePtr" | "IsBadStringPtrA"
        | "IsBadStringPtrW" => {
            a!(return_false)
        }
        "InitializeCriticalSection" => a!(initialize_critical_section),
        "InitializeCriticalSectionEx" => a!(initialize_critical_section_ex),
        "InitializeCriticalSectionAndSpinCount" => a!(initialize_critical_section_and_spin_count),
        "EnterCriticalSection" => a!(enter_critical_section),
        "TryEnterCriticalSection" => a!(try_enter_critical_section),
        "LeaveCriticalSection" => a!(leave_critical_section),
        "DeleteCriticalSection" => a!(delete_critical_section),
        "SetCriticalSectionSpinCount" => a!(set_critical_section_spin_count),
        "CreateEventA" => a!(create_event_a),
        "CreateEventW" => a!(create_event_w),
        "CreateEventExA" => a!(create_event_ex_a),
        "CreateEventExW" => a!(create_event_ex_w),
        "OpenEventA" => a!(open_event_a),
        "OpenEventW" => a!(open_event_w),
        "SetEvent" => a!(set_event),
        "ResetEvent" => a!(reset_event),
        "PulseEvent" => a!(pulse_event),
        "CreateMutexA" => a!(create_mutex_a),
        "CreateMutexW" => a!(create_mutex_w),
        "CreateMutexExW" => a!(create_mutex_ex_w),
        "OpenMutexW" => a!(open_mutex_w),
        "ReleaseMutex" => a!(release_mutex),
        "CreateSemaphoreA" => a!(create_semaphore_a),
        "CreateSemaphoreW" => a!(create_semaphore_w),
        "CreateSemaphoreExW" => a!(create_semaphore_ex_w),
        "ReleaseSemaphore" => a!(release_semaphore),
        "InitializeSRWLock" => a!(initialize_srw_lock),
        "AcquireSRWLockExclusive" => a!(acquire_srw_exclusive),
        "AcquireSRWLockShared" => a!(acquire_srw_shared),
        "TryAcquireSRWLockExclusive" => a!(try_acquire_srw_exclusive),
        "TryAcquireSRWLockShared" => a!(try_acquire_srw_shared),
        "ReleaseSRWLockExclusive" => a!(release_srw_exclusive),
        "ReleaseSRWLockShared" => a!(release_srw_shared),
        "InitializeConditionVariable" => a!(initialize_condition_variable),
        "SleepConditionVariableCS" => a!(sleep_condition_variable_cs),
        "SleepConditionVariableSRW" => a!(sleep_condition_variable_srw),
        "WakeConditionVariable" => a!(wake_condition_variable),
        "WakeAllConditionVariable" => a!(wake_all_condition_variable),
        "WaitOnAddress" => a!(wait_on_address),
        "WakeByAddressSingle" | "WakeByAddressAll" => a!(wake_by_address),
        "InitOnceExecuteOnce" => a!(init_once_execute_once),
        "InitOnceBeginInitialize" => a!(init_once_begin_initialize),
        "InitOnceComplete" => a!(init_once_complete),
        "InitOnceInitialize" => a!(initialize_srw_lock),
        "InitializeSListHead" => a!(initialize_slist_head),
        "InterlockedPushEntrySList" => a!(interlocked_push_entry_slist),
        "InterlockedPopEntrySList" => a!(interlocked_pop_entry_slist),
        "InterlockedFlushSList" => a!(interlocked_flush_slist),
        "QueryDepthSList" => a!(query_depth_slist),
        "GetEnvironmentStringsW" => a!(get_environment_strings_w),
        "GetEnvironmentStrings" | "GetEnvironmentStringsA" => a!(get_environment_strings_a),
        "FreeEnvironmentStringsA" | "FreeEnvironmentStringsW" => a!(free_environment_strings),
        "GetEnvironmentVariableA" => a!(get_environment_variable_a),
        "GetEnvironmentVariableW" => a!(get_environment_variable_w),
        "SetEnvironmentVariableA" => a!(set_environment_variable_a),
        "SetEnvironmentVariableW" => a!(set_environment_variable_w),
        "ExpandEnvironmentStringsA" => a!(expand_environment_strings_a),
        "ExpandEnvironmentStringsW" => a!(expand_environment_strings_w),
        "GetCommandLineA" => a!(get_command_line_a),
        "GetCommandLineW" => a!(get_command_line_w),
        "GetStartupInfoA" => a!(get_startup_info_a),
        "GetStartupInfoW" => a!(get_startup_info_w),
        "GetModuleHandleA" => a!(get_module_handle_a),
        "GetModuleHandleW" => a!(get_module_handle_w),
        "GetModuleHandleExA" => a!(get_module_handle_ex_a),
        "GetModuleHandleExW" => a!(get_module_handle_ex_w),
        "GetModuleFileNameA" => a!(get_module_file_name_a),
        "GetModuleFileNameW" => a!(get_module_file_name_w),
        "LoadLibraryA" => a!(load_library_a),
        "LoadLibraryW" => a!(load_library_w),
        "LoadLibraryExA" => a!(load_library_ex_a),
        "LoadLibraryExW" => a!(load_library_ex_w),
        "GetProcAddress" => a!(get_proc_address),
        "FreeLibrary" => a!(free_library),
        "FreeLibraryAndExitThread" => a!(free_library_and_exit_thread),
        "lstrlenA" => a!(lstrlen_a),
        "lstrlenW" => a!(lstrlen_w),
        "lstrcpyA" => a!(lstrcpy_a),
        "lstrcpyW" => a!(lstrcpy_w),
        "lstrcpynA" => a!(lstrcpyn_a),
        "lstrcpynW" => a!(lstrcpyn_w),
        "lstrcatA" => a!(lstrcat_a),
        "lstrcatW" => a!(lstrcat_w),
        "lstrcmpA" => a!(lstrcmp_a),
        "lstrcmpiA" => a!(lstrcmpi_a),
        "lstrcmpW" => a!(lstrcmp_w),
        "lstrcmpiW" => a!(lstrcmpi_w),
        "FormatMessageA" => a!(format_message_a),
        "FormatMessageW" => a!(format_message_w),
        "GetThreadLocale" => crate::kernel32_nls::resolve("GetUserDefaultLCID")?,
        "SetThreadLocale" | "SetThreadUILanguage" => a!(return_true),
        "GetConsoleWindow" | "GetActiveWindow" => a!(return_zero),
        _ => return None,
    })
}
