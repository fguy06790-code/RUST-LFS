//! The Windows process and thread environment that PE code expects to find through
//! the GS segment: TEB (thread), PEB (process), RTL_USER_PROCESS_PARAMETERS, the
//! loader module list (PEB->Ldr) and KUSER_SHARED_DATA at 0x7FFE0000.
//!
//! Real Windows DLLs and MinGW/MSVC runtimes read these directly (for example
//! `NtCurrentTeb()->StackBase`, `gs:[0x30]`, `PEB->ProcessHeap`), so every thread
//! that runs PE code gets its own TEB before the first instruction executes.
#![allow(dead_code)]

use std::cell::Cell;
use std::os::raw::c_void;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::Mutex;

use crate::sys;

// --- TEB (x64) offsets -------------------------------------------------------
pub const TEB_SIZE: usize = 0x2000;
const TEB_STACK_BASE: usize = 0x08;
const TEB_STACK_LIMIT: usize = 0x10;
const TEB_SELF: usize = 0x30;
const TEB_CLIENT_PID: usize = 0x40;
const TEB_CLIENT_TID: usize = 0x48;
const TEB_TLS_POINTER: usize = 0x58;
const TEB_PEB: usize = 0x60;
const TEB_LAST_ERROR: usize = 0x68;
const TEB_LAST_STATUS: usize = 0x1250;
const TEB_DEALLOC_STACK: usize = 0x1478;
const TEB_TLS_SLOTS: usize = 0x1480;
pub const TLS_MINIMUM_AVAILABLE: usize = 64;

// --- PEB (x64) offsets -------------------------------------------------------
const PEB_SIZE: usize = 0x1000;
const PEB_BEING_DEBUGGED: usize = 0x02;
const PEB_IMAGE_BASE: usize = 0x10;
const PEB_LDR: usize = 0x18;
const PEB_PROCESS_PARAMETERS: usize = 0x20;
const PEB_PROCESS_HEAP: usize = 0x30;
const PEB_NUMBER_OF_PROCESSORS: usize = 0xB8;
const PEB_OS_MAJOR: usize = 0x118;
const PEB_OS_MINOR: usize = 0x11C;
const PEB_OS_BUILD: usize = 0x120;
const PEB_OS_PLATFORM: usize = 0x124;
const PEB_IMAGE_SUBSYSTEM: usize = 0x128;
const PEB_IMAGE_SUBSYSTEM_MAJOR: usize = 0x12C;
const PEB_SESSION_ID: usize = 0x2C0;

// --- PEB_LDR_DATA / LDR_DATA_TABLE_ENTRY (x64) ------------------------------
const LDR_SIZE: usize = 0x58;
const LDR_IN_LOAD_ORDER: usize = 0x10;
const LDR_IN_MEMORY_ORDER: usize = 0x20;
const LDR_IN_INIT_ORDER: usize = 0x30;
const ENTRY_SIZE: usize = 0x120;
const ENTRY_DLL_BASE: usize = 0x30;
const ENTRY_ENTRY_POINT: usize = 0x38;
const ENTRY_SIZE_OF_IMAGE: usize = 0x40;
const ENTRY_FULL_NAME: usize = 0x48;
const ENTRY_BASE_NAME: usize = 0x58;
const ENTRY_FLAGS: usize = 0x68;
const ENTRY_LOAD_COUNT: usize = 0x6C;

/// Windows version peloader reports to programs (Windows 10 22H2).
pub const OS_MAJOR: u32 = 10;
pub const OS_MINOR: u32 = 0;
pub const OS_BUILD: u32 = 19045;

/// Fake process heap handle; HeapAlloc & friends accept any non-null heap.
pub const PROCESS_HEAP: usize = 0x0001_0000;

const KUSER_SHARED_DATA: usize = 0x7FFE_0000;

static PEB_ADDR: AtomicUsize = AtomicUsize::new(0);
static FALLBACK_LAST_ERROR: AtomicU32 = AtomicU32::new(0);
static TLS_INDEX_LIST: Mutex<Vec<bool>> = Mutex::new(Vec::new());
/// Static TLS templates of loaded modules; the position is the module's TLS index.
static TLS_TEMPLATES: Mutex<Vec<TlsTemplate>> = Mutex::new(Vec::new());
const TLS_ARRAY_SLOTS: usize = 512;

/// A module's IMAGE_TLS_DIRECTORY essentials.
#[derive(Clone, Copy)]
pub struct TlsTemplate {
    /// Address of the initialized TLS data in the mapped image.
    pub raw_start: usize,
    pub raw_len: usize,
    pub zero_fill: usize,
    /// Address of the module's `_tls_index` variable (0 if none).
    pub index_slot: usize,
}

fn alloc_tls_block(t: &TlsTemplate) -> usize {
    let block = alloc_zeroed((t.raw_len + t.zero_fill + 0x10 + 0xFFF) & !0xFFF);
    if t.raw_len > 0 {
        unsafe {
            core::ptr::copy_nonoverlapping(t.raw_start as *const u8, block as *mut u8, t.raw_len);
        }
    }
    block
}

/// Assigns the next TLS index to a module, writes it to the module's `_tls_index`, and
/// gives the calling thread its copy of the module's TLS data.
pub fn register_tls(t: TlsTemplate) -> u32 {
    let idx = {
        let mut list = TLS_TEMPLATES.lock().unwrap();
        list.push(t);
        (list.len() - 1) as u32
    };
    if t.index_slot != 0 {
        unsafe { core::ptr::write_unaligned(t.index_slot as *mut u32, idx) };
    }
    let teb = current_teb();
    if teb != 0 && (idx as usize) < TLS_ARRAY_SLOTS {
        let array: usize = rd(teb, TEB_TLS_POINTER);
        if array != 0 {
            wr::<usize>(array, idx as usize * 8, alloc_tls_block(&t));
        }
    }
    idx
}

thread_local! {
    static CURRENT_TEB: Cell<usize> = const { Cell::new(0) };
}

fn alloc_zeroed(size: usize) -> usize {
    let p = unsafe {
        sys::mmap(
            core::ptr::null_mut(),
            size,
            sys::PROT_READ | sys::PROT_WRITE,
            sys::MAP_PRIVATE | sys::MAP_ANONYMOUS,
            -1,
            0,
        )
    };
    if p == sys::map_failed() {
        eprintln!("peloader: out of memory allocating Windows environment block");
        std::process::exit(1);
    }
    p as usize
}

fn wr<T>(base: usize, off: usize, val: T) {
    unsafe { core::ptr::write_unaligned((base + off) as *mut T, val) }
}

fn rd<T: Copy>(base: usize, off: usize) -> T {
    unsafe { core::ptr::read_unaligned((base + off) as *const T) }
}

/// Leaks a NUL-terminated UTF-16 copy of `s` and returns (pointer, byte length without NUL).
pub fn leak_wide(s: &str) -> (usize, usize) {
    let mut w: Vec<u16> = s.encode_utf16().collect();
    let len = w.len() * 2;
    w.push(0);
    let p = w.as_ptr() as usize;
    core::mem::forget(w);
    (p, len)
}

/// Writes a UNICODE_STRING { Length, MaximumLength, Buffer } at `at`.
fn write_unicode_string(at: usize, s: &str) {
    let (buf, len) = leak_wide(s);
    wr::<u16>(at, 0, len as u16);
    wr::<u16>(at, 2, (len + 2) as u16);
    wr::<usize>(at, 8, buf);
}

fn list_init(head: usize) {
    wr::<usize>(head, 0, head);
    wr::<usize>(head, 8, head);
}

fn list_append(head: usize, entry: usize) {
    let tail: usize = rd(head, 8);
    wr::<usize>(entry, 0, head);
    wr::<usize>(entry, 8, tail);
    wr::<usize>(tail, 0, entry);
    wr::<usize>(head, 8, entry);
}

pub struct ProcessInfo<'a> {
    pub image_base: usize,
    pub image_path: &'a str,
    pub command_line: &'a str,
    pub current_dir: &'a str,
    pub environment_block: usize,
    pub std_handles: [usize; 3],
    pub subsystem: u16,
}

/// Builds the PEB, process parameters, loader lists and KUSER_SHARED_DATA.
pub fn init_process(info: &ProcessInfo) {
    let peb = alloc_zeroed(PEB_SIZE);
    let params = alloc_zeroed(0x1000);
    let ldr = alloc_zeroed(0x1000);

    wr::<u8>(peb, PEB_BEING_DEBUGGED, 0);
    wr::<usize>(peb, PEB_IMAGE_BASE, info.image_base);
    wr::<usize>(peb, PEB_LDR, ldr);
    wr::<usize>(peb, PEB_PROCESS_PARAMETERS, params);
    wr::<usize>(peb, PEB_PROCESS_HEAP, PROCESS_HEAP);
    let cpus = unsafe { sys::sysconf(sys::SC_NPROCESSORS_ONLN) }.max(1) as u32;
    wr::<u32>(peb, PEB_NUMBER_OF_PROCESSORS, cpus);
    wr::<u32>(peb, PEB_OS_MAJOR, OS_MAJOR);
    wr::<u32>(peb, PEB_OS_MINOR, OS_MINOR);
    wr::<u16>(peb, PEB_OS_BUILD, OS_BUILD as u16);
    wr::<u32>(peb, PEB_OS_PLATFORM, 2); // VER_PLATFORM_WIN32_NT
    wr::<u32>(peb, PEB_IMAGE_SUBSYSTEM, info.subsystem as u32);
    wr::<u32>(peb, PEB_IMAGE_SUBSYSTEM_MAJOR, 6);
    wr::<u32>(peb, PEB_SESSION_ID, 1);

    // RTL_USER_PROCESS_PARAMETERS
    wr::<u32>(params, 0x00, 0x1000);
    wr::<u32>(params, 0x04, 0x1000);
    wr::<u32>(params, 0x08, 1); // PROCESS_PARAMETERS_NORMALIZED
    wr::<usize>(params, 0x20, info.std_handles[0]);
    wr::<usize>(params, 0x28, info.std_handles[1]);
    wr::<usize>(params, 0x30, info.std_handles[2]);
    write_unicode_string(params + 0x38, info.current_dir);
    write_unicode_string(params + 0x50, "C:\\windows\\system32;C:\\windows");
    write_unicode_string(params + 0x60, info.image_path);
    write_unicode_string(params + 0x70, info.command_line);
    wr::<usize>(params, 0x80, info.environment_block);

    // PEB_LDR_DATA with three empty module lists
    wr::<u32>(ldr, 0x00, LDR_SIZE as u32);
    wr::<u8>(ldr, 0x04, 1);
    list_init(ldr + LDR_IN_LOAD_ORDER);
    list_init(ldr + LDR_IN_MEMORY_ORDER);
    list_init(ldr + LDR_IN_INIT_ORDER);

    PEB_ADDR.store(peb, Ordering::SeqCst);
    map_kuser_shared_data(cpus);
}

/// Adds a module to PEB->Ldr so code walking the loader lists (or calling
/// LdrFindEntryForAddress-style helpers) finds it.
pub fn register_module(base: usize, size: usize, entry: usize, full_path: &str) {
    let peb = PEB_ADDR.load(Ordering::SeqCst);
    if peb == 0 {
        return;
    }
    let ldr: usize = rd(peb, PEB_LDR);
    let e = alloc_zeroed(0x1000);
    let base_name = full_path
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(full_path)
        .to_string();
    wr::<usize>(e, ENTRY_DLL_BASE, base);
    wr::<usize>(e, ENTRY_ENTRY_POINT, entry);
    wr::<u32>(e, ENTRY_SIZE_OF_IMAGE, size as u32);
    write_unicode_string(e + ENTRY_FULL_NAME, full_path);
    write_unicode_string(e + ENTRY_BASE_NAME, &base_name);
    wr::<u32>(e, ENTRY_FLAGS, 0x0000_4004); // LDRP_IMAGE_DLL | LDRP_ENTRY_PROCESSED
    wr::<u16>(e, ENTRY_LOAD_COUNT, 0xFFFF);
    list_append(ldr + LDR_IN_LOAD_ORDER, e);
    list_append(ldr + LDR_IN_MEMORY_ORDER, e + 0x10);
    list_append(ldr + LDR_IN_INIT_ORDER, e + 0x20);
}

fn map_kuser_shared_data(cpus: u32) {
    let p = unsafe {
        sys::mmap(
            KUSER_SHARED_DATA as *mut c_void,
            0x1000,
            sys::PROT_READ | sys::PROT_WRITE,
            sys::MAP_PRIVATE | sys::MAP_ANONYMOUS | sys::MAP_FIXED_NOREPLACE,
            -1,
            0,
        )
    };
    if p != KUSER_SHARED_DATA as *mut c_void {
        return; // address taken or unsupported: programs rarely need it
    }
    let k = KUSER_SHARED_DATA;
    wr::<u32>(k, 0x004, 0x0FA0_0000); // TickCountMultiplier
    wr::<u16>(k, 0x02C, 0x8664); // ImageNumberLow
    wr::<u16>(k, 0x02E, 0x8664); // ImageNumberHigh
    wr::<u32>(k, 0x260, OS_BUILD); // NtBuildNumber
    wr::<u32>(k, 0x264, 1); // NtProductType = NtProductWinNt
    wr::<u8>(k, 0x268, 1); // ProductTypeIsValid
    wr::<u32>(k, 0x26C, OS_MAJOR);
    wr::<u32>(k, 0x270, OS_MINOR);
    wr::<u32>(k, 0x3C0, cpus); // ActiveProcessorCount
                               // Windows directory "C:\windows" (NtSystemRoot at 0x30)
    for (i, ch) in "C:\\windows".encode_utf16().enumerate() {
        wr::<u16>(k, 0x30 + i * 2, ch);
    }
    unsafe {
        sys::mprotect(k as *mut c_void, 0x1000, sys::PROT_READ);
    }
}

/// Gives the calling thread a TEB and points GS at it. Safe to call more than once.
pub fn init_thread() -> usize {
    let existing = CURRENT_TEB.with(|t| t.get());
    if existing != 0 {
        return existing;
    }
    let teb = alloc_zeroed(TEB_SIZE);
    let (stack_lo, stack_hi) = sys::current_stack_bounds().unwrap_or((0, usize::MAX));
    wr::<usize>(teb, TEB_STACK_BASE, stack_hi);
    wr::<usize>(teb, TEB_STACK_LIMIT, stack_lo);
    wr::<usize>(teb, TEB_SELF, teb);
    wr::<usize>(teb, TEB_CLIENT_PID, unsafe { sys::getpid() } as usize);
    wr::<usize>(teb, TEB_CLIENT_TID, sys::gettid() as usize);
    wr::<usize>(teb, TEB_PEB, PEB_ADDR.load(Ordering::SeqCst));
    wr::<usize>(teb, TEB_DEALLOC_STACK, stack_lo);

    // Static TLS: ThreadLocalStoragePointer -> [block per module TLS index]
    let array = alloc_zeroed(TLS_ARRAY_SLOTS * 8);
    let templates: Vec<TlsTemplate> = TLS_TEMPLATES.lock().map(|l| l.clone()).unwrap_or_default();
    for (i, t) in templates.iter().enumerate().take(TLS_ARRAY_SLOTS) {
        wr::<usize>(array, i * 8, alloc_tls_block(t));
    }
    wr::<usize>(teb, TEB_TLS_POINTER, array);

    if !sys::set_gs_base(teb) {
        eprintln!("peloader: warning: could not set the GS base for the Windows TEB");
    }
    CURRENT_TEB.with(|t| t.set(teb));
    teb
}

pub fn current_teb() -> usize {
    CURRENT_TEB.with(|t| t.get())
}

pub fn peb() -> usize {
    PEB_ADDR.load(Ordering::SeqCst)
}

pub fn last_error() -> u32 {
    let teb = current_teb();
    if teb == 0 {
        FALLBACK_LAST_ERROR.load(Ordering::Relaxed)
    } else {
        rd(teb, TEB_LAST_ERROR)
    }
}

pub fn set_last_error(err: u32) {
    let teb = current_teb();
    if teb == 0 {
        FALLBACK_LAST_ERROR.store(err, Ordering::Relaxed);
    } else {
        wr::<u32>(teb, TEB_LAST_ERROR, err);
    }
}

pub fn set_last_status(status: u32) {
    let teb = current_teb();
    if teb != 0 {
        wr::<u32>(teb, TEB_LAST_STATUS, status);
    }
}

pub fn stack_bounds() -> (usize, usize) {
    let teb = current_teb();
    if teb == 0 {
        return (0, usize::MAX);
    }
    (rd(teb, TEB_STACK_LIMIT), rd(teb, TEB_STACK_BASE))
}

/// TlsAlloc: first free slot in TEB->TlsSlots.
pub fn tls_alloc() -> Option<u32> {
    let mut used = TLS_INDEX_LIST.lock().ok()?;
    if used.is_empty() {
        used.resize(TLS_MINIMUM_AVAILABLE, false);
    }
    let idx = used.iter().position(|u| !*u)?;
    used[idx] = true;
    Some(idx as u32)
}

pub fn tls_free(idx: u32) -> bool {
    match TLS_INDEX_LIST.lock() {
        Ok(mut used) if (idx as usize) < used.len() && used[idx as usize] => {
            used[idx as usize] = false;
            let teb = current_teb();
            if teb != 0 {
                wr::<usize>(teb, TEB_TLS_SLOTS + idx as usize * 8, 0);
            }
            true
        }
        _ => false,
    }
}

pub fn tls_get(idx: u32) -> Option<usize> {
    let teb = current_teb();
    if teb == 0 || idx as usize >= TLS_MINIMUM_AVAILABLE {
        return None;
    }
    Some(rd(teb, TEB_TLS_SLOTS + idx as usize * 8))
}

pub fn tls_set(idx: u32, val: usize) -> bool {
    let teb = current_teb();
    if teb == 0 || idx as usize >= TLS_MINIMUM_AVAILABLE {
        return false;
    }
    wr::<usize>(teb, TEB_TLS_SLOTS + idx as usize * 8, val);
    true
}
