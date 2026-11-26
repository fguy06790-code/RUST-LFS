//! Minimal Linux x86-64 libc / libdl FFI bindings (zero external crates).
#![allow(dead_code)]

use std::os::raw::{c_char, c_int, c_long, c_ulong, c_void};

pub const PROT_NONE: c_int = 0x0;
pub const PROT_READ: c_int = 0x1;
pub const PROT_WRITE: c_int = 0x2;
pub const PROT_EXEC: c_int = 0x4;

pub const MAP_PRIVATE: c_int = 0x02;
pub const MAP_FIXED: c_int = 0x10;
pub const MAP_ANONYMOUS: c_int = 0x20;
pub const MAP_NORESERVE: c_int = 0x4000;
pub const MAP_FIXED_NOREPLACE: c_int = 0x10_0000;

pub const MADV_DONTNEED: c_int = 4;

pub const RTLD_NOW: c_int = 2;
pub const RTLD_LOCAL: c_int = 0;

pub const SYS_ARCH_PRCTL: c_long = 158;
pub const SYS_GETTID: c_long = 186;
pub const ARCH_SET_GS: c_ulong = 0x1001;

pub const SC_NPROCESSORS_ONLN: c_int = 84;
pub const SC_PHYS_PAGES: c_int = 85;
pub const SC_AVPHYS_PAGES: c_int = 86;

pub const TIOCGWINSZ: c_ulong = 0x5413;

pub const SIGILL: c_int = 4;
pub const SIGTRAP: c_int = 5;
pub const SIGABRT: c_int = 6;
pub const SIGBUS: c_int = 7;
pub const SIGFPE: c_int = 8;
pub const SIGSEGV: c_int = 11;
pub const SA_SIGINFO: c_ulong = 4;
pub const SA_ONSTACK: c_ulong = 0x0800_0000;
pub const SA_RESTORER: c_ulong = 0x0400_0000;

pub fn map_failed() -> *mut c_void {
    (!0usize) as *mut c_void
}

/// Opaque storage for glibc's `pthread_attr_t` (56 bytes on x86-64).
#[repr(C)]
pub struct PthreadAttr {
    pub opaque: [u64; 8],
}

#[repr(C)]
#[derive(Default)]
pub struct WinSize {
    pub ws_row: u16,
    pub ws_col: u16,
    pub ws_xpixel: u16,
    pub ws_ypixel: u16,
}

/// glibc `struct tm`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Tm {
    pub tm_sec: c_int,
    pub tm_min: c_int,
    pub tm_hour: c_int,
    pub tm_mday: c_int,
    pub tm_mon: c_int,
    pub tm_year: c_int,
    pub tm_wday: c_int,
    pub tm_yday: c_int,
    pub tm_isdst: c_int,
    pub tm_gmtoff: c_long,
    pub tm_zone: *const c_char,
}

impl Tm {
    pub fn zeroed() -> Self {
        // SAFETY: `struct tm` is plain old data; all-zero is a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Kernel `struct sigaction` layout as used by glibc's `sigaction()` wrapper.
#[repr(C)]
pub struct SigAction {
    pub sa_sigaction: usize,
    pub sa_mask: [u64; 16],
    pub sa_flags: c_int,
    pub sa_restorer: usize,
}

/// glibc `struct statvfs` (x86-64).
#[repr(C)]
pub struct Statvfs {
    pub f_bsize: u64,
    pub f_frsize: u64,
    pub f_blocks: u64,
    pub f_bfree: u64,
    pub f_bavail: u64,
    pub f_files: u64,
    pub f_ffree: u64,
    pub f_favail: u64,
    pub f_fsid: u64,
    pub f_flag: u64,
    pub f_namemax: u64,
    pub spare: [i32; 6],
}

#[repr(C)]
pub struct StackT {
    pub ss_sp: *mut c_void,
    pub ss_flags: c_int,
    pub ss_size: usize,
}

extern "C" {
    pub fn mmap(
        addr: *mut c_void,
        length: usize,
        prot: c_int,
        flags: c_int,
        fd: c_int,
        offset: isize,
    ) -> *mut c_void;

    pub fn munmap(addr: *mut c_void, length: usize) -> c_int;

    pub fn mprotect(addr: *mut c_void, len: usize, prot: c_int) -> c_int;
    pub fn msync(addr: *mut c_void, len: usize, flags: c_int) -> c_int;
    pub fn madvise(addr: *mut c_void, len: usize, advice: c_int) -> c_int;

    pub fn write(fd: c_int, buf: *const c_void, count: usize) -> isize;
    pub fn read(fd: c_int, buf: *mut c_void, count: usize) -> isize;
    pub fn isatty(fd: c_int) -> c_int;
    pub fn ioctl(fd: c_int, request: c_ulong, ...) -> c_int;

    pub fn malloc(size: usize) -> *mut c_void;
    pub fn calloc(nmemb: usize, size: usize) -> *mut c_void;
    pub fn realloc(ptr: *mut c_void, size: usize) -> *mut c_void;
    pub fn free(ptr: *mut c_void);
    pub fn malloc_usable_size(ptr: *mut c_void) -> usize;

    pub fn syscall(number: c_long, ...) -> c_long;
    pub fn getpid() -> c_int;
    pub fn sysconf(name: c_int) -> c_long;
    pub fn gethostname(name: *mut c_char, len: usize) -> c_int;
    pub fn localtime_r(timep: *const i64, result: *mut Tm) -> *mut Tm;
    pub fn _exit(status: c_int) -> !;

    pub fn pthread_self() -> usize;
    pub fn pthread_getattr_np(thread: usize, attr: *mut PthreadAttr) -> c_int;
    pub fn pthread_attr_getstack(
        attr: *const PthreadAttr,
        stackaddr: *mut *mut c_void,
        stacksize: *mut usize,
    ) -> c_int;
    pub fn pthread_attr_destroy(attr: *mut PthreadAttr) -> c_int;

    pub fn statvfs(path: *const c_char, buf: *mut Statvfs) -> c_int;
    pub fn pipe(fds: *mut c_int) -> c_int;

    pub fn sigaction(signum: c_int, act: *const SigAction, oldact: *mut SigAction) -> c_int;
    pub fn sigaltstack(ss: *const StackT, old: *mut StackT) -> c_int;
    pub fn raise(sig: c_int) -> c_int;
}

#[link(name = "dl")]
extern "C" {
    pub fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
    pub fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    pub fn dlerror() -> *const c_char;
}

/// Linux thread id of the calling thread.
pub fn gettid() -> u32 {
    unsafe { syscall(SYS_GETTID) as u32 }
}

/// Points the GS segment base of the calling thread at `base` (Windows x64 keeps the TEB there).
pub fn set_gs_base(base: usize) -> bool {
    unsafe { syscall(SYS_ARCH_PRCTL, ARCH_SET_GS, base as c_ulong) == 0 }
}

/// Lowest and highest address of the calling thread's stack.
pub fn current_stack_bounds() -> Option<(usize, usize)> {
    unsafe {
        let mut attr = PthreadAttr { opaque: [0; 8] };
        if pthread_getattr_np(pthread_self(), &mut attr) != 0 {
            return None;
        }
        let mut addr: *mut c_void = core::ptr::null_mut();
        let mut size: usize = 0;
        let rc = pthread_attr_getstack(&attr, &mut addr, &mut size);
        pthread_attr_destroy(&mut attr);
        if rc != 0 || addr.is_null() {
            return None;
        }
        Some((addr as usize, addr as usize + size))
    }
}

pub fn page_size() -> usize {
    4096
}
