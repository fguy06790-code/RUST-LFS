//! ntdll.dll: the native API subset that user-mode Windows DLLs (msvcrt, ucrtbase,
//! LiberNT's libraries) and programs call directly. NT system calls are implemented
//! on Linux here; nothing is forwarded to a Windows kernel.

use std::os::raw::{c_char, c_void};

use crate::kernel32::{self, filetime_now, FILETIME_UNIX_EPOCH};
use crate::winpath::{ansi_ptr_to_string, wide_ptr_to_string};
use crate::{handles, nt, seh, sys, win32};

macro_rules! a {
    ($f:expr) => {
        $f as *const () as usize
    };
}

const STATUS_SUCCESS: u32 = 0;
const STATUS_INVALID_INFO_CLASS: u32 = 0xC000_0003;
const STATUS_INVALID_HANDLE: u32 = 0xC000_0008;
const STATUS_INVALID_PARAMETER: u32 = 0xC000_000D;
const STATUS_NO_MEMORY: u32 = 0xC000_0017;
const STATUS_BUFFER_TOO_SMALL: u32 = 0xC000_0023;
const STATUS_NOT_IMPLEMENTED: u32 = 0xC000_0002;

unsafe fn put<T>(p: *mut T, v: T) {
    if !p.is_null() {
        core::ptr::write_unaligned(p, v);
    }
}

// --- memory helpers ------------------------------------------------------------

extern "win64" fn rtl_zero_memory(dst: *mut u8, len: usize) {
    if !dst.is_null() && len > 0 {
        unsafe { core::ptr::write_bytes(dst, 0, len) };
    }
}

extern "win64" fn rtl_fill_memory(dst: *mut u8, len: usize, fill: u8) {
    if !dst.is_null() && len > 0 {
        unsafe { core::ptr::write_bytes(dst, fill, len) };
    }
}

extern "win64" fn rtl_compare_memory(a: *const u8, b: *const u8, len: usize) -> usize {
    let mut i = 0;
    unsafe {
        while i < len && *a.add(i) == *b.add(i) {
            i += 1;
        }
    }
    i
}

// --- heap ---------------------------------------------------------------------------

extern "win64" fn rtl_allocate_heap(heap: usize, flags: u32, size: usize) -> *mut c_void {
    kernel32::heap_alloc(heap, flags, size)
}

extern "win64" fn rtl_free_heap(heap: usize, flags: u32, p: *mut c_void) -> u8 {
    kernel32::heap_free(heap, flags, p) as u8
}

extern "win64" fn rtl_re_allocate_heap(
    heap: usize,
    flags: u32,
    p: *mut c_void,
    size: usize,
) -> *mut c_void {
    kernel32::heap_re_alloc(heap, flags, p, size)
}

extern "win64" fn rtl_size_heap(heap: usize, flags: u32, p: *const c_void) -> usize {
    kernel32::heap_size(heap, flags, p)
}

extern "win64" fn rtl_create_heap(
    _flags: u32,
    _base: usize,
    _reserve: usize,
    _commit: usize,
    _lock: usize,
    _params: usize,
) -> usize {
    nt::PROCESS_HEAP + 0x800
}

extern "win64" fn rtl_destroy_heap(_heap: usize) -> usize {
    0
}

// --- errors -------------------------------------------------------------------------

extern "win64" fn rtl_get_last_win32_error() -> u32 {
    nt::last_error()
}

extern "win64" fn rtl_set_last_win32_error(e: u32) {
    nt::set_last_error(e);
}

extern "win64" fn rtl_nt_status_to_dos_error(status: u32) -> u32 {
    match status {
        0 => 0,
        0xC000_0008 => 6,
        0xC000_000D => 87,
        0xC000_0017 | 0xC000_009A => 8,
        0xC000_0022 => 5,
        0xC000_0034 => 2,
        0xC000_003A => 3,
        0xC000_0035 => 183,
        0xC000_0023 => 122,
        0xC000_0002 => 120,
        s if s & 0xFFFF_0000 == 0x8007_0000 => s & 0xFFFF,
        _ => 317,
    }
}

// --- time -----------------------------------------------------------------------------

extern "win64" fn nt_query_system_time(out: *mut i64) -> u32 {
    unsafe { put(out, filetime_now() as i64) };
    STATUS_SUCCESS
}

extern "win64" fn rtl_time_to_seconds_since_1970(t: *const i64, secs: *mut u32) -> u8 {
    let v = unsafe { core::ptr::read_unaligned(t) } as i128;
    let s = (v - FILETIME_UNIX_EPOCH as i128) / 10_000_000;
    if s < 0 || s > u32::MAX as i128 {
        return 0;
    }
    unsafe { put(secs, s as u32) };
    1
}

extern "win64" fn rtl_seconds_since_1970_to_time(secs: u32, out: *mut i64) {
    unsafe { put(out, (secs as i64) * 10_000_000 + FILETIME_UNIX_EPOCH as i64) };
}

extern "win64" fn nt_query_performance_counter(counter: *mut i64, freq: *mut i64) -> u32 {
    let f = crate::kernel32::resolve("QueryPerformanceCounter").unwrap();
    let qpc: extern "win64" fn(*mut i64) -> i32 = unsafe { core::mem::transmute(f) };
    qpc(counter);
    unsafe { put(freq, 10_000_000) };
    STATUS_SUCCESS
}

extern "win64" fn nt_delay_execution(_alertable: u8, interval: *const i64) -> u32 {
    if !interval.is_null() {
        let ticks = unsafe { core::ptr::read_unaligned(interval) };
        if ticks < 0 {
            std::thread::sleep(std::time::Duration::from_nanos((-ticks) as u64 * 100));
        }
    }
    STATUS_SUCCESS
}

extern "win64" fn nt_yield_execution() -> u32 {
    std::thread::yield_now();
    STATUS_SUCCESS
}

// --- processes ---------------------------------------------------------------------------

extern "win64" fn nt_terminate_process(h: usize, status: u32) -> u32 {
    if h == 0 || h == handles::CURRENT_PROCESS {
        kernel32::exit_process(status);
    }
    STATUS_INVALID_HANDLE
}

extern "win64" fn nt_close(h: usize) -> u32 {
    let close = crate::kernel32_io::resolve("CloseHandle").unwrap();
    let f: extern "win64" fn(usize) -> i32 = unsafe { core::mem::transmute(close) };
    if f(h) != 0 {
        STATUS_SUCCESS
    } else {
        STATUS_INVALID_HANDLE
    }
}

extern "win64" fn nt_query_information_process(
    _h: usize,
    class: u32,
    buf: *mut u8,
    len: u32,
    ret: *mut u32,
) -> u32 {
    match class {
        0 => {
            if (len as usize) < 48 {
                return STATUS_BUFFER_TOO_SMALL;
            }
            unsafe {
                core::ptr::write_bytes(buf, 0, 48);
                put(buf.add(8) as *mut usize, nt::peb());
                put(buf.add(16) as *mut usize, 1);
                put(buf.add(24) as *mut i32, 8);
                put(buf.add(32) as *mut usize, sys::getpid() as usize);
                put(ret, 48);
            }
            STATUS_SUCCESS
        }
        _ => STATUS_INVALID_INFO_CLASS,
    }
}

extern "win64" fn nt_query_information_file(
    h: usize,
    iosb: *mut usize,
    buf: *mut u8,
    len: u32,
    class: u32,
) -> u32 {
    // FileStandardInformation(5) and FilePositionInformation(14) via kernel32 helpers.
    let geth = crate::kernel32_io::resolve("GetFileInformationByHandleEx").unwrap();
    let getinfo: extern "win64" fn(usize, u32, *mut u8, u32) -> i32 =
        unsafe { core::mem::transmute(geth) };
    let status = match class {
        5 if len >= 24 => {
            if getinfo(h, 1, buf, len) != 0 {
                STATUS_SUCCESS
            } else {
                STATUS_INVALID_HANDLE
            }
        }
        14 if len >= 8 => {
            let sp = crate::kernel32_io::resolve("SetFilePointerEx").unwrap();
            let seek: extern "win64" fn(usize, i64, *mut i64, u32) -> i32 =
                unsafe { core::mem::transmute(sp) };
            let mut pos = 0i64;
            if seek(h, 0, &mut pos, 1) != 0 {
                unsafe { put(buf as *mut i64, pos) };
                STATUS_SUCCESS
            } else {
                STATUS_INVALID_HANDLE
            }
        }
        _ => STATUS_INVALID_INFO_CLASS,
    };
    unsafe {
        put(iosb as *mut u32, status);
        put(iosb.add(1), if status == 0 { len as usize } else { 0 });
    }
    status
}

#[allow(clippy::too_many_arguments)]
extern "win64" fn nt_write_file(
    h: usize,
    _ev: usize,
    _apc: usize,
    _ctx: usize,
    iosb: *mut usize,
    buf: *const u8,
    len: u32,
    _off: *const i64,
    _key: *const u32,
) -> u32 {
    let data = unsafe { core::slice::from_raw_parts(buf, len as usize) };
    match crate::kernel32_io::write_handle(h, data) {
        Ok(n) => {
            unsafe {
                put(iosb as *mut u32, 0);
                put(iosb.add(1), n);
            }
            STATUS_SUCCESS
        }
        Err(_) => STATUS_INVALID_HANDLE,
    }
}

#[allow(clippy::too_many_arguments)]
extern "win64" fn nt_read_file(
    h: usize,
    _ev: usize,
    _apc: usize,
    _ctx: usize,
    iosb: *mut usize,
    buf: *mut u8,
    len: u32,
    _off: *const i64,
    _key: *const u32,
) -> u32 {
    let data = unsafe { core::slice::from_raw_parts_mut(buf, len as usize) };
    match crate::kernel32_io::read_handle(h, data) {
        Ok(n) => {
            unsafe {
                put(iosb as *mut u32, 0);
                put(iosb.add(1), n);
            }
            if n == 0 && len > 0 {
                0xC000_0011 // STATUS_END_OF_FILE
            } else {
                STATUS_SUCCESS
            }
        }
        Err(_) => STATUS_INVALID_HANDLE,
    }
}

extern "win64" fn nt_allocate_virtual_memory(
    _proc: usize,
    base: *mut usize,
    _zero: usize,
    size: *mut usize,
    alloc: u32,
    prot: u32,
) -> u32 {
    let va = kernel32::resolve("VirtualAlloc").unwrap();
    let f: extern "win64" fn(usize, usize, u32, u32) -> usize = unsafe { core::mem::transmute(va) };
    let p = unsafe { f(*base, *size, alloc, prot) };
    if p == 0 {
        return STATUS_NO_MEMORY;
    }
    unsafe {
        *base = p;
        *size = (*size + 0xFFF) & !0xFFF;
    }
    STATUS_SUCCESS
}

extern "win64" fn nt_free_virtual_memory(
    _proc: usize,
    base: *mut usize,
    size: *mut usize,
    ftype: u32,
) -> u32 {
    let vf = kernel32::resolve("VirtualFree").unwrap();
    let f: extern "win64" fn(usize, usize, u32) -> i32 = unsafe { core::mem::transmute(vf) };
    if unsafe { f(*base, *size, ftype) } != 0 {
        STATUS_SUCCESS
    } else {
        STATUS_INVALID_PARAMETER
    }
}

extern "win64" fn nt_protect_virtual_memory(
    _proc: usize,
    base: *mut usize,
    size: *mut usize,
    prot: u32,
    old: *mut u32,
) -> u32 {
    let vp = kernel32::resolve("VirtualProtect").unwrap();
    let f: extern "win64" fn(usize, usize, u32, *mut u32) -> i32 =
        unsafe { core::mem::transmute(vp) };
    if unsafe { f(*base, *size, prot, old) } != 0 {
        STATUS_SUCCESS
    } else {
        STATUS_INVALID_PARAMETER
    }
}

// --- bitmaps (RTL_BITMAP { SizeOfBitMap: u32, Buffer: *mut u32 }) ---------------------

unsafe fn bitmap_parts(bm: *const u8) -> (u32, *mut u32) {
    (
        core::ptr::read_unaligned(bm as *const u32),
        core::ptr::read_unaligned(bm.add(8) as *const *mut u32),
    )
}

unsafe fn bit_get(buf: *mut u32, i: u32) -> bool {
    *buf.add((i / 32) as usize) & (1 << (i % 32)) != 0
}

unsafe fn bit_set(buf: *mut u32, i: u32, v: bool) {
    let w = buf.add((i / 32) as usize);
    if v {
        *w |= 1 << (i % 32);
    } else {
        *w &= !(1 << (i % 32));
    }
}

extern "win64" fn rtl_initialize_bitmap(bm: *mut u8, buffer: *mut u32, size: u32) {
    unsafe {
        put(bm as *mut u32, size);
        put(bm.add(8) as *mut *mut u32, buffer);
    }
}

extern "win64" fn rtl_set_bits(bm: *const u8, start: u32, count: u32) {
    unsafe {
        let (size, buf) = bitmap_parts(bm);
        for i in start..(start + count).min(size) {
            bit_set(buf, i, true);
        }
    }
}

extern "win64" fn rtl_clear_bits(bm: *const u8, start: u32, count: u32) {
    unsafe {
        let (size, buf) = bitmap_parts(bm);
        for i in start..(start + count).min(size) {
            bit_set(buf, i, false);
        }
    }
}

extern "win64" fn rtl_are_bits_set(bm: *const u8, start: u32, count: u32) -> u8 {
    unsafe {
        let (size, buf) = bitmap_parts(bm);
        if start + count > size {
            return 0;
        }
        (start..start + count).all(|i| bit_get(buf, i)) as u8
    }
}

extern "win64" fn rtl_are_bits_clear(bm: *const u8, start: u32, count: u32) -> u8 {
    unsafe {
        let (size, buf) = bitmap_parts(bm);
        if start + count > size {
            return 0;
        }
        (start..start + count).all(|i| !bit_get(buf, i)) as u8
    }
}

extern "win64" fn rtl_find_clear_bits_and_set(bm: *const u8, count: u32, _hint: u32) -> u32 {
    unsafe {
        let (size, buf) = bitmap_parts(bm);
        let mut start = 0;
        while start + count <= size {
            if (start..start + count).all(|i| !bit_get(buf, i)) {
                for i in start..start + count {
                    bit_set(buf, i, true);
                }
                return start;
            }
            start += 1;
        }
    }
    0xFFFF_FFFF
}

// --- strings ------------------------------------------------------------------------------

extern "win64" fn rtl_init_unicode_string(dst: *mut u8, src: *const u16) {
    if dst.is_null() {
        return;
    }
    let len = if src.is_null() {
        0
    } else {
        unsafe { wide_ptr_to_string(src).encode_utf16().count() * 2 }
    };
    unsafe {
        put(dst as *mut u16, len as u16);
        put(
            dst.add(2) as *mut u16,
            if src.is_null() { 0 } else { (len + 2) as u16 },
        );
        put(dst.add(8) as *mut *const u16, src);
    }
}

extern "win64" fn rtl_init_ansi_string(dst: *mut u8, src: *const c_char) {
    if dst.is_null() {
        return;
    }
    let len = if src.is_null() {
        0
    } else {
        unsafe { std::ffi::CStr::from_ptr(src).to_bytes().len() }
    };
    unsafe {
        put(dst as *mut u16, len as u16);
        put(
            dst.add(2) as *mut u16,
            if src.is_null() { 0 } else { (len + 1) as u16 },
        );
        put(dst.add(8) as *mut *const c_char, src);
    }
}

extern "win64" fn rtl_free_unicode_string(s: *mut u8) {
    if s.is_null() {
        return;
    }
    unsafe {
        let buf = core::ptr::read_unaligned(s.add(8) as *const *mut c_void);
        kernel32::heap_free(0, 0, buf);
        core::ptr::write_bytes(s, 0, 16);
    }
}

extern "win64" fn rtl_ansi_string_to_unicode_string(
    dst: *mut u8,
    src: *const u8,
    alloc: u8,
) -> u32 {
    unsafe {
        let len = core::ptr::read_unaligned(src as *const u16) as usize;
        let p = core::ptr::read_unaligned(src.add(8) as *const *const u8);
        let s = String::from_utf8_lossy(core::slice::from_raw_parts(p, len));
        let w: Vec<u16> = s.encode_utf16().collect();
        let bytes = w.len() * 2;
        let buf = if alloc != 0 {
            let b = kernel32::heap_alloc(0, 0, bytes + 2) as *mut u16;
            put(dst.add(2) as *mut u16, (bytes + 2) as u16);
            put(dst.add(8) as *mut *mut u16, b);
            b
        } else {
            let max = core::ptr::read_unaligned(dst.add(2) as *const u16) as usize;
            if bytes + 2 > max {
                return STATUS_BUFFER_TOO_SMALL;
            }
            core::ptr::read_unaligned(dst.add(8) as *const *mut u16)
        };
        core::ptr::copy_nonoverlapping(w.as_ptr(), buf, w.len());
        *buf.add(w.len()) = 0;
        put(dst as *mut u16, bytes as u16);
    }
    STATUS_SUCCESS
}

extern "win64" fn rtl_unicode_string_to_ansi_string(
    dst: *mut u8,
    src: *const u8,
    alloc: u8,
) -> u32 {
    unsafe {
        let len = core::ptr::read_unaligned(src as *const u16) as usize / 2;
        let p = core::ptr::read_unaligned(src.add(8) as *const *const u16);
        let s = String::from_utf16_lossy(core::slice::from_raw_parts(p, len));
        let b = s.as_bytes();
        let buf = if alloc != 0 {
            let m = kernel32::heap_alloc(0, 0, b.len() + 1) as *mut u8;
            put(dst.add(2) as *mut u16, (b.len() + 1) as u16);
            put(dst.add(8) as *mut *mut u8, m);
            m
        } else {
            let max = core::ptr::read_unaligned(dst.add(2) as *const u16) as usize;
            if b.len() + 1 > max {
                return STATUS_BUFFER_TOO_SMALL;
            }
            core::ptr::read_unaligned(dst.add(8) as *const *mut u8)
        };
        core::ptr::copy_nonoverlapping(b.as_ptr(), buf, b.len());
        *buf.add(b.len()) = 0;
        put(dst as *mut u16, b.len() as u16);
    }
    STATUS_SUCCESS
}

extern "win64" fn rtl_multi_byte_to_unicode_n(
    dst: *mut u16,
    max_bytes: u32,
    out_bytes: *mut u32,
    src: *const u8,
    src_bytes: u32,
) -> u32 {
    let s =
        String::from_utf8_lossy(unsafe { core::slice::from_raw_parts(src, src_bytes as usize) });
    let w: Vec<u16> = s.encode_utf16().collect();
    let n = w.len().min(max_bytes as usize / 2);
    unsafe {
        core::ptr::copy_nonoverlapping(w.as_ptr(), dst, n);
        put(out_bytes, (n * 2) as u32);
    }
    STATUS_SUCCESS
}

extern "win64" fn rtl_unicode_to_multi_byte_n(
    dst: *mut u8,
    max: u32,
    out: *mut u32,
    src: *const u16,
    src_bytes: u32,
) -> u32 {
    let s = String::from_utf16_lossy(unsafe {
        core::slice::from_raw_parts(src, src_bytes as usize / 2)
    });
    let n = s.len().min(max as usize);
    unsafe {
        core::ptr::copy_nonoverlapping(s.as_ptr(), dst, n);
        put(out, n as u32);
    }
    STATUS_SUCCESS
}

// --- version / environment -------------------------------------------------------------

extern "win64" fn rtl_get_version(info: *mut u8) -> u32 {
    if info.is_null() {
        return STATUS_INVALID_PARAMETER;
    }
    let f = kernel32::resolve("GetVersionExW").unwrap();
    let g: extern "win64" fn(*mut u8) -> i32 = unsafe { core::mem::transmute(f) };
    g(info);
    STATUS_SUCCESS
}

extern "win64" fn rtl_get_nt_version_numbers(major: *mut u32, minor: *mut u32, build: *mut u32) {
    unsafe {
        put(major, nt::OS_MAJOR);
        put(minor, nt::OS_MINOR);
        put(build, 0xF000_0000 | nt::OS_BUILD);
    }
}

extern "win64" fn nt_current_teb() -> usize {
    nt::current_teb()
}

extern "win64" fn rtl_get_current_peb() -> usize {
    nt::peb()
}

// --- debugging output ------------------------------------------------------------------------

extern "win64" fn dbg_print_impl(args: *const u64) -> u64 {
    if win32::trace_enabled() || std::env::var_os("PELOADER_DEBUG_OUTPUT").is_some() {
        let fmt = unsafe { *args } as *const u8;
        let mut va = crate::fmt::VaList::new(unsafe { args.add(1) });
        let text = unsafe { crate::fmt::format_c(fmt, &mut va, crate::fmt::Flavor::Msvcrt) };
        eprint!("[DbgPrint] {}", String::from_utf8_lossy(&text));
    }
    0
}

extern "win64" fn dbg_print_ex_impl(args: *const u64) -> u64 {
    // DbgPrintEx(component, level, fmt, ...)
    dbg_print_impl(unsafe { args.add(2) })
}

extern "win64" fn v_dbg_print_ex_with_prefix(
    _prefix: *const c_char,
    _comp: u32,
    _level: u32,
    fmt: *const u8,
    va: *const u64,
) -> u32 {
    if win32::trace_enabled() || std::env::var_os("PELOADER_DEBUG_OUTPUT").is_some() {
        let mut list = crate::fmt::VaList::new(va);
        let text = unsafe { crate::fmt::format_c(fmt, &mut list, crate::fmt::Flavor::Msvcrt) };
        eprint!("[DbgPrint] {}", String::from_utf8_lossy(&text));
    }
    0
}

extern "win64" fn ldr_add_ref_dll(_flags: u32, _module: usize) -> u32 {
    STATUS_SUCCESS
}

extern "win64" fn status_not_implemented() -> u32 {
    STATUS_NOT_IMPLEMENTED
}

extern "win64" fn rtl_exit_user_process(code: u32) {
    kernel32::exit_process(code);
}

// --- random --------------------------------------------------------------------------------

extern "win64" fn rtl_random(seed: *mut u32) -> u32 {
    if seed.is_null() {
        return 0;
    }
    unsafe {
        *seed = seed
            .read()
            .wrapping_mul(0x7FFF_FFED)
            .wrapping_add(0x7FFF_FFC3)
            % 0x7FFF_FFFF;
        *seed
    }
}

/// Fills `buf` with random bytes from the kernel (RtlGenRandom / BCryptGenRandom).
pub fn random_bytes(buf: &mut [u8]) -> bool {
    use std::io::Read;
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(buf))
        .is_ok()
}

/// RtlVerifyVersionInfo: STATUS_SUCCESS or STATUS_REVISION_MISMATCH.
extern "win64" fn rtl_verify_version_info(info: *const u8, type_mask: u32, cond: u64) -> u32 {
    if info.is_null() || type_mask == 0 || cond == 0 {
        return 0xC000_000D;
    }
    if unsafe { kernel32::version_matches(info, type_mask, cond, true) } {
        0
    } else {
        0xC000_0059
    }
}

/// Data export: NlsMbCodePageTag (FALSE: the ANSI code page is not DBCS).
static NLS_MB_CODE_PAGE_TAG: u8 = 0;

pub fn resolve(name: &str) -> Option<usize> {
    if let Some(a) = resolve_kernel32_forward(name) {
        return Some(a);
    }
    Some(match name {
        "RtlZeroMemory" => a!(rtl_zero_memory),
        "RtlFillMemory" => a!(rtl_fill_memory),
        "RtlMoveMemory" | "RtlCopyMemory" | "memmove" | "memcpy" => crate::crt::resolve("memmove")?,
        "RtlCompareMemory" => a!(rtl_compare_memory),
        "RtlAllocateHeap" => a!(rtl_allocate_heap),
        "RtlFreeHeap" => a!(rtl_free_heap),
        "RtlReAllocateHeap" => a!(rtl_re_allocate_heap),
        "RtlSizeHeap" => a!(rtl_size_heap),
        "RtlCreateHeap" => a!(rtl_create_heap),
        "RtlDestroyHeap" => a!(rtl_destroy_heap),
        "RtlGetLastWin32Error" => a!(rtl_get_last_win32_error),
        "RtlSetLastWin32Error" | "RtlRestoreLastWin32Error" => a!(rtl_set_last_win32_error),
        "RtlNtStatusToDosError" | "RtlNtStatusToDosErrorNoTeb" => a!(rtl_nt_status_to_dos_error),
        "NtQuerySystemTime" | "ZwQuerySystemTime" => a!(nt_query_system_time),
        "RtlTimeToSecondsSince1970" => a!(rtl_time_to_seconds_since_1970),
        "RtlSecondsSince1970ToTime" => a!(rtl_seconds_since_1970_to_time),
        "NtQueryPerformanceCounter" | "RtlQueryPerformanceCounter" => {
            a!(nt_query_performance_counter)
        }
        "NtDelayExecution" | "ZwDelayExecution" => a!(nt_delay_execution),
        "NtYieldExecution" | "ZwYieldExecution" => a!(nt_yield_execution),
        "NtTerminateProcess" | "ZwTerminateProcess" => a!(nt_terminate_process),
        "NtClose" | "ZwClose" => a!(nt_close),
        "NtQueryInformationProcess" | "ZwQueryInformationProcess" => {
            a!(nt_query_information_process)
        }
        "NtQueryInformationFile" | "ZwQueryInformationFile" => a!(nt_query_information_file),
        "NtWriteFile" | "ZwWriteFile" => a!(nt_write_file),
        "NtReadFile" | "ZwReadFile" => a!(nt_read_file),
        "NtAllocateVirtualMemory" | "ZwAllocateVirtualMemory" => a!(nt_allocate_virtual_memory),
        "NtFreeVirtualMemory" | "ZwFreeVirtualMemory" => a!(nt_free_virtual_memory),
        "NtProtectVirtualMemory" | "ZwProtectVirtualMemory" => a!(nt_protect_virtual_memory),
        "RtlInitializeBitMap" => a!(rtl_initialize_bitmap),
        "RtlSetBits" => a!(rtl_set_bits),
        "RtlClearBits" => a!(rtl_clear_bits),
        "RtlAreBitsSet" => a!(rtl_are_bits_set),
        "RtlAreBitsClear" => a!(rtl_are_bits_clear),
        "RtlFindClearBitsAndSet" => a!(rtl_find_clear_bits_and_set),
        "RtlInitUnicodeString" => a!(rtl_init_unicode_string),
        "RtlInitAnsiString" | "RtlInitString" => a!(rtl_init_ansi_string),
        "RtlFreeUnicodeString" | "RtlFreeAnsiString" => a!(rtl_free_unicode_string),
        "RtlAnsiStringToUnicodeString" => a!(rtl_ansi_string_to_unicode_string),
        "RtlUnicodeStringToAnsiString" => a!(rtl_unicode_string_to_ansi_string),
        "RtlMultiByteToUnicodeN" | "RtlOemToUnicodeN" => a!(rtl_multi_byte_to_unicode_n),
        "RtlUnicodeToMultiByteN" | "RtlUnicodeToOemN" => a!(rtl_unicode_to_multi_byte_n),
        "RtlGetVersion" => a!(rtl_get_version),
        "RtlVerifyVersionInfo" => a!(rtl_verify_version_info),
        "VerSetConditionMask" => kernel32::resolve("VerSetConditionMask")?,
        "RtlGetNtVersionNumbers" => a!(rtl_get_nt_version_numbers),
        "NtCurrentTeb" => a!(nt_current_teb),
        "RtlGetCurrentPeb" => a!(rtl_get_current_peb),
        "DbgPrint" => crate::stubs::make_va_thunk(dbg_print_impl as *const () as usize),
        "DbgPrintEx" => crate::stubs::make_va_thunk(dbg_print_ex_impl as *const () as usize),
        "vDbgPrintExWithPrefix" | "vDbgPrintEx" => a!(v_dbg_print_ex_with_prefix),
        "LdrAddRefDll" => a!(ldr_add_ref_dll),
        "RtlExitUserProcess" => a!(rtl_exit_user_process),
        "RtlRandom" | "RtlRandomEx" | "RtlUniform" => a!(rtl_random),
        "NlsMbCodePageTag" | "NlsMbOemCodePageTag" => &NLS_MB_CODE_PAGE_TAG as *const u8 as usize,
        "RtlEnterCriticalSection"
        | "RtlLeaveCriticalSection"
        | "RtlInitializeCriticalSection"
        | "RtlDeleteCriticalSection"
        | "RtlTryEnterCriticalSection"
        | "RtlInitializeCriticalSectionEx"
        | "RtlInitializeCriticalSectionAndSpinCount" => {
            kernel32::resolve(&name.replacen("Rtl", "", 1))?
        }
        "RtlAcquireSRWLockExclusive"
        | "RtlAcquireSRWLockShared"
        | "RtlReleaseSRWLockExclusive"
        | "RtlReleaseSRWLockShared"
        | "RtlInitializeSRWLock"
        | "RtlTryAcquireSRWLockExclusive"
        | "RtlTryAcquireSRWLockShared"
        | "RtlInitializeConditionVariable"
        | "RtlWakeConditionVariable"
        | "RtlWakeAllConditionVariable"
        | "RtlSleepConditionVariableCS"
        | "RtlSleepConditionVariableSRW" => kernel32::resolve(&name.replacen("Rtl", "", 1))?,
        "NtCreateFile"
        | "NtOpenFile"
        | "NtCreateSection"
        | "NtMapViewOfSection"
        | "NtOpenKey"
        | "NtQueryValueKey"
        | "NtSetInformationFile"
        | "NtQueryDirectoryFile"
        | "NtDeviceIoControlFile" => {
            a!(status_not_implemented)
        }
        _ => {
            // ntdll also exports many C runtime functions.
            return crate::crt::resolve(name);
        }
    })
}

/// Functions kernel32 forwards to ntdll (exception handling & unwinding).
pub fn resolve_kernel32_forward(name: &str) -> Option<usize> {
    Some(match name {
        "RtlCaptureContext" | "RtlCaptureContext2" => seh::capture_context_addr(),
        "RtlRestoreContext" => seh::restore_context_addr(),
        "RtlLookupFunctionEntry" => a!(seh::rtl_lookup_function_entry),
        "RtlVirtualUnwind" => a!(seh::rtl_virtual_unwind),
        "RtlUnwindEx" => seh::unwind_ex_addr(),
        "RtlUnwind" => seh::unwind_addr(),
        "RtlRaiseException" => a!(seh::rtl_raise_exception),
        "RaiseException" => seh::raise_exception_addr(),
        "RtlPcToFileHeader" => a!(seh::rtl_pc_to_file_header),
        "RtlAddFunctionTable" => a!(seh::rtl_add_function_table),
        "RtlDeleteFunctionTable" => a!(seh::rtl_delete_function_table),
        "RtlInstallFunctionTableCallback" => a!(seh::rtl_install_function_table_callback),
        "AddVectoredExceptionHandler"
        | "RtlAddVectoredExceptionHandler"
        | "AddVectoredContinueHandler" => {
            a!(seh::add_vectored_exception_handler)
        }
        "RemoveVectoredExceptionHandler"
        | "RtlRemoveVectoredExceptionHandler"
        | "RemoveVectoredContinueHandler" => {
            a!(seh::remove_vectored_exception_handler)
        }
        "__C_specific_handler" => a!(seh::c_specific_handler),
        "RtlUnwind2" => return None,
        _ => return None,
    })
}

pub fn random_fill(p: *mut u8, len: usize) -> bool {
    if p.is_null() {
        return false;
    }
    random_bytes(unsafe { core::slice::from_raw_parts_mut(p, len) })
}

#[allow(dead_code)]
pub fn debug_string(p: *const c_char) -> String {
    unsafe { ansi_ptr_to_string(p) }
}
