//! Built-in Microsoft C runtime (msvcrt.dll / ucrtbase.dll / api-ms-win-crt-*).
//!
//! Used when no real C runtime DLL is available (a user-imported Windows copy in
//! `C:\windows\system32`, or LiberNT's in /usr/lib/peloader/sys32). It covers what
//! MinGW-w64 and simple MSVC programs need: startup & exit, stdio, low-level I/O,
//! strings, conversions, ctype, memory, time, math, setjmp/longjmp and the UCRT
//! `__stdio_common_*` entry points.
#![allow(clippy::missing_safety_doc)]

use std::collections::HashMap;
use std::ffi::{CStr, CString};
use std::io::{Seek, SeekFrom, Write};
use std::os::raw::{c_char, c_int, c_void};
use std::sync::{Mutex, OnceLock};

use crate::fmt::{self, Flavor, VaList};
use crate::handles::{self, Obj};
use crate::kernel32::{self, civil_from_days, days_from_civil, local_offset_secs};
use crate::stubs::make_va_thunk;
use crate::winpath::{self, ansi_ptr_to_string, wide_ptr_to_string, win_to_unix};
use crate::{kernel32_io, sys};

macro_rules! a {
    ($f:expr) => {
        $f as *const () as usize
    };
}

const EOF: i32 = -1;
const FILE_SIZE: usize = 48;
const IOB_ENTRIES: usize = 20;

// errno values
const ENOENT: i32 = 2;
const EBADF: i32 = 9;
const EACCES: i32 = 13;
const EEXIST: i32 = 17;
const EINVAL: i32 = 22;
const ERANGE: i32 = 34;

// ---------------------------------------------------------------------------
// errno
// ---------------------------------------------------------------------------

thread_local! {
    static ERRNO: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static DOSERRNO: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn errno_ptr() -> *mut i32 {
    ERRNO.with(|e| {
        if e.get() == 0 {
            e.set(Box::into_raw(Box::new(0i32)) as usize);
        }
        e.get() as *mut i32
    })
}

fn set_errno(v: i32) {
    unsafe { *errno_ptr() = v };
}

extern "win64" fn crt_errno() -> *mut i32 {
    errno_ptr()
}

extern "win64" fn crt_doserrno() -> *mut u32 {
    DOSERRNO.with(|e| {
        if e.get() == 0 {
            e.set(Box::into_raw(Box::new(0u32)) as usize);
        }
        e.get() as *mut u32
    })
}

fn errno_from_io(e: &std::io::Error) -> i32 {
    match e.kind() {
        std::io::ErrorKind::NotFound => ENOENT,
        std::io::ErrorKind::PermissionDenied => EACCES,
        std::io::ErrorKind::AlreadyExists => EEXIST,
        _ => e.raw_os_error().unwrap_or(EINVAL),
    }
}

// ---------------------------------------------------------------------------
// Startup data (argv, environment, command line)
// ---------------------------------------------------------------------------

struct Args {
    argc: i32,
    argv: Vec<*mut c_char>,
    wargv: Vec<*mut u16>,
    envp: Vec<*mut c_char>,
    wenvp: Vec<*mut u16>,
}

unsafe impl Send for Args {}
unsafe impl Sync for Args {}

fn leak_c(s: &str) -> *mut c_char {
    CString::new(s.replace('\0', " "))
        .unwrap_or_default()
        .into_raw()
}

fn leak_w(s: &str) -> *mut u16 {
    let mut v = winpath::to_wide_nul(s);
    let p = v.as_mut_ptr();
    core::mem::forget(v);
    p
}

fn args() -> &'static Args {
    static A: OnceLock<Args> = OnceLock::new();
    A.get_or_init(|| {
        let list = winpath::split_command_line(&kernel32::command_line());
        let mut argv: Vec<*mut c_char> = list.iter().map(|a| leak_c(a)).collect();
        let mut wargv: Vec<*mut u16> = list.iter().map(|a| leak_w(a)).collect();
        argv.push(core::ptr::null_mut());
        wargv.push(core::ptr::null_mut());
        let mut vars: Vec<String> = std::env::vars()
            .map(|(k, v)| format!("{}={}", k, v))
            .collect();
        vars.sort_by_key(|v| v.to_uppercase());
        let mut envp: Vec<*mut c_char> = vars.iter().map(|v| leak_c(v)).collect();
        let mut wenvp: Vec<*mut u16> = vars.iter().map(|v| leak_w(v)).collect();
        envp.push(core::ptr::null_mut());
        wenvp.push(core::ptr::null_mut());
        Args {
            argc: list.len() as i32,
            argv,
            wargv,
            envp,
            wenvp,
        }
    })
}

/// Exported data objects (programs import their *addresses*).
#[repr(C)]
struct CrtData {
    commode: i32,
    fmode: i32,
    argc: i32,
    mb_cur_max: i32,
    argv: usize,
    wargv: usize,
    environ: usize,
    wenviron: usize,
    initenv: usize,
    winitenv: usize,
    acmdln: usize,
    wcmdln: usize,
    pgmptr: usize,
    wpgmptr: usize,
    huge: f64,
    timezone: i32,
    daylight: i32,
    dstbias: i32,
    tzname: [usize; 2],
    pctype: usize,
    pwctype: usize,
}

static mut DATA: CrtData = CrtData {
    commode: 0,
    fmode: 0,
    argc: 0,
    mb_cur_max: 1,
    argv: 0,
    wargv: 0,
    environ: 0,
    wenviron: 0,
    initenv: 0,
    winitenv: 0,
    acmdln: 0,
    wcmdln: 0,
    pgmptr: 0,
    wpgmptr: 0,
    huge: f64::INFINITY,
    timezone: 0,
    daylight: 0,
    dstbias: -3600,
    tzname: [0, 0],
    pctype: 0,
    pwctype: 0,
};

fn data() -> *mut CrtData {
    static INIT: OnceLock<()> = OnceLock::new();
    let d = core::ptr::addr_of_mut!(DATA);
    INIT.get_or_init(|| unsafe {
        let a = args();
        (*d).argc = a.argc;
        (*d).argv = a.argv.as_ptr() as usize;
        (*d).wargv = a.wargv.as_ptr() as usize;
        (*d).environ = a.envp.as_ptr() as usize;
        (*d).wenviron = a.wenvp.as_ptr() as usize;
        (*d).initenv = (*d).environ;
        (*d).winitenv = (*d).wenviron;
        let cmd = kernel32::command_line();
        (*d).acmdln = leak_c(&cmd) as usize;
        (*d).wcmdln = leak_w(&cmd) as usize;
        let exe = crate::loader::main_exe_win_path().unwrap_or_default();
        (*d).pgmptr = leak_c(&exe) as usize;
        (*d).wpgmptr = leak_w(&exe) as usize;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        (*d).timezone = -(local_offset_secs(now) as i32);
        (*d).tzname = [leak_c("UTC") as usize, leak_c("UTC") as usize];
        (*d).pctype = ctype_table().as_ptr().add(1) as usize;
        (*d).pwctype = ctype_table().as_ptr().add(1) as usize;
    });
    d
}

// ---------------------------------------------------------------------------
// ctype table (C locale)
// ---------------------------------------------------------------------------

const UPPER: u16 = 0x1;
const LOWER: u16 = 0x2;
const DIGIT: u16 = 0x4;
const SPACE: u16 = 0x8;
const PUNCT: u16 = 0x10;
const CONTROL: u16 = 0x20;
const BLANK: u16 = 0x40;
const HEX: u16 = 0x80;
const ALPHA: u16 = 0x100;

fn ctype_of(c: u8) -> u16 {
    let mut t = 0;
    if c.is_ascii_uppercase() {
        t |= UPPER | ALPHA;
    }
    if c.is_ascii_lowercase() {
        t |= LOWER | ALPHA;
    }
    if c.is_ascii_digit() {
        t |= DIGIT;
    }
    if matches!(c, b' ' | b'\t' | b'\n' | 0x0B | 0x0C | b'\r') {
        t |= SPACE;
    }
    if c.is_ascii_punctuation() {
        t |= PUNCT;
    }
    if c.is_ascii_control() {
        t |= CONTROL;
    }
    if c == b' ' || c == b'\t' {
        t |= BLANK;
    }
    if c.is_ascii_hexdigit() {
        t |= HEX;
    }
    t
}

/// 257 entries: index 0 is EOF (-1), then 0..=255.
fn ctype_table() -> &'static [u16; 257] {
    static T: OnceLock<[u16; 257]> = OnceLock::new();
    T.get_or_init(|| {
        let mut t = [0u16; 257];
        for c in 0..=255u8 {
            t[c as usize + 1] = if c < 128 { ctype_of(c) } else { 0 };
        }
        t
    })
}

fn is_ctype(c: i32, mask: u16) -> i32 {
    if !(-1..=255).contains(&c) {
        return 0;
    }
    (ctype_table()[(c + 1) as usize] & mask) as i32
}

extern "win64" fn crt_isalpha(c: i32) -> i32 {
    is_ctype(c, ALPHA)
}
extern "win64" fn crt_isdigit(c: i32) -> i32 {
    is_ctype(c, DIGIT)
}
extern "win64" fn crt_isalnum(c: i32) -> i32 {
    is_ctype(c, ALPHA | DIGIT)
}
extern "win64" fn crt_isspace(c: i32) -> i32 {
    is_ctype(c, SPACE)
}
extern "win64" fn crt_isupper(c: i32) -> i32 {
    is_ctype(c, UPPER)
}
extern "win64" fn crt_islower(c: i32) -> i32 {
    is_ctype(c, LOWER)
}
extern "win64" fn crt_isxdigit(c: i32) -> i32 {
    is_ctype(c, HEX)
}
extern "win64" fn crt_ispunct(c: i32) -> i32 {
    is_ctype(c, PUNCT)
}
extern "win64" fn crt_iscntrl(c: i32) -> i32 {
    is_ctype(c, CONTROL)
}
extern "win64" fn crt_isblank(c: i32) -> i32 {
    is_ctype(c, BLANK)
}
extern "win64" fn crt_isprint(c: i32) -> i32 {
    ((0x20..0x7F).contains(&c)) as i32
}
extern "win64" fn crt_isgraph(c: i32) -> i32 {
    ((0x21..0x7F).contains(&c)) as i32
}
extern "win64" fn crt_isctype(c: i32, mask: i32) -> i32 {
    is_ctype(c, mask as u16)
}
extern "win64" fn crt_toupper(c: i32) -> i32 {
    if (b'a' as i32..=b'z' as i32).contains(&c) {
        c - 32
    } else {
        c
    }
}
extern "win64" fn crt_tolower(c: i32) -> i32 {
    if (b'A' as i32..=b'Z' as i32).contains(&c) {
        c + 32
    } else {
        c
    }
}
extern "win64" fn crt_pctype_func() -> *const u16 {
    unsafe { ctype_table().as_ptr().add(1) }
}

fn wchar(c: u32) -> char {
    char::from_u32(c & 0xFFFF).unwrap_or('\0')
}
extern "win64" fn crt_iswalpha(c: u32) -> i32 {
    wchar(c).is_alphabetic() as i32
}
extern "win64" fn crt_iswdigit(c: u32) -> i32 {
    wchar(c).is_ascii_digit() as i32
}
extern "win64" fn crt_iswalnum(c: u32) -> i32 {
    wchar(c).is_alphanumeric() as i32
}
extern "win64" fn crt_iswspace(c: u32) -> i32 {
    wchar(c).is_whitespace() as i32
}
extern "win64" fn crt_iswupper(c: u32) -> i32 {
    wchar(c).is_uppercase() as i32
}
extern "win64" fn crt_iswlower(c: u32) -> i32 {
    wchar(c).is_lowercase() as i32
}
extern "win64" fn crt_iswxdigit(c: u32) -> i32 {
    wchar(c).is_ascii_hexdigit() as i32
}
extern "win64" fn crt_iswpunct(c: u32) -> i32 {
    let ch = wchar(c);
    (!ch.is_alphanumeric() && !ch.is_whitespace() && !ch.is_control() && ch != '\0') as i32
}
extern "win64" fn crt_iswprint(c: u32) -> i32 {
    (!wchar(c).is_control()) as i32
}
extern "win64" fn crt_iswcntrl(c: u32) -> i32 {
    wchar(c).is_control() as i32
}
extern "win64" fn crt_iswctype(c: u32, mask: u16) -> i32 {
    let ch = wchar(c);
    let mut t = 0u16;
    if ch.is_uppercase() {
        t |= UPPER | ALPHA;
    }
    if ch.is_lowercase() {
        t |= LOWER | ALPHA;
    }
    if ch.is_alphabetic() {
        t |= ALPHA;
    }
    if ch.is_ascii_digit() {
        t |= DIGIT;
    }
    if ch.is_whitespace() {
        t |= SPACE;
    }
    if ch.is_ascii_punctuation() {
        t |= PUNCT;
    }
    if ch.is_control() {
        t |= CONTROL;
    }
    if ch == ' ' || ch == '\t' {
        t |= BLANK;
    }
    if ch.is_ascii_hexdigit() {
        t |= HEX;
    }
    (t & mask) as i32
}
extern "win64" fn crt_towupper(c: u32) -> u32 {
    let up: Vec<char> = wchar(c).to_uppercase().collect();
    if up.len() == 1 && (up[0] as u32) < 0x10000 {
        up[0] as u32
    } else {
        c
    }
}
extern "win64" fn crt_towlower(c: u32) -> u32 {
    let low: Vec<char> = wchar(c).to_lowercase().collect();
    if low.len() == 1 && (low[0] as u32) < 0x10000 {
        low[0] as u32
    } else {
        c
    }
}

// ---------------------------------------------------------------------------
// Process startup & exit
// ---------------------------------------------------------------------------

static ATEXIT: Mutex<Vec<usize>> = Mutex::new(Vec::new());
static EXITING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

extern "win64" fn crt_getmainargs(
    argc: *mut i32,
    argv: *mut usize,
    envp: *mut usize,
    _wild: i32,
    _si: *mut c_void,
) -> i32 {
    let d = data();
    unsafe {
        if !argc.is_null() {
            *argc = (*d).argc;
        }
        if !argv.is_null() {
            *argv = (*d).argv;
        }
        if !envp.is_null() {
            *envp = (*d).environ;
        }
    }
    0
}

extern "win64" fn crt_wgetmainargs(
    argc: *mut i32,
    argv: *mut usize,
    envp: *mut usize,
    _wild: i32,
    _si: *mut c_void,
) -> i32 {
    let d = data();
    unsafe {
        if !argc.is_null() {
            *argc = (*d).argc;
        }
        if !argv.is_null() {
            *argv = (*d).wargv;
        }
        if !envp.is_null() {
            *envp = (*d).wenviron;
        }
    }
    0
}

extern "win64" fn crt_initterm(begin: *const usize, end: *const usize) {
    let mut p = begin;
    while p < end {
        let f = unsafe { *p };
        if f != 0 {
            let func: extern "win64" fn() = unsafe { core::mem::transmute(f) };
            func();
        }
        p = unsafe { p.add(1) };
    }
}

extern "win64" fn crt_initterm_e(begin: *const usize, end: *const usize) -> i32 {
    let mut p = begin;
    while p < end {
        let f = unsafe { *p };
        if f != 0 {
            let func: extern "win64" fn() -> i32 = unsafe { core::mem::transmute(f) };
            let r = func();
            if r != 0 {
                return r;
            }
        }
        p = unsafe { p.add(1) };
    }
    0
}

extern "win64" fn crt_atexit(f: usize) -> i32 {
    ATEXIT.lock().unwrap().push(f);
    0
}

extern "win64" fn crt_onexit(f: usize) -> usize {
    ATEXIT.lock().unwrap().push(f);
    f
}

extern "win64" fn crt_dllonexit(f: usize, _b: *mut usize, _e: *mut usize) -> usize {
    crt_onexit(f)
}

extern "win64" fn crt_register_onexit_function(_table: *mut c_void, f: usize) -> i32 {
    crt_atexit(f)
}

extern "win64" fn crt_zero_status(_p: *mut c_void) -> i32 {
    0
}

fn run_atexit() {
    loop {
        let next = ATEXIT.lock().unwrap().pop();
        match next {
            Some(f) => {
                let func: extern "win64" fn() = unsafe { core::mem::transmute(f) };
                func();
            }
            None => break,
        }
    }
}

extern "win64" fn crt_exit(code: i32) -> ! {
    if !EXITING.swap(true, std::sync::atomic::Ordering::SeqCst) {
        run_atexit();
    }
    flush_all();
    kernel32::exit_process(code as u32)
}

extern "win64" fn crt_quick_exit(code: i32) -> ! {
    flush_all();
    kernel32::exit_process(code as u32)
}

extern "win64" fn crt_cexit() {
    if !EXITING.swap(true, std::sync::atomic::Ordering::SeqCst) {
        run_atexit();
    }
    flush_all();
}

extern "win64" fn crt_c_exit() {
    flush_all();
}

extern "win64" fn crt_amsg_exit(n: i32) -> ! {
    eprintln!("runtime error R60{:02}", n);
    crt_exit(255)
}

extern "win64" fn crt_abort() -> ! {
    let handler = SIGNALS.lock().unwrap().get(&22).copied().unwrap_or(0);
    if handler > 1 {
        let f: extern "win64" fn(i32) = unsafe { core::mem::transmute(handler) };
        f(22);
    }
    eprintln!("\nabnormal program termination");
    flush_all();
    unsafe { sys::_exit(3) }
}

extern "win64" fn crt_set_app_type(_t: i32) {}

extern "win64" fn crt_noop_ptr(_p: usize) -> usize {
    0
}

extern "win64" fn crt_zero() -> i32 {
    0
}

extern "win64" fn crt_configthreadlocale(_flag: i32) -> i32 {
    2 // _DISABLE_PER_THREAD_LOCALE
}

extern "win64" fn crt_purecall() -> ! {
    eprintln!("peloader: pure virtual function call");
    crt_abort()
}

extern "win64" fn crt_invalid_parameter_noinfo() {
    set_errno(EINVAL);
}

extern "win64" fn crt_invalid_parameter_noinfo_noreturn() -> ! {
    eprintln!("peloader: invalid parameter passed to a C runtime function");
    crt_exit(0xC000_0417u32 as i32)
}

static SIGNALS: Mutex<Option<HashMap<i32, usize>>> = Mutex::new(None);

trait SigMap {
    fn get(&self, k: &i32) -> Option<&usize>;
}
impl SigMap for Option<HashMap<i32, usize>> {
    fn get(&self, k: &i32) -> Option<&usize> {
        self.as_ref().and_then(|m| m.get(k))
    }
}

extern "win64" fn crt_signal(sig: i32, handler: usize) -> usize {
    let mut g = SIGNALS.lock().unwrap();
    g.get_or_insert_with(HashMap::new)
        .insert(sig, handler)
        .unwrap_or(0)
}

extern "win64" fn crt_raise(sig: i32) -> i32 {
    let handler = SIGNALS.lock().unwrap().get(&sig).copied().unwrap_or(0);
    match handler {
        1 => 0, // SIG_IGN
        0 => {
            if sig == 22 || sig == 2 || sig == 15 {
                crt_exit(3);
            }
            0
        }
        h => {
            let f: extern "win64" fn(i32) = unsafe { core::mem::transmute(h) };
            f(sig);
            0
        }
    }
}

// --- floating point control ---------------------------------------------------------

extern "win64" fn crt_controlfp(_new: u32, _mask: u32) -> u32 {
    0x0009_001F
}

extern "win64" fn crt_controlfp_s(cur: *mut u32, _new: u32, _mask: u32) -> i32 {
    if !cur.is_null() {
        unsafe { *cur = 0x0009_001F };
    }
    0
}

extern "win64" fn crt_noop() {}

// ---------------------------------------------------------------------------
// Memory
// ---------------------------------------------------------------------------

pub extern "win64" fn crt_malloc(n: usize) -> *mut c_void {
    let p = unsafe { sys::malloc(n.max(1)) };
    if p.is_null() {
        set_errno(12);
    }
    p
}

extern "win64" fn crt_calloc(n: usize, size: usize) -> *mut c_void {
    unsafe { sys::calloc(n.max(1), size.max(1)) }
}

extern "win64" fn crt_realloc(p: *mut c_void, n: usize) -> *mut c_void {
    if n == 0 && !p.is_null() {
        unsafe { sys::free(p) };
        return core::ptr::null_mut();
    }
    unsafe { sys::realloc(p, n.max(1)) }
}

pub extern "win64" fn crt_free(p: *mut c_void) {
    if !p.is_null() {
        unsafe { sys::free(p) };
    }
}

extern "win64" fn crt_msize(p: *mut c_void) -> usize {
    if p.is_null() {
        return usize::MAX;
    }
    unsafe { sys::malloc_usable_size(p) }
}

extern "win64" fn crt_recalloc(p: *mut c_void, n: usize, size: usize) -> *mut c_void {
    let total = n.saturating_mul(size);
    let old = if p.is_null() {
        0
    } else {
        unsafe { sys::malloc_usable_size(p) }
    };
    let q = crt_realloc(p, total);
    if !q.is_null() && total > old {
        unsafe { core::ptr::write_bytes((q as *mut u8).add(old), 0, total - old) };
    }
    q
}

extern "win64" fn crt_aligned_malloc(n: usize, align: usize) -> *mut c_void {
    let align = align.max(16).next_power_of_two();
    let raw = unsafe { sys::malloc(n + align + 8) } as usize;
    if raw == 0 {
        return core::ptr::null_mut();
    }
    let aligned = (raw + 8 + align - 1) & !(align - 1);
    unsafe { *((aligned - 8) as *mut usize) = raw };
    aligned as *mut c_void
}

extern "win64" fn crt_aligned_free(p: *mut c_void) {
    if !p.is_null() {
        unsafe { sys::free(*((p as usize - 8) as *const usize) as *mut c_void) };
    }
}

extern "win64" fn crt_aligned_realloc(p: *mut c_void, n: usize, align: usize) -> *mut c_void {
    let q = crt_aligned_malloc(n, align);
    if !p.is_null() && !q.is_null() {
        let raw = unsafe { *((p as usize - 8) as *const usize) };
        let avail = unsafe { sys::malloc_usable_size(raw as *mut c_void) } - (p as usize - raw);
        unsafe { core::ptr::copy_nonoverlapping(p as *const u8, q as *mut u8, n.min(avail)) };
        crt_aligned_free(p);
    }
    q
}

// ---------------------------------------------------------------------------
// Strings
// ---------------------------------------------------------------------------

unsafe fn clen(s: *const u8) -> usize {
    CStr::from_ptr(s as *const c_char).to_bytes().len()
}

unsafe fn wlen(s: *const u16) -> usize {
    let mut n = 0;
    while *s.add(n) != 0 {
        n += 1;
    }
    n
}

extern "win64" fn crt_strlen(s: *const u8) -> usize {
    unsafe { clen(s) }
}

extern "win64" fn crt_strnlen(s: *const u8, max: usize) -> usize {
    let mut n = 0;
    unsafe {
        while n < max && *s.add(n) != 0 {
            n += 1;
        }
    }
    n
}

extern "win64" fn crt_strcmp(a: *const u8, b: *const u8) -> i32 {
    crt_strncmp(a, b, usize::MAX)
}

extern "win64" fn crt_strncmp(a: *const u8, b: *const u8, n: usize) -> i32 {
    let mut i = 0;
    unsafe {
        while i < n {
            let (x, y) = (*a.add(i), *b.add(i));
            if x != y {
                return x as i32 - y as i32;
            }
            if x == 0 {
                return 0;
            }
            i += 1;
        }
    }
    0
}

extern "win64" fn crt_stricmp(a: *const u8, b: *const u8) -> i32 {
    crt_strnicmp(a, b, usize::MAX)
}

extern "win64" fn crt_strnicmp(a: *const u8, b: *const u8, n: usize) -> i32 {
    let mut i = 0;
    unsafe {
        while i < n {
            let (x, y) = (
                (*a.add(i)).to_ascii_lowercase(),
                (*b.add(i)).to_ascii_lowercase(),
            );
            if x != y {
                return x as i32 - y as i32;
            }
            if x == 0 {
                return 0;
            }
            i += 1;
        }
    }
    0
}

extern "win64" fn crt_strcpy(d: *mut u8, s: *const u8) -> *mut u8 {
    unsafe { core::ptr::copy(s, d, clen(s) + 1) };
    d
}

extern "win64" fn crt_strncpy(d: *mut u8, s: *const u8, n: usize) -> *mut u8 {
    unsafe {
        let l = crt_strnlen(s, n);
        core::ptr::copy(s, d, l);
        if l < n {
            core::ptr::write_bytes(d.add(l), 0, n - l);
        }
    }
    d
}

extern "win64" fn crt_strcat(d: *mut u8, s: *const u8) -> *mut u8 {
    unsafe { crt_strcpy(d.add(clen(d)), s) };
    d
}

extern "win64" fn crt_strncat(d: *mut u8, s: *const u8, n: usize) -> *mut u8 {
    unsafe {
        let dl = clen(d);
        let l = crt_strnlen(s, n);
        core::ptr::copy(s, d.add(dl), l);
        *d.add(dl + l) = 0;
    }
    d
}

extern "win64" fn crt_strcpy_s(d: *mut u8, size: usize, s: *const u8) -> i32 {
    if d.is_null() || s.is_null() {
        return EINVAL;
    }
    let l = unsafe { clen(s) };
    if l >= size {
        if size > 0 {
            unsafe { *d = 0 };
        }
        return ERANGE;
    }
    crt_strcpy(d, s);
    0
}

extern "win64" fn crt_strcat_s(d: *mut u8, size: usize, s: *const u8) -> i32 {
    if d.is_null() || s.is_null() {
        return EINVAL;
    }
    let (dl, sl) = unsafe { (clen(d), clen(s)) };
    if dl + sl >= size {
        return ERANGE;
    }
    crt_strcat(d, s);
    0
}

extern "win64" fn crt_strncpy_s(d: *mut u8, size: usize, s: *const u8, n: usize) -> i32 {
    if d.is_null() || s.is_null() || size == 0 {
        return EINVAL;
    }
    let l = crt_strnlen(s, n);
    if l >= size {
        unsafe { *d = 0 };
        return ERANGE;
    }
    unsafe {
        core::ptr::copy(s, d, l);
        *d.add(l) = 0;
    }
    0
}

extern "win64" fn crt_strchr(s: *const u8, c: i32) -> *const u8 {
    let mut p = s;
    unsafe {
        loop {
            if *p == c as u8 {
                return p;
            }
            if *p == 0 {
                return core::ptr::null();
            }
            p = p.add(1);
        }
    }
}

extern "win64" fn crt_strrchr(s: *const u8, c: i32) -> *const u8 {
    let mut last = core::ptr::null();
    let mut p = s;
    unsafe {
        loop {
            if *p == c as u8 {
                last = p;
            }
            if *p == 0 {
                return last;
            }
            p = p.add(1);
        }
    }
}

extern "win64" fn crt_strstr(h: *const u8, n: *const u8) -> *const u8 {
    unsafe {
        let hay = CStr::from_ptr(h as *const c_char).to_bytes();
        let needle = CStr::from_ptr(n as *const c_char).to_bytes();
        if needle.is_empty() {
            return h;
        }
        match hay.windows(needle.len()).position(|w| w == needle) {
            Some(i) => h.add(i),
            None => core::ptr::null(),
        }
    }
}

extern "win64" fn crt_strspn(s: *const u8, set: *const u8) -> usize {
    unsafe {
        let st = CStr::from_ptr(set as *const c_char).to_bytes();
        CStr::from_ptr(s as *const c_char)
            .to_bytes()
            .iter()
            .take_while(|c| st.contains(c))
            .count()
    }
}

extern "win64" fn crt_strcspn(s: *const u8, set: *const u8) -> usize {
    unsafe {
        let st = CStr::from_ptr(set as *const c_char).to_bytes();
        CStr::from_ptr(s as *const c_char)
            .to_bytes()
            .iter()
            .take_while(|c| !st.contains(c))
            .count()
    }
}

extern "win64" fn crt_strpbrk(s: *const u8, set: *const u8) -> *const u8 {
    let n = crt_strcspn(s, set);
    unsafe {
        if *s.add(n) == 0 {
            core::ptr::null()
        } else {
            s.add(n)
        }
    }
}

thread_local! {
    static STRTOK: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

unsafe fn strtok_impl(s: *mut u8, delim: *const u8, save: &mut usize) -> *mut u8 {
    let mut p = if s.is_null() { *save as *mut u8 } else { s };
    if p.is_null() {
        return core::ptr::null_mut();
    }
    p = p.add(crt_strspn(p, delim));
    if *p == 0 {
        *save = 0;
        return core::ptr::null_mut();
    }
    let end = p.add(crt_strcspn(p, delim));
    if *end == 0 {
        *save = 0;
    } else {
        *end = 0;
        *save = end.add(1) as usize;
    }
    p
}

extern "win64" fn crt_strtok(s: *mut u8, delim: *const u8) -> *mut u8 {
    STRTOK.with(|st| {
        let mut save = st.get();
        let r = unsafe { strtok_impl(s, delim, &mut save) };
        st.set(save);
        r
    })
}

extern "win64" fn crt_strtok_s(s: *mut u8, delim: *const u8, ctx: *mut usize) -> *mut u8 {
    unsafe { strtok_impl(s, delim, &mut *ctx) }
}

extern "win64" fn crt_strdup(s: *const u8) -> *mut u8 {
    if s.is_null() {
        return core::ptr::null_mut();
    }
    let n = unsafe { clen(s) } + 1;
    let p = crt_malloc(n) as *mut u8;
    unsafe { core::ptr::copy_nonoverlapping(s, p, n) };
    p
}

extern "win64" fn crt_strlwr(s: *mut u8) -> *mut u8 {
    unsafe {
        let n = clen(s);
        for i in 0..n {
            *s.add(i) = (*s.add(i)).to_ascii_lowercase();
        }
    }
    s
}

extern "win64" fn crt_strupr(s: *mut u8) -> *mut u8 {
    unsafe {
        let n = clen(s);
        for i in 0..n {
            *s.add(i) = (*s.add(i)).to_ascii_uppercase();
        }
    }
    s
}

extern "win64" fn crt_strxfrm(d: *mut u8, s: *const u8, n: usize) -> usize {
    let l = unsafe { clen(s) };
    if l < n && !d.is_null() {
        crt_strcpy(d, s);
    }
    l
}

extern "win64" fn crt_strerror(e: i32) -> *const c_char {
    static MSGS: OnceLock<Vec<CString>> = OnceLock::new();
    let msgs = MSGS.get_or_init(|| {
        (0..44)
            .map(|i| {
                CString::new(match i {
                    0 => "No error",
                    1 => "Operation not permitted",
                    2 => "No such file or directory",
                    3 => "No such process",
                    4 => "Interrupted function call",
                    5 => "Input/output error",
                    9 => "Bad file descriptor",
                    12 => "Not enough space",
                    13 => "Permission denied",
                    17 => "File exists",
                    20 => "Not a directory",
                    21 => "Is a directory",
                    22 => "Invalid argument",
                    24 => "Too many open files",
                    28 => "No space left on device",
                    32 => "Broken pipe",
                    33 => "Domain error",
                    34 => "Result too large",
                    41 => "Directory not empty",
                    _ => "Unknown error",
                })
                .unwrap()
            })
            .collect()
    });
    msgs[(e.clamp(0, 43)) as usize].as_ptr()
}

extern "win64" fn crt_strerror_s(buf: *mut u8, size: usize, e: i32) -> i32 {
    let m = unsafe { CStr::from_ptr(crt_strerror(e)) }.to_bytes();
    if buf.is_null() || size == 0 {
        return EINVAL;
    }
    let n = m.len().min(size - 1);
    unsafe {
        core::ptr::copy_nonoverlapping(m.as_ptr(), buf, n);
        *buf.add(n) = 0;
    }
    0
}

extern "win64" fn crt_memcpy(d: *mut u8, s: *const u8, n: usize) -> *mut u8 {
    if n > 0 {
        unsafe { core::ptr::copy(s, d, n) };
    }
    d
}

extern "win64" fn crt_memset(d: *mut u8, c: i32, n: usize) -> *mut u8 {
    if n > 0 {
        unsafe { core::ptr::write_bytes(d, c as u8, n) };
    }
    d
}

extern "win64" fn crt_memcmp(a: *const u8, b: *const u8, n: usize) -> i32 {
    for i in 0..n {
        let (x, y) = unsafe { (*a.add(i), *b.add(i)) };
        if x != y {
            return x as i32 - y as i32;
        }
    }
    0
}

extern "win64" fn crt_memicmp(a: *const u8, b: *const u8, n: usize) -> i32 {
    for i in 0..n {
        let (x, y) = unsafe {
            (
                (*a.add(i)).to_ascii_lowercase(),
                (*b.add(i)).to_ascii_lowercase(),
            )
        };
        if x != y {
            return x as i32 - y as i32;
        }
    }
    0
}

extern "win64" fn crt_memchr(s: *const u8, c: i32, n: usize) -> *const u8 {
    for i in 0..n {
        unsafe {
            if *s.add(i) == c as u8 {
                return s.add(i);
            }
        }
    }
    core::ptr::null()
}

extern "win64" fn crt_memcpy_s(d: *mut u8, size: usize, s: *const u8, n: usize) -> i32 {
    if n > size {
        return ERANGE;
    }
    crt_memcpy(d, s, n);
    0
}

// --- wide strings ---------------------------------------------------------------------

extern "win64" fn crt_wcslen(s: *const u16) -> usize {
    unsafe { wlen(s) }
}

extern "win64" fn crt_wcsnlen(s: *const u16, max: usize) -> usize {
    let mut n = 0;
    unsafe {
        while n < max && *s.add(n) != 0 {
            n += 1;
        }
    }
    n
}

extern "win64" fn crt_wcscmp(a: *const u16, b: *const u16) -> i32 {
    crt_wcsncmp(a, b, usize::MAX)
}

extern "win64" fn crt_wcsncmp(a: *const u16, b: *const u16, n: usize) -> i32 {
    let mut i = 0;
    unsafe {
        while i < n {
            let (x, y) = (*a.add(i), *b.add(i));
            if x != y {
                return x as i32 - y as i32;
            }
            if x == 0 {
                return 0;
            }
            i += 1;
        }
    }
    0
}

extern "win64" fn crt_wcsicmp(a: *const u16, b: *const u16) -> i32 {
    let mut i = 0;
    unsafe {
        loop {
            let (x, y) = (
                crt_towlower(*a.add(i) as u32),
                crt_towlower(*b.add(i) as u32),
            );
            if x != y {
                return x as i32 - y as i32;
            }
            if x == 0 {
                return 0;
            }
            i += 1;
        }
    }
}

extern "win64" fn crt_wcscpy(d: *mut u16, s: *const u16) -> *mut u16 {
    unsafe { core::ptr::copy(s, d, wlen(s) + 1) };
    d
}

extern "win64" fn crt_wcsncpy(d: *mut u16, s: *const u16, n: usize) -> *mut u16 {
    unsafe {
        let l = crt_wcsnlen(s, n);
        core::ptr::copy(s, d, l);
        for i in l..n {
            *d.add(i) = 0;
        }
    }
    d
}

extern "win64" fn crt_wcscat(d: *mut u16, s: *const u16) -> *mut u16 {
    unsafe { crt_wcscpy(d.add(wlen(d)), s) };
    d
}

extern "win64" fn crt_wcschr(s: *const u16, c: u16) -> *const u16 {
    let mut p = s;
    unsafe {
        loop {
            if *p == c {
                return p;
            }
            if *p == 0 {
                return core::ptr::null();
            }
            p = p.add(1);
        }
    }
}

extern "win64" fn crt_wcsrchr(s: *const u16, c: u16) -> *const u16 {
    let mut last = core::ptr::null();
    let mut p = s;
    unsafe {
        loop {
            if *p == c {
                last = p;
            }
            if *p == 0 {
                return last;
            }
            p = p.add(1);
        }
    }
}

extern "win64" fn crt_wcsstr(h: *const u16, n: *const u16) -> *const u16 {
    unsafe {
        let hay = core::slice::from_raw_parts(h, wlen(h));
        let needle = core::slice::from_raw_parts(n, wlen(n));
        if needle.is_empty() {
            return h;
        }
        match hay.windows(needle.len()).position(|w| w == needle) {
            Some(i) => h.add(i),
            None => core::ptr::null(),
        }
    }
}

extern "win64" fn crt_wcsdup(s: *const u16) -> *mut u16 {
    let n = (unsafe { wlen(s) } + 1) * 2;
    let p = crt_malloc(n) as *mut u16;
    unsafe { core::ptr::copy_nonoverlapping(s, p, n / 2) };
    p
}

extern "win64" fn crt_wcsxfrm(d: *mut u16, s: *const u16, n: usize) -> usize {
    let l = unsafe { wlen(s) };
    if l < n && !d.is_null() {
        crt_wcscpy(d, s);
    }
    l
}

extern "win64" fn crt_wcstombs(d: *mut u8, s: *const u16, n: usize) -> usize {
    let st = unsafe { wide_ptr_to_string(s) };
    let b = st.as_bytes();
    if d.is_null() {
        return b.len();
    }
    let m = b.len().min(n);
    unsafe {
        core::ptr::copy_nonoverlapping(b.as_ptr(), d, m);
        if m < n {
            *d.add(m) = 0;
        }
    }
    m
}

extern "win64" fn crt_mbstowcs(d: *mut u16, s: *const u8, n: usize) -> usize {
    let st = unsafe { ansi_ptr_to_string(s as *const c_char) };
    let w: Vec<u16> = st.encode_utf16().collect();
    if d.is_null() {
        return w.len();
    }
    let m = w.len().min(n);
    unsafe {
        core::ptr::copy_nonoverlapping(w.as_ptr(), d, m);
        if m < n {
            *d.add(m) = 0;
        }
    }
    m
}

extern "win64" fn crt_mbtowc(d: *mut u16, s: *const u8, n: usize) -> i32 {
    if s.is_null() {
        return 0;
    }
    let first = unsafe { *s };
    if first == 0 {
        if !d.is_null() {
            unsafe { *d = 0 };
        }
        return 0;
    }
    let need = match first {
        0..=0x7F => 1,
        0xC0..=0xDF => 2,
        0xE0..=0xEF => 3,
        _ => 4,
    };
    if n < need {
        return -1;
    }
    let bytes = unsafe { core::slice::from_raw_parts(s, need) };
    match std::str::from_utf8(bytes)
        .ok()
        .and_then(|t| t.chars().next())
    {
        Some(c) => {
            if !d.is_null() {
                unsafe {
                    *d = if (c as u32) < 0x10000 {
                        c as u16
                    } else {
                        0xFFFD
                    }
                };
            }
            need as i32
        }
        None => -1,
    }
}

extern "win64" fn crt_wctomb(d: *mut u8, wc: u16) -> i32 {
    if d.is_null() {
        return 0;
    }
    let s = char::from_u32(wc as u32).unwrap_or('?').to_string();
    unsafe { core::ptr::copy_nonoverlapping(s.as_ptr(), d, s.len()) };
    s.len() as i32
}

extern "win64" fn crt_mblen(s: *const u8, n: usize) -> i32 {
    crt_mbtowc(core::ptr::null_mut(), s, n)
}

extern "win64" fn crt_btowc(c: i32) -> u32 {
    if (0..0x80).contains(&c) {
        c as u32
    } else {
        0xFFFF
    }
}

// ---------------------------------------------------------------------------
// Number conversions
// ---------------------------------------------------------------------------

unsafe fn parse_int(s: *const u8, end: *mut *const u8, base: i32, unsigned: bool) -> (i128, bool) {
    let mut p = s;
    while (*p as char).is_ascii_whitespace() {
        p = p.add(1);
    }
    let mut neg = false;
    if *p == b'-' || *p == b'+' {
        neg = *p == b'-';
        p = p.add(1);
    }
    let mut b = base as u32;
    if (b == 0 || b == 16)
        && *p == b'0'
        && (*p.add(1) == b'x' || *p.add(1) == b'X')
        && (*p.add(2) as char).is_ascii_hexdigit()
    {
        p = p.add(2);
        b = 16;
    } else if b == 0 && *p == b'0' {
        b = 8;
    } else if b == 0 {
        b = 10;
    }
    let start = p;
    let mut v: i128 = 0;
    let mut overflow = false;
    while let Some(d) = (*p as char).to_digit(b) {
        v = v * b as i128 + d as i128;
        if v > u64::MAX as i128 {
            overflow = true;
            v = u64::MAX as i128;
        }
        p = p.add(1);
    }
    if !end.is_null() {
        *end = if p == start { s } else { p };
    }
    let _ = unsigned;
    (if neg { -v } else { v }, overflow)
}

extern "win64" fn crt_strtol(s: *const u8, end: *mut *const u8, base: i32) -> i32 {
    let (v, _) = unsafe { parse_int(s, end, base, false) };
    if v > i32::MAX as i128 {
        set_errno(ERANGE);
        i32::MAX
    } else if v < i32::MIN as i128 {
        set_errno(ERANGE);
        i32::MIN
    } else {
        v as i32
    }
}

extern "win64" fn crt_strtoul(s: *const u8, end: *mut *const u8, base: i32) -> u32 {
    let (v, _) = unsafe { parse_int(s, end, base, true) };
    if v.unsigned_abs() > u32::MAX as u128 {
        set_errno(ERANGE);
        return u32::MAX;
    }
    v as i64 as u32
}

extern "win64" fn crt_strtoll(s: *const u8, end: *mut *const u8, base: i32) -> i64 {
    let (v, of) = unsafe { parse_int(s, end, base, false) };
    if of || v > i64::MAX as i128 {
        set_errno(ERANGE);
        i64::MAX
    } else if v < i64::MIN as i128 {
        set_errno(ERANGE);
        i64::MIN
    } else {
        v as i64
    }
}

extern "win64" fn crt_strtoull(s: *const u8, end: *mut *const u8, base: i32) -> u64 {
    let (v, of) = unsafe { parse_int(s, end, base, true) };
    if of {
        set_errno(ERANGE);
        return u64::MAX;
    }
    v as i64 as u64
}

extern "win64" fn crt_atoi(s: *const u8) -> i32 {
    crt_strtol(s, core::ptr::null_mut(), 10)
}

extern "win64" fn crt_atoll(s: *const u8) -> i64 {
    crt_strtoll(s, core::ptr::null_mut(), 10)
}

unsafe fn parse_float(s: *const u8, end: *mut *const u8) -> f64 {
    let mut p = s;
    while (*p as char).is_ascii_whitespace() {
        p = p.add(1);
    }
    let start = p;
    let mut text = String::new();
    if *p == b'-' || *p == b'+' {
        text.push(*p as char);
        p = p.add(1);
    }
    let rest = CStr::from_ptr(p as *const c_char).to_bytes();
    let lower: Vec<u8> = rest
        .iter()
        .take(8)
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if lower.starts_with(b"inf") || lower.starts_with(b"nan") {
        let n = if lower.starts_with(b"infinity") { 8 } else { 3 };
        if !end.is_null() {
            *end = p.add(n);
        }
        let v = if lower.starts_with(b"nan") {
            f64::NAN
        } else {
            f64::INFINITY
        };
        return if text == "-" { -v } else { v };
    }
    let mut seen_digit = false;
    while (*p).is_ascii_digit() {
        text.push(*p as char);
        p = p.add(1);
        seen_digit = true;
    }
    if *p == b'.' {
        text.push('.');
        p = p.add(1);
        while (*p).is_ascii_digit() {
            text.push(*p as char);
            p = p.add(1);
            seen_digit = true;
        }
    }
    if seen_digit && (*p == b'e' || *p == b'E') {
        let save = p;
        let mut exp = String::from("e");
        p = p.add(1);
        if *p == b'-' || *p == b'+' {
            exp.push(*p as char);
            p = p.add(1);
        }
        if (*p).is_ascii_digit() {
            while (*p).is_ascii_digit() {
                exp.push(*p as char);
                p = p.add(1);
            }
            text.push_str(&exp);
        } else {
            p = save;
        }
    }
    if !end.is_null() {
        *end = if seen_digit { p } else { s };
    }
    if !seen_digit {
        return 0.0;
    }
    let _ = start;
    text.parse().unwrap_or(0.0)
}

extern "win64" fn crt_strtod(s: *const u8, end: *mut *const u8) -> f64 {
    unsafe { parse_float(s, end) }
}

extern "win64" fn crt_strtof(s: *const u8, end: *mut *const u8) -> f32 {
    unsafe { parse_float(s, end) as f32 }
}

extern "win64" fn crt_atof(s: *const u8) -> f64 {
    unsafe { parse_float(s, core::ptr::null_mut()) }
}

extern "win64" fn crt_wcstol(s: *const u16, end: *mut *const u16, base: i32) -> i32 {
    let st = unsafe { wide_ptr_to_string(s) };
    let c = CString::new(st).unwrap_or_default();
    let mut e: *const u8 = core::ptr::null();
    let v = crt_strtol(c.as_ptr() as *const u8, &mut e, base);
    if !end.is_null() {
        let consumed = e as usize - c.as_ptr() as usize;
        let prefix = String::from_utf8_lossy(&c.as_bytes()[..consumed])
            .encode_utf16()
            .count();
        unsafe { *end = s.add(prefix) };
    }
    v
}

extern "win64" fn crt_wcstod(s: *const u16, end: *mut *const u16) -> f64 {
    let st = unsafe { wide_ptr_to_string(s) };
    let c = CString::new(st).unwrap_or_default();
    let mut e: *const u8 = core::ptr::null();
    let v = crt_strtod(c.as_ptr() as *const u8, &mut e);
    if !end.is_null() {
        let consumed = e as usize - c.as_ptr() as usize;
        let prefix = String::from_utf8_lossy(&c.as_bytes()[..consumed])
            .encode_utf16()
            .count();
        unsafe { *end = s.add(prefix) };
    }
    v
}

extern "win64" fn crt_wtoi(s: *const u16) -> i32 {
    crt_wcstol(s, core::ptr::null_mut(), 10)
}

fn int_to_radix(mut v: u64, radix: u32, neg: bool) -> String {
    if v == 0 {
        return "0".into();
    }
    let mut digits = Vec::new();
    while v > 0 {
        digits.push(std::char::from_digit((v % radix as u64) as u32, radix).unwrap_or('0'));
        v /= radix as u64;
    }
    if neg {
        digits.push('-');
    }
    digits.iter().rev().collect()
}

unsafe fn write_c(buf: *mut u8, s: &str) -> *mut u8 {
    core::ptr::copy_nonoverlapping(s.as_ptr(), buf, s.len());
    *buf.add(s.len()) = 0;
    buf
}

extern "win64" fn crt_itoa(v: i32, buf: *mut u8, radix: i32) -> *mut u8 {
    let neg = v < 0 && radix == 10;
    let mag = if neg {
        (v as i64).unsigned_abs()
    } else {
        v as u32 as u64
    };
    unsafe { write_c(buf, &int_to_radix(mag, radix as u32, neg)) }
}

extern "win64" fn crt_i64toa(v: i64, buf: *mut u8, radix: i32) -> *mut u8 {
    let neg = v < 0 && radix == 10;
    let mag = if neg { v.unsigned_abs() } else { v as u64 };
    unsafe { write_c(buf, &int_to_radix(mag, radix as u32, neg)) }
}

extern "win64" fn crt_ui64toa(v: u64, buf: *mut u8, radix: i32) -> *mut u8 {
    unsafe { write_c(buf, &int_to_radix(v, radix as u32, false)) }
}

extern "win64" fn crt_abs(v: i32) -> i32 {
    v.wrapping_abs()
}

extern "win64" fn crt_llabs(v: i64) -> i64 {
    v.wrapping_abs()
}

extern "win64" fn crt_div(a: i32, b: i32) -> u64 {
    // div_t {quot, rem} is returned in RAX on Win64
    let (q, r) = (a.wrapping_div(b), a.wrapping_rem(b));
    (q as u32 as u64) | ((r as u32 as u64) << 32)
}

// ---------------------------------------------------------------------------
// Low-level I/O (file descriptors)
// ---------------------------------------------------------------------------

/// fd -> Windows handle (fds 0-2 follow the std handles).
static FDS: Mutex<Vec<Option<usize>>> = Mutex::new(Vec::new());

fn fd_handle(fd: i32) -> Option<usize> {
    if (0..3).contains(&fd) {
        let custom = FDS.lock().unwrap().get(fd as usize).copied().flatten();
        return Some(custom.unwrap_or_else(|| handles::std_handle(fd as usize)));
    }
    FDS.lock().unwrap().get(fd as usize).copied().flatten()
}

fn alloc_fd(h: usize) -> i32 {
    let mut fds = FDS.lock().unwrap();
    if fds.len() < 3 {
        fds.resize(3, None);
    }
    for (i, slot) in fds.iter_mut().enumerate().skip(3) {
        if slot.is_none() {
            *slot = Some(h);
            return i as i32;
        }
    }
    fds.push(Some(h));
    (fds.len() - 1) as i32
}

const O_WRONLY: i32 = 0x1;
const O_RDWR: i32 = 0x2;
const O_APPEND: i32 = 0x8;
const O_CREAT: i32 = 0x100;
const O_TRUNC: i32 = 0x200;
const O_EXCL: i32 = 0x400;

fn open_path(path: &str, flags: i32) -> Result<usize, i32> {
    let unix = win_to_unix(path);
    let mut o = std::fs::OpenOptions::new();
    let acc = flags & 3;
    o.read(acc == 0 || acc == O_RDWR);
    if acc == O_WRONLY || acc == O_RDWR {
        o.write(true);
    }
    if flags & O_APPEND != 0 {
        o.append(true);
    }
    if flags & O_CREAT != 0 {
        if flags & O_EXCL != 0 {
            o.create_new(true);
        } else {
            o.create(true);
        }
        o.write(true);
    }
    if flags & O_TRUNC != 0 {
        o.truncate(true).write(true);
    }
    match o.open(&unix) {
        Ok(f) => Ok(handles::insert(Obj::File(std::sync::Arc::new(f)))),
        Err(e) => Err(errno_from_io(&e)),
    }
}

extern "win64" fn crt_open(path: *const c_char, flags: i32, _mode: i32) -> i32 {
    match open_path(&unsafe { ansi_ptr_to_string(path) }, flags) {
        Ok(h) => alloc_fd(h),
        Err(e) => {
            set_errno(e);
            -1
        }
    }
}

extern "win64" fn crt_wopen(path: *const u16, flags: i32, _mode: i32) -> i32 {
    match open_path(&unsafe { wide_ptr_to_string(path) }, flags) {
        Ok(h) => alloc_fd(h),
        Err(e) => {
            set_errno(e);
            -1
        }
    }
}

extern "win64" fn crt_close(fd: i32) -> i32 {
    let h = {
        let mut fds = FDS.lock().unwrap();
        fds.get_mut(fd as usize).and_then(|s| s.take())
    };
    match h {
        Some(h) => {
            handles::remove(h);
            0
        }
        None if (0..3).contains(&fd) => 0,
        None => {
            set_errno(EBADF);
            -1
        }
    }
}

extern "win64" fn crt_read(fd: i32, buf: *mut u8, n: u32) -> i32 {
    let Some(h) = fd_handle(fd) else {
        set_errno(EBADF);
        return -1;
    };
    let data = unsafe { core::slice::from_raw_parts_mut(buf, n as usize) };
    match kernel32_io::read_handle(h, data) {
        Ok(k) => k as i32,
        Err(_) => {
            set_errno(EBADF);
            -1
        }
    }
}

extern "win64" fn crt_write(fd: i32, buf: *const u8, n: u32) -> i32 {
    let Some(h) = fd_handle(fd) else {
        set_errno(EBADF);
        return -1;
    };
    let data = unsafe { core::slice::from_raw_parts(buf, n as usize) };
    match kernel32_io::write_handle(h, data) {
        Ok(k) => k as i32,
        Err(_) => {
            set_errno(EBADF);
            -1
        }
    }
}

fn handle_seek(h: usize, pos: SeekFrom) -> Option<u64> {
    let f = handles::with(h, |o| match o {
        Obj::File(f) => Some(f.clone()),
        _ => None,
    })
    .flatten()?;
    (&*f).seek(pos).ok()
}

extern "win64" fn crt_lseeki64(fd: i32, off: i64, whence: i32) -> i64 {
    let Some(h) = fd_handle(fd) else {
        set_errno(EBADF);
        return -1;
    };
    let pos = match whence {
        0 => SeekFrom::Start(off.max(0) as u64),
        1 => SeekFrom::Current(off),
        _ => SeekFrom::End(off),
    };
    handle_seek(h, pos).map(|p| p as i64).unwrap_or(-1)
}

extern "win64" fn crt_lseek(fd: i32, off: i32, whence: i32) -> i32 {
    crt_lseeki64(fd, off as i64, whence) as i32
}

extern "win64" fn crt_isatty(fd: i32) -> i32 {
    match fd_handle(fd) {
        Some(h) => handles::with(
            h,
            |o| matches!(o, Obj::Std(f) if unsafe { sys::isatty(*f) } == 1),
        )
        .unwrap_or(false) as i32,
        None => 0,
    }
}

extern "win64" fn crt_setmode(_fd: i32, _mode: i32) -> i32 {
    0x4000 // previous mode: _O_TEXT
}

extern "win64" fn crt_get_osfhandle(fd: i32) -> usize {
    fd_handle(fd).unwrap_or(usize::MAX)
}

extern "win64" fn crt_open_osfhandle(h: usize, _flags: i32) -> i32 {
    alloc_fd(h)
}

extern "win64" fn crt_dup(fd: i32) -> i32 {
    match fd_handle(fd).and_then(handles::duplicate) {
        Some(h) => alloc_fd(h),
        None => {
            set_errno(EBADF);
            -1
        }
    }
}

extern "win64" fn crt_dup2(fd: i32, fd2: i32) -> i32 {
    let Some(h) = fd_handle(fd).and_then(handles::duplicate) else {
        set_errno(EBADF);
        return -1;
    };
    let mut fds = FDS.lock().unwrap();
    if fds.len() <= fd2 as usize {
        fds.resize(fd2 as usize + 1, None);
    }
    fds[fd2 as usize] = Some(h);
    0
}

fn handle_metadata(h: usize) -> Option<std::fs::Metadata> {
    handles::with(h, |o| match o {
        Obj::File(f) => f.metadata().ok(),
        Obj::Std(fd) => {
            let file = core::mem::ManuallyDrop::new(unsafe {
                <std::fs::File as std::os::unix::io::FromRawFd>::from_raw_fd(*fd)
            });
            file.metadata().ok()
        }
        _ => None,
    })
    .flatten()
}

extern "win64" fn crt_filelengthi64(fd: i32) -> i64 {
    fd_handle(fd)
        .and_then(handle_metadata)
        .map(|m| m.len() as i64)
        .unwrap_or(-1)
}

extern "win64" fn crt_filelength(fd: i32) -> i32 {
    crt_filelengthi64(fd) as i32
}

unsafe fn fill_stat64(st: *mut u8, m: &std::fs::Metadata) {
    use std::os::unix::fs::MetadataExt;
    core::ptr::write_bytes(st, 0, 56);
    let mut mode: u16 = if m.is_dir() {
        0x4000
    } else if m.file_type().is_file() {
        0x8000
    } else {
        0x2000
    };
    mode |= 0o444;
    if m.mode() & 0o200 != 0 {
        mode |= 0o222;
    }
    if m.mode() & 0o100 != 0 || m.is_dir() {
        mode |= 0o111;
    }
    core::ptr::write_unaligned(st as *mut u32, m.dev() as u32);
    core::ptr::write_unaligned(st.add(4) as *mut u16, m.ino() as u16);
    core::ptr::write_unaligned(st.add(6) as *mut u16, mode);
    core::ptr::write_unaligned(st.add(8) as *mut i16, m.nlink() as i16);
    core::ptr::write_unaligned(st.add(16) as *mut u32, m.dev() as u32);
    core::ptr::write_unaligned(st.add(24) as *mut i64, m.len() as i64);
    core::ptr::write_unaligned(st.add(32) as *mut i64, m.atime());
    core::ptr::write_unaligned(st.add(40) as *mut i64, m.mtime());
    core::ptr::write_unaligned(st.add(48) as *mut i64, m.ctime());
}

extern "win64" fn crt_fstat64(fd: i32, st: *mut u8) -> i32 {
    match fd_handle(fd).and_then(handle_metadata) {
        Some(m) => {
            unsafe { fill_stat64(st, &m) };
            0
        }
        None => {
            set_errno(EBADF);
            -1
        }
    }
}

extern "win64" fn crt_stat64(path: *const c_char, st: *mut u8) -> i32 {
    match std::fs::metadata(win_to_unix(&unsafe { ansi_ptr_to_string(path) })) {
        Ok(m) => {
            unsafe { fill_stat64(st, &m) };
            0
        }
        Err(e) => {
            set_errno(errno_from_io(&e));
            -1
        }
    }
}

extern "win64" fn crt_wstat64(path: *const u16, st: *mut u8) -> i32 {
    match std::fs::metadata(win_to_unix(&unsafe { wide_ptr_to_string(path) })) {
        Ok(m) => {
            unsafe { fill_stat64(st, &m) };
            0
        }
        Err(e) => {
            set_errno(errno_from_io(&e));
            -1
        }
    }
}

extern "win64" fn crt_access(path: *const c_char, _mode: i32) -> i32 {
    if win_to_unix(&unsafe { ansi_ptr_to_string(path) }).exists() {
        0
    } else {
        set_errno(ENOENT);
        -1
    }
}

fn io_result(r: std::io::Result<()>) -> i32 {
    match r {
        Ok(()) => 0,
        Err(e) => {
            set_errno(errno_from_io(&e));
            -1
        }
    }
}

extern "win64" fn crt_unlink(path: *const c_char) -> i32 {
    io_result(std::fs::remove_file(win_to_unix(&unsafe {
        ansi_ptr_to_string(path)
    })))
}

extern "win64" fn crt_wunlink(path: *const u16) -> i32 {
    io_result(std::fs::remove_file(win_to_unix(&unsafe {
        wide_ptr_to_string(path)
    })))
}

extern "win64" fn crt_rename(a: *const c_char, b: *const c_char) -> i32 {
    io_result(std::fs::rename(
        win_to_unix(&unsafe { ansi_ptr_to_string(a) }),
        win_to_unix(&unsafe { ansi_ptr_to_string(b) }),
    ))
}

extern "win64" fn crt_mkdir(path: *const c_char) -> i32 {
    io_result(std::fs::create_dir(win_to_unix(&unsafe {
        ansi_ptr_to_string(path)
    })))
}

extern "win64" fn crt_rmdir(path: *const c_char) -> i32 {
    io_result(std::fs::remove_dir(win_to_unix(&unsafe {
        ansi_ptr_to_string(path)
    })))
}

extern "win64" fn crt_chdir(path: *const c_char) -> i32 {
    io_result(std::env::set_current_dir(win_to_unix(&unsafe {
        ansi_ptr_to_string(path)
    })))
}

extern "win64" fn crt_getcwd(buf: *mut u8, size: i32) -> *mut u8 {
    let cwd = winpath::current_dir_win();
    if buf.is_null() {
        let n = cwd.len().max(size.max(0) as usize) + 1;
        let p = crt_malloc(n) as *mut u8;
        return unsafe { write_c(p, &cwd) };
    }
    if cwd.len() + 1 > size as usize {
        set_errno(ERANGE);
        return core::ptr::null_mut();
    }
    unsafe { write_c(buf, &cwd) }
}

extern "win64" fn crt_fullpath(buf: *mut u8, rel: *const c_char, size: usize) -> *mut u8 {
    let full = kernel32_io::full_path_name(&unsafe { ansi_ptr_to_string(rel) });
    if buf.is_null() {
        let p = crt_malloc(full.len() + 1) as *mut u8;
        return unsafe { write_c(p, &full) };
    }
    if full.len() + 1 > size {
        return core::ptr::null_mut();
    }
    unsafe { write_c(buf, &full) }
}

extern "win64" fn crt_getpid() -> i32 {
    unsafe { sys::getpid() }
}

// ---------------------------------------------------------------------------
// stdio streams
// ---------------------------------------------------------------------------

struct Stream {
    handle: usize,
    owned: bool,
    eof: bool,
    err: bool,
    rbuf: Vec<u8>,
    rpos: usize,
    tmp_path: Option<std::path::PathBuf>,
}

static mut IOB: [u8; FILE_SIZE * IOB_ENTRIES] = [0; FILE_SIZE * IOB_ENTRIES];

fn iob_base() -> usize {
    core::ptr::addr_of_mut!(IOB) as usize
}

fn streams() -> &'static Mutex<HashMap<usize, Stream>> {
    static S: OnceLock<Mutex<HashMap<usize, Stream>>> = OnceLock::new();
    S.get_or_init(|| {
        let mut m = HashMap::new();
        for i in 0..3 {
            m.insert(
                iob_base() + i * FILE_SIZE,
                Stream {
                    handle: handles::std_handle(i),
                    owned: false,
                    eof: false,
                    err: false,
                    rbuf: Vec::new(),
                    rpos: 0,
                    tmp_path: None,
                },
            );
        }
        Mutex::new(m)
    })
}

fn stream_handle(fp: usize) -> Option<usize> {
    streams().lock().unwrap().get(&fp).map(|s| s.handle)
}

/// Streams opened at run time are `_FILEX` objects, as in msvcrt: a FILE followed by a
/// CRITICAL_SECTION. MinGW's `_lock_file` calls EnterCriticalSection on that lock for
/// every FILE outside `_iob`, so it must exist and be initialized.
const FILEX_SIZE: usize = FILE_SIZE + 40;

fn new_stream(h: usize) -> usize {
    let fp = Box::into_raw(Box::new([0u8; FILEX_SIZE])) as usize;
    if let Some(init) = kernel32::resolve("InitializeCriticalSection") {
        let f: extern "win64" fn(usize) = unsafe { core::mem::transmute(init) };
        f(fp + FILE_SIZE);
    }
    streams().lock().unwrap().insert(
        fp,
        Stream {
            handle: h,
            owned: true,
            eof: false,
            err: false,
            rbuf: Vec::new(),
            rpos: 0,
            tmp_path: None,
        },
    );
    fp
}

/// Writes to a stream (drops any read-ahead first, so the file position is right).
fn stream_write(fp: usize, data: &[u8]) -> Result<usize, ()> {
    let h = {
        let mut g = streams().lock().unwrap();
        let s = g.get_mut(&fp).ok_or(())?;
        if s.rpos < s.rbuf.len() {
            let back = (s.rbuf.len() - s.rpos) as i64;
            handle_seek(s.handle, SeekFrom::Current(-back));
        }
        s.rbuf.clear();
        s.rpos = 0;
        s.handle
    };
    let mut done = 0;
    while done < data.len() {
        match kernel32_io::write_handle(h, &data[done..]) {
            Ok(0) | Err(_) => {
                if let Some(s) = streams().lock().unwrap().get_mut(&fp) {
                    s.err = true;
                }
                return Err(());
            }
            Ok(n) => done += n,
        }
    }
    Ok(done)
}

/// Ensures read-ahead data is available; returns false at end of file / error.
fn stream_fill(fp: usize) -> bool {
    let (h, need) = {
        let g = streams().lock().unwrap();
        match g.get(&fp) {
            Some(s) => (s.handle, s.rpos >= s.rbuf.len()),
            None => return false,
        }
    };
    if !need {
        return true;
    }
    let mut buf = vec![0u8; 4096];
    let r = kernel32_io::read_handle(h, &mut buf);
    let mut g = streams().lock().unwrap();
    let Some(s) = g.get_mut(&fp) else {
        return false;
    };
    match r {
        Ok(0) => {
            s.eof = true;
            false
        }
        Ok(n) => {
            buf.truncate(n);
            s.rbuf = buf;
            s.rpos = 0;
            true
        }
        Err(_) => {
            s.err = true;
            false
        }
    }
}

fn stream_getc(fp: usize) -> i32 {
    if !stream_fill(fp) {
        return EOF;
    }
    let mut g = streams().lock().unwrap();
    let s = g.get_mut(&fp).unwrap();
    let c = s.rbuf[s.rpos];
    s.rpos += 1;
    c as i32
}

fn stream_peek(fp: usize) -> Option<u8> {
    if !stream_fill(fp) {
        return None;
    }
    let g = streams().lock().unwrap();
    let s = g.get(&fp)?;
    s.rbuf.get(s.rpos).copied()
}

struct StreamSource(usize);

impl fmt::ByteSource for StreamSource {
    fn peek(&mut self) -> Option<u8> {
        stream_peek(self.0)
    }
    fn bump(&mut self) {
        let _ = stream_getc(self.0);
    }
}

pub fn flush_all() {
    // Streams write through immediately; flush Rust's own stdout for safety.
    let _ = std::io::stdout().flush();
}

fn parse_mode(mode: &str) -> Option<i32> {
    let plus = mode.contains('+');
    let base = match mode.chars().next()? {
        'r' => {
            if plus {
                O_RDWR
            } else {
                0
            }
        }
        'w' => (if plus { O_RDWR } else { O_WRONLY }) | O_CREAT | O_TRUNC,
        'a' => (if plus { O_RDWR } else { O_WRONLY }) | O_CREAT | O_APPEND,
        _ => return None,
    };
    Some(if mode.contains('x') {
        base | O_EXCL
    } else {
        base
    })
}

fn fopen_impl(path: String, mode: String) -> usize {
    let Some(flags) = parse_mode(&mode) else {
        set_errno(EINVAL);
        return 0;
    };
    match open_path(&path, flags) {
        Ok(h) => new_stream(h),
        Err(e) => {
            set_errno(e);
            0
        }
    }
}

extern "win64" fn crt_fopen(path: *const c_char, mode: *const c_char) -> usize {
    if path.is_null() || mode.is_null() {
        set_errno(EINVAL);
        return 0;
    }
    fopen_impl(unsafe { ansi_ptr_to_string(path) }, unsafe {
        ansi_ptr_to_string(mode)
    })
}

extern "win64" fn crt_wfopen(path: *const u16, mode: *const u16) -> usize {
    fopen_impl(unsafe { wide_ptr_to_string(path) }, unsafe {
        wide_ptr_to_string(mode)
    })
}

extern "win64" fn crt_fopen_s(out: *mut usize, path: *const c_char, mode: *const c_char) -> i32 {
    let fp = crt_fopen(path, mode);
    unsafe {
        if !out.is_null() {
            *out = fp;
        }
        if fp == 0 {
            *errno_ptr()
        } else {
            0
        }
    }
}

extern "win64" fn crt_fdopen(fd: i32, _mode: *const c_char) -> usize {
    match fd_handle(fd) {
        Some(h) => new_stream(h),
        None => 0,
    }
}

extern "win64" fn crt_freopen(path: *const c_char, mode: *const c_char, fp: usize) -> usize {
    if fp != 0 {
        crt_fclose(fp);
    }
    crt_fopen(path, mode)
}

extern "win64" fn crt_fclose(fp: usize) -> i32 {
    let s = streams().lock().unwrap().remove(&fp);
    match s {
        Some(s) => {
            if s.owned {
                handles::remove(s.handle);
                if let Some(p) = s.tmp_path {
                    let _ = std::fs::remove_file(p);
                }
                if fp < iob_base() || fp >= iob_base() + FILE_SIZE * IOB_ENTRIES {
                    if let Some(del) = kernel32::resolve("DeleteCriticalSection") {
                        let f: extern "win64" fn(usize) = unsafe { core::mem::transmute(del) };
                        f(fp + FILE_SIZE);
                    }
                    unsafe { drop(Box::from_raw(fp as *mut [u8; FILEX_SIZE])) };
                }
            }
            0
        }
        None => EOF,
    }
}

extern "win64" fn crt_fflush(fp: usize) -> i32 {
    if fp != 0 {
        if let Some(s) = streams().lock().unwrap().get_mut(&fp) {
            if s.rpos < s.rbuf.len() {
                let back = (s.rbuf.len() - s.rpos) as i64;
                handle_seek(s.handle, SeekFrom::Current(-back));
            }
            s.rbuf.clear();
            s.rpos = 0;
        }
    }
    flush_all();
    0
}

extern "win64" fn crt_fwrite(buf: *const u8, size: usize, n: usize, fp: usize) -> usize {
    let total = size.saturating_mul(n);
    if total == 0 {
        return 0;
    }
    let data = unsafe { core::slice::from_raw_parts(buf, total) };
    match stream_write(fp, data) {
        Ok(w) => w / size,
        Err(()) => 0,
    }
}

extern "win64" fn crt_fread(buf: *mut u8, size: usize, n: usize, fp: usize) -> usize {
    let total = size.saturating_mul(n);
    let mut got = 0;
    while got < total {
        if !stream_fill(fp) {
            break;
        }
        let mut g = streams().lock().unwrap();
        let s = g.get_mut(&fp).unwrap();
        let k = (s.rbuf.len() - s.rpos).min(total - got);
        unsafe { core::ptr::copy_nonoverlapping(s.rbuf.as_ptr().add(s.rpos), buf.add(got), k) };
        s.rpos += k;
        got += k;
    }
    if size == 0 {
        0
    } else {
        got / size
    }
}

extern "win64" fn crt_fputc(c: i32, fp: usize) -> i32 {
    match stream_write(fp, &[c as u8]) {
        Ok(_) => c & 0xFF,
        Err(()) => EOF,
    }
}

extern "win64" fn crt_putchar(c: i32) -> i32 {
    crt_fputc(c, iob_base() + FILE_SIZE)
}

extern "win64" fn crt_fputs(s: *const u8, fp: usize) -> i32 {
    let b = unsafe { CStr::from_ptr(s as *const c_char) }.to_bytes();
    if stream_write(fp, b).is_ok() {
        0
    } else {
        EOF
    }
}

extern "win64" fn crt_puts(s: *const u8) -> i32 {
    let mut b = unsafe { CStr::from_ptr(s as *const c_char) }
        .to_bytes()
        .to_vec();
    b.push(b'\n');
    if stream_write(iob_base() + FILE_SIZE, &b).is_ok() {
        0
    } else {
        EOF
    }
}

extern "win64" fn crt_fputwc(c: u16, fp: usize) -> u16 {
    let s = char::from_u32(c as u32).unwrap_or('?').to_string();
    match stream_write(fp, s.as_bytes()) {
        Ok(_) => c,
        Err(()) => 0xFFFF,
    }
}

extern "win64" fn crt_fputws(s: *const u16, fp: usize) -> i32 {
    let st = unsafe { wide_ptr_to_string(s) };
    if stream_write(fp, st.as_bytes()).is_ok() {
        0
    } else {
        EOF
    }
}

extern "win64" fn crt_fgetc(fp: usize) -> i32 {
    stream_getc(fp)
}

extern "win64" fn crt_getchar() -> i32 {
    stream_getc(iob_base())
}

extern "win64" fn crt_fgetwc(fp: usize) -> u16 {
    let first = stream_getc(fp);
    if first == EOF {
        return 0xFFFF;
    }
    let need = match first as u8 {
        0..=0x7F => return first as u16,
        0xC0..=0xDF => 1,
        0xE0..=0xEF => 2,
        _ => 3,
    };
    let mut bytes = vec![first as u8];
    for _ in 0..need {
        let c = stream_getc(fp);
        if c == EOF {
            break;
        }
        bytes.push(c as u8);
    }
    String::from_utf8_lossy(&bytes)
        .encode_utf16()
        .next()
        .unwrap_or(0xFFFD)
}

extern "win64" fn crt_ungetc(c: i32, fp: usize) -> i32 {
    if c == EOF {
        return EOF;
    }
    let mut g = streams().lock().unwrap();
    let Some(s) = g.get_mut(&fp) else { return EOF };
    if s.rpos > 0 {
        s.rpos -= 1;
        s.rbuf[s.rpos] = c as u8;
    } else {
        s.rbuf.insert(0, c as u8);
    }
    s.eof = false;
    c
}

extern "win64" fn crt_ungetwc(c: u16, fp: usize) -> u16 {
    let s = char::from_u32(c as u32).unwrap_or('?').to_string();
    for b in s.bytes().rev() {
        crt_ungetc(b as i32, fp);
    }
    c
}

extern "win64" fn crt_fgets(buf: *mut u8, n: i32, fp: usize) -> *mut u8 {
    if n <= 0 || buf.is_null() {
        return core::ptr::null_mut();
    }
    let mut i = 0usize;
    while (i as i32) < n - 1 {
        let c = stream_getc(fp);
        if c == EOF {
            break;
        }
        unsafe { *buf.add(i) = c as u8 };
        i += 1;
        if c == b'\n' as i32 {
            break;
        }
    }
    if i == 0 {
        return core::ptr::null_mut();
    }
    unsafe { *buf.add(i) = 0 };
    buf
}

extern "win64" fn crt_fgetws(buf: *mut u16, n: i32, fp: usize) -> *mut u16 {
    if n <= 0 || buf.is_null() {
        return core::ptr::null_mut();
    }
    let mut i = 0usize;
    while (i as i32) < n - 1 {
        let c = crt_fgetwc(fp);
        if c == 0xFFFF {
            break;
        }
        unsafe { *buf.add(i) = c };
        i += 1;
        if c == b'\n' as u16 {
            break;
        }
    }
    if i == 0 {
        return core::ptr::null_mut();
    }
    unsafe { *buf.add(i) = 0 };
    buf
}

extern "win64" fn crt_gets(buf: *mut u8) -> *mut u8 {
    let r = crt_fgets(buf, i32::MAX, iob_base());
    if !r.is_null() {
        let l = unsafe { clen(buf) };
        if l > 0 && unsafe { *buf.add(l - 1) } == b'\n' {
            unsafe { *buf.add(l - 1) = 0 };
        }
    }
    r
}

extern "win64" fn crt_feof(fp: usize) -> i32 {
    streams()
        .lock()
        .unwrap()
        .get(&fp)
        .map(|s| s.eof && s.rpos >= s.rbuf.len())
        .unwrap_or(false) as i32
}

extern "win64" fn crt_ferror(fp: usize) -> i32 {
    streams()
        .lock()
        .unwrap()
        .get(&fp)
        .map(|s| s.err)
        .unwrap_or(false) as i32
}

extern "win64" fn crt_clearerr(fp: usize) {
    if let Some(s) = streams().lock().unwrap().get_mut(&fp) {
        s.eof = false;
        s.err = false;
    }
}

extern "win64" fn crt_fseeki64(fp: usize, off: i64, whence: i32) -> i32 {
    let h = {
        let mut g = streams().lock().unwrap();
        let Some(s) = g.get_mut(&fp) else { return -1 };
        let back = (s.rbuf.len() - s.rpos) as i64;
        s.rbuf.clear();
        s.rpos = 0;
        s.eof = false;
        if whence == 1 && back > 0 {
            handle_seek(s.handle, SeekFrom::Current(-back));
        }
        s.handle
    };
    let pos = match whence {
        0 => SeekFrom::Start(off.max(0) as u64),
        1 => SeekFrom::Current(off),
        _ => SeekFrom::End(off),
    };
    if handle_seek(h, pos).is_some() {
        0
    } else {
        -1
    }
}

extern "win64" fn crt_fseek(fp: usize, off: i32, whence: i32) -> i32 {
    crt_fseeki64(fp, off as i64, whence)
}

extern "win64" fn crt_ftelli64(fp: usize) -> i64 {
    let (h, ahead) = {
        let g = streams().lock().unwrap();
        match g.get(&fp) {
            Some(s) => (s.handle, (s.rbuf.len() - s.rpos) as i64),
            None => return -1,
        }
    };
    handle_seek(h, SeekFrom::Current(0))
        .map(|p| p as i64 - ahead)
        .unwrap_or(-1)
}

extern "win64" fn crt_ftell(fp: usize) -> i32 {
    crt_ftelli64(fp) as i32
}

extern "win64" fn crt_rewind(fp: usize) {
    crt_fseeki64(fp, 0, 0);
    crt_clearerr(fp);
}

extern "win64" fn crt_fgetpos(fp: usize, pos: *mut i64) -> i32 {
    let p = crt_ftelli64(fp);
    if p < 0 {
        return -1;
    }
    unsafe { *pos = p };
    0
}

extern "win64" fn crt_fsetpos(fp: usize, pos: *const i64) -> i32 {
    crt_fseeki64(fp, unsafe { *pos }, 0)
}

extern "win64" fn crt_setvbuf(_fp: usize, _buf: *mut u8, _mode: i32, _size: usize) -> i32 {
    0
}

extern "win64" fn crt_setbuf(_fp: usize, _buf: *mut u8) {}

extern "win64" fn crt_fileno(fp: usize) -> i32 {
    let base = iob_base();
    if fp >= base && fp < base + 3 * FILE_SIZE {
        return ((fp - base) / FILE_SIZE) as i32;
    }
    match stream_handle(fp) {
        Some(h) => {
            let fds = FDS.lock().unwrap();
            if let Some(i) = fds.iter().position(|s| *s == Some(h)) {
                return i as i32;
            }
            drop(fds);
            alloc_fd(h)
        }
        None => -1,
    }
}

extern "win64" fn crt_tmpfile() -> usize {
    let dir = std::env::temp_dir();
    for i in 0..1000u32 {
        let p = dir.join(format!("peloader-tmp-{}-{}", std::process::id(), i));
        if let Ok(f) = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&p)
        {
            let h = handles::insert(Obj::File(std::sync::Arc::new(f)));
            let fp = new_stream(h);
            if let Some(s) = streams().lock().unwrap().get_mut(&fp) {
                s.tmp_path = Some(p);
            }
            return fp;
        }
    }
    0
}

extern "win64" fn crt_flsbuf(c: i32, fp: usize) -> i32 {
    unsafe { *((fp + 8) as *mut i32) = 0 }; // FILE::_cnt
    crt_fputc(c, fp)
}

extern "win64" fn crt_filbuf(fp: usize) -> i32 {
    unsafe { *((fp + 8) as *mut i32) = 0 };
    crt_fgetc(fp)
}

extern "win64" fn crt_iob_func() -> usize {
    streams();
    iob_base()
}

extern "win64" fn crt_acrt_iob_func(idx: u32) -> usize {
    streams();
    iob_base() + (idx as usize % IOB_ENTRIES) * FILE_SIZE
}

extern "win64" fn crt_lock_file(_fp: usize) {}

extern "win64" fn crt_perror(msg: *const c_char) {
    let e = unsafe { *errno_ptr() };
    let text = unsafe { CStr::from_ptr(crt_strerror(e)) }
        .to_string_lossy()
        .into_owned();
    let line = if msg.is_null() || unsafe { *msg } == 0 {
        format!("{}\n", text)
    } else {
        format!("{}: {}\n", unsafe { ansi_ptr_to_string(msg) }, text)
    };
    let _ = stream_write(iob_base() + 2 * FILE_SIZE, line.as_bytes());
}

// --- console --------------------------------------------------------------------------

#[repr(C)]
struct Termios {
    iflag: u32,
    oflag: u32,
    cflag: u32,
    lflag: u32,
    line: u8,
    cc: [u8; 32],
    ispeed: u32,
    ospeed: u32,
}

extern "C" {
    fn tcgetattr(fd: c_int, t: *mut Termios) -> c_int;
    fn tcsetattr(fd: c_int, act: c_int, t: *const Termios) -> c_int;
}

fn getch_raw(echo: bool) -> i32 {
    let mut old: Termios = unsafe { core::mem::zeroed() };
    let tty = unsafe { tcgetattr(0, &mut old) } == 0;
    if tty {
        let mut raw: Termios = unsafe { core::mem::zeroed() };
        unsafe { tcgetattr(0, &mut raw) };
        raw.lflag &= !(0x2 | 0x8); // ~(ICANON | ECHO)
        unsafe { tcsetattr(0, 0, &raw) };
    }
    let mut b = [0u8; 1];
    let n = unsafe { sys::read(0, b.as_mut_ptr() as *mut c_void, 1) };
    if tty {
        unsafe { tcsetattr(0, 0, &old) };
    }
    if n != 1 {
        return EOF;
    }
    let c = if b[0] == b'\n' { b'\r' } else { b[0] };
    if echo {
        unsafe { sys::write(1, &c as *const u8 as *const c_void, 1) };
    }
    c as i32
}

extern "win64" fn crt_getch() -> i32 {
    getch_raw(false)
}

extern "win64" fn crt_getche() -> i32 {
    getch_raw(true)
}

extern "win64" fn crt_kbhit() -> i32 {
    let mut n: c_int = 0;
    unsafe { sys::ioctl(0, 0x541B, &mut n as *mut c_int) };
    (n > 0) as i32
}

extern "win64" fn crt_putch(c: i32) -> i32 {
    let b = c as u8;
    unsafe { sys::write(1, &b as *const u8 as *const c_void, 1) };
    c
}

// ---------------------------------------------------------------------------
// printf / scanf families (va thunks)
// ---------------------------------------------------------------------------

unsafe fn arg(args: *const u64, i: usize) -> u64 {
    *args.add(i)
}

fn stdout_fp() -> usize {
    iob_base() + FILE_SIZE
}

fn emit_fp(fp: usize, bytes: &[u8]) -> u64 {
    match stream_write(fp, bytes) {
        Ok(n) => n as u64,
        Err(()) => u64::MAX,
    }
}

/// Copies `out` into a narrow buffer of `cap` bytes. `c99`: truncate + NUL, return
/// full length. Otherwise (_snprintf): no NUL when it doesn't fit, return -1.
unsafe fn emit_buf(buf: *mut u8, cap: usize, out: &[u8], c99: bool) -> u64 {
    if c99 {
        if cap > 0 && !buf.is_null() {
            let n = out.len().min(cap - 1);
            core::ptr::copy_nonoverlapping(out.as_ptr(), buf, n);
            *buf.add(n) = 0;
        }
        return out.len() as u64;
    }
    if out.len() > cap {
        if !buf.is_null() {
            core::ptr::copy_nonoverlapping(out.as_ptr(), buf, cap);
        }
        return (-1i64) as u64;
    }
    core::ptr::copy_nonoverlapping(out.as_ptr(), buf, out.len());
    if out.len() < cap {
        *buf.add(out.len()) = 0;
    }
    out.len() as u64
}

unsafe fn emit_wbuf(buf: *mut u16, cap: usize, out: &[u8], c99: bool) -> u64 {
    let w: Vec<u16> = String::from_utf8_lossy(out).encode_utf16().collect();
    if c99 {
        if cap > 0 && !buf.is_null() {
            let n = w.len().min(cap - 1);
            core::ptr::copy_nonoverlapping(w.as_ptr(), buf, n);
            *buf.add(n) = 0;
        }
        return w.len() as u64;
    }
    if w.len() > cap {
        core::ptr::copy_nonoverlapping(w.as_ptr(), buf, cap);
        return (-1i64) as u64;
    }
    core::ptr::copy_nonoverlapping(w.as_ptr(), buf, w.len());
    if w.len() < cap {
        *buf.add(w.len()) = 0;
    }
    w.len() as u64
}

macro_rules! fmt_c {
    ($args:expr, $fi:expr) => {{
        let mut va = VaList::new($args.add($fi + 1));
        fmt::format_c(arg($args, $fi) as *const u8, &mut va, Flavor::Msvcrt)
    }};
}

macro_rules! fmt_w {
    ($args:expr, $fi:expr) => {{
        let mut va = VaList::new($args.add($fi + 1));
        fmt::format_w(arg($args, $fi) as *const u16, &mut va, Flavor::Msvcrt)
    }};
}

extern "win64" fn va_printf(args: *const u64) -> u64 {
    unsafe { emit_fp(stdout_fp(), &fmt_c!(args, 0)) }
}

extern "win64" fn va_fprintf(args: *const u64) -> u64 {
    unsafe { emit_fp(arg(args, 0) as usize, &fmt_c!(args, 1)) }
}

extern "win64" fn va_sprintf(args: *const u64) -> u64 {
    unsafe {
        let out = fmt_c!(args, 1);
        emit_buf(arg(args, 0) as *mut u8, usize::MAX, &out, true)
    }
}

extern "win64" fn va_snprintf_c99(args: *const u64) -> u64 {
    unsafe {
        let out = fmt_c!(args, 2);
        emit_buf(arg(args, 0) as *mut u8, arg(args, 1) as usize, &out, true)
    }
}

extern "win64" fn va_snprintf_ms(args: *const u64) -> u64 {
    unsafe {
        let out = fmt_c!(args, 2);
        emit_buf(arg(args, 0) as *mut u8, arg(args, 1) as usize, &out, false)
    }
}

extern "win64" fn va_sprintf_s(args: *const u64) -> u64 {
    unsafe {
        let out = fmt_c!(args, 2);
        emit_buf(arg(args, 0) as *mut u8, arg(args, 1) as usize, &out, true)
    }
}

extern "win64" fn va_scprintf(args: *const u64) -> u64 {
    unsafe { fmt_c!(args, 0).len() as u64 }
}

extern "win64" fn va_wprintf(args: *const u64) -> u64 {
    unsafe { emit_fp(stdout_fp(), &fmt_w!(args, 0)) }
}

extern "win64" fn va_fwprintf(args: *const u64) -> u64 {
    unsafe { emit_fp(arg(args, 0) as usize, &fmt_w!(args, 1)) }
}

extern "win64" fn va_swprintf_ms(args: *const u64) -> u64 {
    // msvcrt swprintf(buf, fmt, ...) without a size
    unsafe {
        let out = fmt_w!(args, 1);
        emit_wbuf(arg(args, 0) as *mut u16, usize::MAX, &out, true)
    }
}

extern "win64" fn va_snwprintf(args: *const u64) -> u64 {
    unsafe {
        let out = fmt_w!(args, 2);
        emit_wbuf(arg(args, 0) as *mut u16, arg(args, 1) as usize, &out, false)
    }
}

extern "win64" fn va_sscanf(args: *const u64) -> u64 {
    unsafe {
        let s = CStr::from_ptr(arg(args, 0) as *const c_char).to_bytes();
        let f = CStr::from_ptr(arg(args, 1) as *const c_char).to_bytes();
        let mut va = VaList::new(args.add(2));
        let mut src = fmt::StrSource { data: s, pos: 0 };
        fmt::scan(&mut src, f, &mut va) as i64 as u64
    }
}

extern "win64" fn va_scanf(args: *const u64) -> u64 {
    unsafe {
        let f = CStr::from_ptr(arg(args, 0) as *const c_char).to_bytes();
        let mut va = VaList::new(args.add(1));
        let mut src = StreamSource(iob_base());
        fmt::scan(&mut src, f, &mut va) as i64 as u64
    }
}

extern "win64" fn va_fscanf(args: *const u64) -> u64 {
    unsafe {
        let f = CStr::from_ptr(arg(args, 1) as *const c_char).to_bytes();
        let mut va = VaList::new(args.add(2));
        let mut src = StreamSource(arg(args, 0) as usize);
        fmt::scan(&mut src, f, &mut va) as i64 as u64
    }
}

// --- v* variants (explicit va_list) -----------------------------------------------------

extern "win64" fn crt_vprintf(f: *const u8, va: *const u64) -> i32 {
    let mut v = VaList::new(va);
    emit_fp(stdout_fp(), &unsafe {
        fmt::format_c(f, &mut v, Flavor::Msvcrt)
    }) as i32
}

extern "win64" fn crt_vfprintf(fp: usize, f: *const u8, va: *const u64) -> i32 {
    let mut v = VaList::new(va);
    emit_fp(fp, &unsafe { fmt::format_c(f, &mut v, Flavor::Msvcrt) }) as i32
}

extern "win64" fn crt_vsprintf(buf: *mut u8, f: *const u8, va: *const u64) -> i32 {
    let mut v = VaList::new(va);
    let out = unsafe { fmt::format_c(f, &mut v, Flavor::Msvcrt) };
    unsafe { emit_buf(buf, usize::MAX, &out, true) as i32 }
}

extern "win64" fn crt_vsnprintf_ms(buf: *mut u8, n: usize, f: *const u8, va: *const u64) -> i32 {
    let mut v = VaList::new(va);
    let out = unsafe { fmt::format_c(f, &mut v, Flavor::Msvcrt) };
    unsafe { emit_buf(buf, n, &out, false) as i32 }
}

extern "win64" fn crt_vsnprintf_c99(buf: *mut u8, n: usize, f: *const u8, va: *const u64) -> i32 {
    let mut v = VaList::new(va);
    let out = unsafe { fmt::format_c(f, &mut v, Flavor::Msvcrt) };
    unsafe { emit_buf(buf, n, &out, true) as i32 }
}

extern "win64" fn crt_vscprintf(f: *const u8, va: *const u64) -> i32 {
    let mut v = VaList::new(va);
    unsafe { fmt::format_c(f, &mut v, Flavor::Msvcrt).len() as i32 }
}

extern "win64" fn crt_vfwprintf(fp: usize, f: *const u16, va: *const u64) -> i32 {
    let mut v = VaList::new(va);
    emit_fp(fp, &unsafe { fmt::format_w(f, &mut v, Flavor::Msvcrt) }) as i32
}

extern "win64" fn crt_vsnwprintf(buf: *mut u16, n: usize, f: *const u16, va: *const u64) -> i32 {
    let mut v = VaList::new(va);
    let out = unsafe { fmt::format_w(f, &mut v, Flavor::Msvcrt) };
    unsafe { emit_wbuf(buf, n, &out, false) as i32 }
}

extern "win64" fn crt_vsscanf(s: *const u8, f: *const u8, va: *const u64) -> i32 {
    unsafe {
        let data = CStr::from_ptr(s as *const c_char).to_bytes();
        let fmtb = CStr::from_ptr(f as *const c_char).to_bytes();
        let mut v = VaList::new(va);
        let mut src = fmt::StrSource { data, pos: 0 };
        fmt::scan(&mut src, fmtb, &mut v)
    }
}

// --- UCRT __stdio_common_* -------------------------------------------------------------

const UCRT_LEGACY_VSPRINTF_NULL_TERMINATION: u64 = 0x1;
const UCRT_STANDARD_SNPRINTF_BEHAVIOR: u64 = 0x2;

extern "win64" fn ucrt_vfprintf(
    _opts: u64,
    fp: usize,
    f: *const u8,
    _loc: usize,
    va: *const u64,
) -> i32 {
    let mut v = VaList::new(va);
    emit_fp(fp, &unsafe { fmt::format_c(f, &mut v, Flavor::Ucrt) }) as i32
}

extern "win64" fn ucrt_vfwprintf(
    _opts: u64,
    fp: usize,
    f: *const u16,
    _loc: usize,
    va: *const u64,
) -> i32 {
    let mut v = VaList::new(va);
    emit_fp(fp, &unsafe { fmt::format_w(f, &mut v, Flavor::Ucrt) }) as i32
}

extern "win64" fn ucrt_vsprintf(
    opts: u64,
    buf: *mut u8,
    n: usize,
    f: *const u8,
    _loc: usize,
    va: *const u64,
) -> i32 {
    let mut v = VaList::new(va);
    let out = unsafe { fmt::format_c(f, &mut v, Flavor::Ucrt) };
    if buf.is_null() && n == 0 {
        return out.len() as i32;
    }
    let standard = opts & UCRT_STANDARD_SNPRINTF_BEHAVIOR != 0;
    if out.len() >= n {
        if n > 0 {
            unsafe {
                core::ptr::copy_nonoverlapping(out.as_ptr(), buf, n - 1);
                if standard || opts & UCRT_LEGACY_VSPRINTF_NULL_TERMINATION == 0 {
                    *buf.add(n - 1) = 0;
                }
            }
        }
        return if standard { out.len() as i32 } else { -1 };
    }
    unsafe {
        core::ptr::copy_nonoverlapping(out.as_ptr(), buf, out.len());
        *buf.add(out.len()) = 0;
    }
    out.len() as i32
}

extern "win64" fn ucrt_vsprintf_s(
    _opts: u64,
    buf: *mut u8,
    n: usize,
    f: *const u8,
    _loc: usize,
    va: *const u64,
) -> i32 {
    let mut v = VaList::new(va);
    let out = unsafe { fmt::format_c(f, &mut v, Flavor::Ucrt) };
    if out.len() >= n {
        if n > 0 {
            unsafe { *buf = 0 };
        }
        set_errno(ERANGE);
        return -1;
    }
    unsafe {
        core::ptr::copy_nonoverlapping(out.as_ptr(), buf, out.len());
        *buf.add(out.len()) = 0;
    }
    out.len() as i32
}

extern "win64" fn ucrt_vsnprintf_s(
    _opts: u64,
    buf: *mut u8,
    n: usize,
    count: usize,
    f: *const u8,
    _loc: usize,
    va: *const u64,
) -> i32 {
    let mut v = VaList::new(va);
    let out = unsafe { fmt::format_c(f, &mut v, Flavor::Ucrt) };
    let limit = count.min(n.saturating_sub(1));
    let k = out.len().min(limit);
    if n > 0 {
        unsafe {
            core::ptr::copy_nonoverlapping(out.as_ptr(), buf, k);
            *buf.add(k) = 0;
        }
    }
    if out.len() > limit {
        -1
    } else {
        out.len() as i32
    }
}

extern "win64" fn ucrt_vswprintf(
    opts: u64,
    buf: *mut u16,
    n: usize,
    f: *const u16,
    _loc: usize,
    va: *const u64,
) -> i32 {
    let mut v = VaList::new(va);
    let out = unsafe { fmt::format_w(f, &mut v, Flavor::Ucrt) };
    let w: Vec<u16> = String::from_utf8_lossy(&out).encode_utf16().collect();
    if buf.is_null() && n == 0 {
        return w.len() as i32;
    }
    let standard = opts & UCRT_STANDARD_SNPRINTF_BEHAVIOR != 0;
    unsafe {
        if w.len() >= n {
            if n > 0 {
                core::ptr::copy_nonoverlapping(w.as_ptr(), buf, n - 1);
                *buf.add(n - 1) = 0;
            }
            return if standard { w.len() as i32 } else { -1 };
        }
        core::ptr::copy_nonoverlapping(w.as_ptr(), buf, w.len());
        *buf.add(w.len()) = 0;
    }
    w.len() as i32
}

extern "win64" fn ucrt_vsscanf(
    _opts: u64,
    s: *const u8,
    len: usize,
    f: *const u8,
    _loc: usize,
    va: *const u64,
) -> i32 {
    unsafe {
        let data = if len == usize::MAX {
            CStr::from_ptr(s as *const c_char).to_bytes()
        } else {
            let real = crt_strnlen(s, len);
            core::slice::from_raw_parts(s, real)
        };
        let fmtb = CStr::from_ptr(f as *const c_char).to_bytes();
        let mut v = VaList::new(va);
        let mut src = fmt::StrSource { data, pos: 0 };
        fmt::scan(&mut src, fmtb, &mut v)
    }
}

extern "win64" fn ucrt_vfscanf(
    _opts: u64,
    fp: usize,
    f: *const u8,
    _loc: usize,
    va: *const u64,
) -> i32 {
    unsafe {
        let fmtb = CStr::from_ptr(f as *const c_char).to_bytes();
        let mut v = VaList::new(va);
        let mut src = StreamSource(fp);
        fmt::scan(&mut src, fmtb, &mut v)
    }
}

extern "win64" fn ucrt_p_argc() -> *mut i32 {
    unsafe { core::ptr::addr_of_mut!((*data()).argc) }
}

extern "win64" fn ucrt_p_argv() -> *mut usize {
    unsafe { core::ptr::addr_of_mut!((*data()).argv) }
}

extern "win64" fn ucrt_p_wargv() -> *mut usize {
    unsafe { core::ptr::addr_of_mut!((*data()).wargv) }
}

extern "win64" fn ucrt_p_environ() -> *mut usize {
    unsafe { core::ptr::addr_of_mut!((*data()).environ) }
}

extern "win64" fn ucrt_p_wenviron() -> *mut usize {
    unsafe { core::ptr::addr_of_mut!((*data()).wenviron) }
}

extern "win64" fn ucrt_p_acmdln() -> *mut usize {
    unsafe { core::ptr::addr_of_mut!((*data()).acmdln) }
}

extern "win64" fn ucrt_p_wcmdln() -> *mut usize {
    unsafe { core::ptr::addr_of_mut!((*data()).wcmdln) }
}

extern "win64" fn ucrt_p_commode() -> *mut i32 {
    unsafe { core::ptr::addr_of_mut!((*data()).commode) }
}

extern "win64" fn ucrt_p_fmode() -> *mut i32 {
    unsafe { core::ptr::addr_of_mut!((*data()).fmode) }
}

extern "win64" fn ucrt_get_initial_environment() -> usize {
    unsafe { (*data()).environ }
}

extern "win64" fn ucrt_get_initial_wide_environment() -> usize {
    unsafe { (*data()).wenviron }
}

extern "win64" fn ucrt_p_pctype() -> *mut usize {
    unsafe { core::ptr::addr_of_mut!((*data()).pctype) }
}

extern "win64" fn ucrt_set_fmode(m: i32) -> i32 {
    unsafe { (*data()).fmode = m };
    0
}

// ---------------------------------------------------------------------------
// Environment, process, misc
// ---------------------------------------------------------------------------

fn env_cache() -> &'static Mutex<HashMap<String, CString>> {
    static C: OnceLock<Mutex<HashMap<String, CString>>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(HashMap::new()))
}

extern "win64" fn crt_getenv(name: *const c_char) -> *const c_char {
    let n = unsafe { ansi_ptr_to_string(name) };
    let v = std::env::var(&n).ok().or_else(|| {
        let up = n.to_uppercase();
        std::env::vars()
            .find(|(k, _)| k.to_uppercase() == up)
            .map(|(_, v)| v)
    });
    match v {
        Some(v) => {
            let mut c = env_cache().lock().unwrap();
            let entry = c.entry(n).or_default();
            if entry.to_str().ok() != Some(v.as_str()) {
                *entry = CString::new(v).unwrap_or_default();
            }
            entry.as_ptr()
        }
        None => core::ptr::null(),
    }
}

extern "win64" fn crt_wgetenv(name: *const u16) -> *const u16 {
    let n = unsafe { wide_ptr_to_string(name) };
    match std::env::var(&n) {
        Ok(v) => leak_w(&v),
        Err(_) => core::ptr::null(),
    }
}

extern "win64" fn crt_putenv(s: *const c_char) -> i32 {
    let st = unsafe { ansi_ptr_to_string(s) };
    match st.split_once('=') {
        Some((k, v)) if !k.is_empty() => {
            if v.is_empty() {
                std::env::remove_var(k);
            } else {
                std::env::set_var(k, v);
            }
            0
        }
        _ => -1,
    }
}

extern "win64" fn crt_system(cmd: *const c_char) -> i32 {
    if cmd.is_null() {
        return 1;
    }
    flush_all();
    let c = unsafe { ansi_ptr_to_string(cmd) };
    match std::process::Command::new("/bin/sh")
        .arg("-c")
        .arg(&c)
        .status()
    {
        Ok(s) => s.code().unwrap_or(1),
        Err(_) => -1,
    }
}

static RAND_STATE: Mutex<u32> = Mutex::new(1);

extern "win64" fn crt_srand(seed: u32) {
    *RAND_STATE.lock().unwrap() = seed;
}

extern "win64" fn crt_rand() -> i32 {
    // Microsoft's LCG: programs see the same sequence as on Windows.
    let mut s = RAND_STATE.lock().unwrap();
    *s = s.wrapping_mul(214_013).wrapping_add(2_531_011);
    ((*s >> 16) & 0x7FFF) as i32
}

extern "win64" fn crt_rand_s(out: *mut u32) -> i32 {
    let mut b = [0u8; 4];
    crate::ntdll::random_bytes(&mut b);
    unsafe { *out = u32::from_le_bytes(b) };
    0
}

unsafe fn sort_elements(base: *mut u8, n: usize, size: usize, cmp: usize, ctx: Option<usize>) {
    if n < 2 || size == 0 {
        return;
    }
    let call = |a: &[u8], b: &[u8]| -> i32 {
        match ctx {
            None => {
                let f: extern "win64" fn(*const u8, *const u8) -> i32 = core::mem::transmute(cmp);
                f(a.as_ptr(), b.as_ptr())
            }
            Some(c) => {
                let f: extern "win64" fn(usize, *const u8, *const u8) -> i32 =
                    core::mem::transmute(cmp);
                f(c, a.as_ptr(), b.as_ptr())
            }
        }
    };
    let mut items: Vec<Vec<u8>> = (0..n)
        .map(|i| core::slice::from_raw_parts(base.add(i * size), size).to_vec())
        .collect();
    // Bottom-up merge sort: never panics on inconsistent comparators.
    let mut width = 1;
    while width < n {
        let mut merged = Vec::with_capacity(n);
        let mut i = 0;
        while i < n {
            let mid = (i + width).min(n);
            let end = (i + 2 * width).min(n);
            let (mut l, mut r) = (i, mid);
            while l < mid && r < end {
                if call(&items[r], &items[l]) < 0 {
                    merged.push(core::mem::take(&mut items[r]));
                    r += 1;
                } else {
                    merged.push(core::mem::take(&mut items[l]));
                    l += 1;
                }
            }
            while l < mid {
                merged.push(core::mem::take(&mut items[l]));
                l += 1;
            }
            while r < end {
                merged.push(core::mem::take(&mut items[r]));
                r += 1;
            }
            i = end;
        }
        items = merged;
        width *= 2;
    }
    for (i, it) in items.iter().enumerate() {
        core::ptr::copy_nonoverlapping(it.as_ptr(), base.add(i * size), size);
    }
}

extern "win64" fn crt_qsort(base: *mut u8, n: usize, size: usize, cmp: usize) {
    unsafe { sort_elements(base, n, size, cmp, None) }
}

extern "win64" fn crt_qsort_s(base: *mut u8, n: usize, size: usize, cmp: usize, ctx: usize) {
    unsafe { sort_elements(base, n, size, cmp, Some(ctx)) }
}

extern "win64" fn crt_bsearch(
    key: *const u8,
    base: *const u8,
    n: usize,
    size: usize,
    cmp: usize,
) -> *const u8 {
    let f: extern "win64" fn(*const u8, *const u8) -> i32 = unsafe { core::mem::transmute(cmp) };
    let (mut lo, mut hi) = (0usize, n);
    while lo < hi {
        let mid = (lo + hi) / 2;
        let p = unsafe { base.add(mid * size) };
        match f(key, p) {
            0 => return p,
            r if r < 0 => hi = mid,
            _ => lo = mid + 1,
        }
    }
    core::ptr::null()
}

extern "win64" fn crt_beginthreadex(
    _sec: usize,
    stack: u32,
    start: usize,
    arg: usize,
    flags: u32,
    tid: *mut u32,
) -> usize {
    let f = kernel32::resolve("CreateThread").unwrap();
    let create: extern "win64" fn(usize, usize, usize, usize, u32, *mut u32) -> usize =
        unsafe { core::mem::transmute(f) };
    create(0, stack as usize, start, arg, flags, tid)
}

extern "win64" fn crt_beginthread(start: usize, stack: u32, arg: usize) -> usize {
    crt_beginthreadex(0, stack, start, arg, 0, core::ptr::null_mut())
}

extern "win64" fn crt_endthreadex(code: u32) {
    let f = kernel32::resolve("ExitThread").unwrap();
    let exit: extern "win64" fn(u32) = unsafe { core::mem::transmute(f) };
    exit(code);
}

// --- locale ---------------------------------------------------------------------------

fn lconv() -> usize {
    static L: OnceLock<usize> = OnceLock::new();
    *L.get_or_init(|| {
        let block = Box::leak(Box::new([0u8; 256]));
        let p = block.as_mut_ptr() as usize;
        let s = |t: &str| leak_c(t) as usize;
        let ptrs = [
            s("."),
            s(""),
            s(""),
            s(""),
            s(""),
            s(""),
            s(""),
            s(""),
            s(""),
            s(""),
        ];
        for (i, v) in ptrs.iter().enumerate() {
            unsafe { core::ptr::write_unaligned((p + i * 8) as *mut usize, *v) };
        }
        for i in 0..8 {
            block[80 + i] = 127; // CHAR_MAX: "not available"
        }
        let w = |t: &str| leak_w(t) as usize;
        let wptrs = [w("."), w(""), w(""), w(""), w(""), w(""), w(""), w("")];
        for (i, v) in wptrs.iter().enumerate() {
            unsafe { core::ptr::write_unaligned((p + 88 + i * 8) as *mut usize, *v) };
        }
        p
    })
}

extern "win64" fn crt_localeconv() -> usize {
    lconv()
}

extern "win64" fn crt_setlocale(_cat: i32, _locale: *const c_char) -> *const c_char {
    c"C".as_ptr()
}

extern "win64" fn crt_wsetlocale(_cat: i32, _locale: *const u16) -> *const u16 {
    static C: [u16; 2] = [b'C' as u16, 0];
    C.as_ptr()
}

extern "win64" fn crt_lc_codepage() -> u32 {
    0
}

extern "win64" fn crt_mb_cur_max() -> i32 {
    1
}

// ---------------------------------------------------------------------------
// Time
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Default)]
#[repr(C)]
struct Tm {
    sec: i32,
    min: i32,
    hour: i32,
    mday: i32,
    mon: i32,
    year: i32,
    wday: i32,
    yday: i32,
    isdst: i32,
}

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn tm_from_secs(t: i64) -> Tm {
    let days = t.div_euclid(86_400);
    let sod = t.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    let yday = days - days_from_civil(y, 1, 1);
    Tm {
        sec: (sod % 60) as i32,
        min: (sod / 60 % 60) as i32,
        hour: (sod / 3600) as i32,
        mday: d as i32,
        mon: m as i32 - 1,
        year: (y - 1900) as i32,
        wday: (days + 4).rem_euclid(7) as i32,
        yday: yday as i32,
        isdst: 0,
    }
}

fn secs_from_tm(tm: &Tm) -> i64 {
    let y = tm.year as i64 + 1900 + (tm.mon as i64).div_euclid(12);
    let m = (tm.mon as i64).rem_euclid(12) as u32 + 1;
    days_from_civil(y, m, 1) * 86_400
        + (tm.mday as i64 - 1) * 86_400
        + tm.hour as i64 * 3600
        + tm.min as i64 * 60
        + tm.sec as i64
}

thread_local! {
    static TM_BUF: std::cell::RefCell<Box<Tm>> = std::cell::RefCell::new(Box::default());
    static ASC_BUF: std::cell::RefCell<Box<[u8; 32]>> = std::cell::RefCell::new(Box::new([0u8; 32]));
}

fn tm_static(tm: Tm) -> *mut Tm {
    TM_BUF.with(|b| {
        let mut b = b.borrow_mut();
        **b = tm;
        &mut **b as *mut Tm
    })
}

extern "win64" fn crt_time64(out: *mut i64) -> i64 {
    let t = now_secs();
    if !out.is_null() {
        unsafe { *out = t };
    }
    t
}

extern "win64" fn crt_time32(out: *mut i32) -> i32 {
    let t = now_secs() as i32;
    if !out.is_null() {
        unsafe { *out = t };
    }
    t
}

extern "win64" fn crt_clock() -> i32 {
    static START: OnceLock<std::time::Instant> = OnceLock::new();
    START
        .get_or_init(std::time::Instant::now)
        .elapsed()
        .as_millis() as i32
}

extern "win64" fn crt_difftime(a: i64, b: i64) -> f64 {
    (a - b) as f64
}

extern "win64" fn crt_localtime64(t: *const i64) -> *mut Tm {
    let s = unsafe { *t };
    tm_static(tm_from_secs(s + local_offset_secs(s)))
}

extern "win64" fn crt_localtime32(t: *const i32) -> *mut Tm {
    let s = unsafe { *t } as i64;
    tm_static(tm_from_secs(s + local_offset_secs(s)))
}

extern "win64" fn crt_gmtime64(t: *const i64) -> *mut Tm {
    tm_static(tm_from_secs(unsafe { *t }))
}

extern "win64" fn crt_gmtime32(t: *const i32) -> *mut Tm {
    tm_static(tm_from_secs(unsafe { *t } as i64))
}

extern "win64" fn crt_localtime64_s(out: *mut Tm, t: *const i64) -> i32 {
    let s = unsafe { *t };
    unsafe { *out = tm_from_secs(s + local_offset_secs(s)) };
    0
}

extern "win64" fn crt_gmtime64_s(out: *mut Tm, t: *const i64) -> i32 {
    unsafe { *out = tm_from_secs(*t) };
    0
}

extern "win64" fn crt_mktime64(tm: *mut Tm) -> i64 {
    let local = secs_from_tm(unsafe { &*tm });
    let utc = local - local_offset_secs(local);
    unsafe { *tm = tm_from_secs(local) };
    utc
}

extern "win64" fn crt_mkgmtime64(tm: *mut Tm) -> i64 {
    let s = secs_from_tm(unsafe { &*tm });
    unsafe { *tm = tm_from_secs(s) };
    s
}

const WDAY: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];
const MON: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

fn strftime_impl(fmt: &[u8], tm: &Tm) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < fmt.len() {
        if fmt[i] != b'%' || i + 1 >= fmt.len() {
            out.push(fmt[i]);
            i += 1;
            continue;
        }
        i += 1;
        let mut c = fmt[i];
        let alt = c == b'#';
        if alt && i + 1 < fmt.len() {
            i += 1;
            c = fmt[i];
        }
        let num = |v: i32, w: usize| {
            if alt {
                v.to_string()
            } else {
                format!("{:0w$}", v, w = w)
            }
        };
        let s: String = match c {
            b'a' => WDAY[tm.wday.rem_euclid(7) as usize][..3].into(),
            b'A' => WDAY[tm.wday.rem_euclid(7) as usize].into(),
            b'b' | b'h' => MON[tm.mon.rem_euclid(12) as usize][..3].into(),
            b'B' => MON[tm.mon.rem_euclid(12) as usize].into(),
            b'c' => format!(
                "{:02}/{:02}/{:02} {:02}:{:02}:{:02}",
                tm.mon + 1,
                tm.mday,
                (tm.year + 1900) % 100,
                tm.hour,
                tm.min,
                tm.sec
            ),
            b'd' => num(tm.mday, 2),
            b'e' => format!("{:2}", tm.mday),
            b'D' | b'x' => format!(
                "{:02}/{:02}/{:02}",
                tm.mon + 1,
                tm.mday,
                (tm.year + 1900) % 100
            ),
            b'F' => format!("{}-{:02}-{:02}", tm.year + 1900, tm.mon + 1, tm.mday),
            b'H' => num(tm.hour, 2),
            b'I' => num(if tm.hour % 12 == 0 { 12 } else { tm.hour % 12 }, 2),
            b'j' => num(tm.yday + 1, 3),
            b'm' => num(tm.mon + 1, 2),
            b'M' => num(tm.min, 2),
            b'n' => "\n".into(),
            b'p' => if tm.hour < 12 { "AM" } else { "PM" }.into(),
            b'S' => num(tm.sec, 2),
            b't' => "\t".into(),
            b'T' | b'X' => format!("{:02}:{:02}:{:02}", tm.hour, tm.min, tm.sec),
            b'u' => (if tm.wday == 0 { 7 } else { tm.wday }).to_string(),
            b'w' => tm.wday.to_string(),
            b'y' => num((tm.year + 1900) % 100, 2),
            b'Y' => (tm.year + 1900).to_string(),
            b'z' => {
                let off = local_offset_secs(now_secs()) / 60;
                format!(
                    "{}{:02}{:02}",
                    if off < 0 { '-' } else { '+' },
                    off.abs() / 60,
                    off.abs() % 60
                )
            }
            b'Z' => "UTC".into(),
            b'%' => "%".into(),
            other => format!("%{}", other as char),
        };
        out.extend_from_slice(s.as_bytes());
        i += 1;
    }
    out
}

extern "win64" fn crt_strftime(
    buf: *mut u8,
    max: usize,
    fmt: *const c_char,
    tm: *const Tm,
) -> usize {
    let f = unsafe { CStr::from_ptr(fmt) }.to_bytes();
    let out = strftime_impl(f, unsafe { &*tm });
    if out.len() + 1 > max {
        return 0;
    }
    unsafe {
        core::ptr::copy_nonoverlapping(out.as_ptr(), buf, out.len());
        *buf.add(out.len()) = 0;
    }
    out.len()
}

extern "win64" fn crt_wcsftime(buf: *mut u16, max: usize, fmt: *const u16, tm: *const Tm) -> usize {
    let f = unsafe { wide_ptr_to_string(fmt) };
    let out = strftime_impl(f.as_bytes(), unsafe { &*tm });
    let w: Vec<u16> = String::from_utf8_lossy(&out).encode_utf16().collect();
    if w.len() + 1 > max {
        return 0;
    }
    unsafe {
        core::ptr::copy_nonoverlapping(w.as_ptr(), buf, w.len());
        *buf.add(w.len()) = 0;
    }
    w.len()
}

extern "win64" fn crt_asctime(tm: *const Tm) -> *const u8 {
    let t = unsafe { &*tm };
    let s = format!(
        "{} {} {:2} {:02}:{:02}:{:02} {}\n\0",
        &WDAY[t.wday.rem_euclid(7) as usize][..3],
        &MON[t.mon.rem_euclid(12) as usize][..3],
        t.mday,
        t.hour,
        t.min,
        t.sec,
        t.year + 1900
    );
    ASC_BUF.with(|b| {
        let mut b = b.borrow_mut();
        let n = s.len().min(31);
        b[..n].copy_from_slice(&s.as_bytes()[..n]);
        b[n] = 0;
        b.as_ptr()
    })
}

extern "win64" fn crt_ctime64(t: *const i64) -> *const u8 {
    crt_asctime(crt_localtime64(t))
}

// ---------------------------------------------------------------------------
// Math
// ---------------------------------------------------------------------------

macro_rules! math1 {
    ($($name:ident => $e:expr),* $(,)?) => {
        $(extern "win64" fn $name(x: f64) -> f64 { let f: fn(f64) -> f64 = $e; f(x) })*
    };
}

math1! {
    m_sqrt => f64::sqrt, m_sin => f64::sin, m_cos => f64::cos, m_tan => f64::tan,
    m_asin => f64::asin, m_acos => f64::acos, m_atan => f64::atan, m_sinh => f64::sinh,
    m_cosh => f64::cosh, m_tanh => f64::tanh, m_exp => f64::exp, m_log => f64::ln,
    m_log10 => f64::log10, m_log2 => f64::log2, m_floor => f64::floor, m_ceil => f64::ceil,
    m_fabs => f64::abs, m_round => f64::round, m_trunc => f64::trunc, m_cbrt => f64::cbrt,
    m_exp2 => f64::exp2, m_log1p => f64::ln_1p, m_expm1 => f64::exp_m1,
}

extern "win64" fn m_pow(x: f64, y: f64) -> f64 {
    x.powf(y)
}
extern "win64" fn m_atan2(y: f64, x: f64) -> f64 {
    y.atan2(x)
}
extern "win64" fn m_fmod(x: f64, y: f64) -> f64 {
    x % y
}
extern "win64" fn m_hypot(x: f64, y: f64) -> f64 {
    x.hypot(y)
}
extern "win64" fn m_ldexp(x: f64, e: i32) -> f64 {
    x * 2f64.powi(e)
}
extern "win64" fn m_frexp(x: f64, e: *mut i32) -> f64 {
    if x == 0.0 || !x.is_finite() {
        unsafe { *e = 0 };
        return x;
    }
    let exp = x.abs().log2().floor() as i32 + 1;
    unsafe { *e = exp };
    x / 2f64.powi(exp)
}
extern "win64" fn m_modf(x: f64, ip: *mut f64) -> f64 {
    let t = x.trunc();
    unsafe { *ip = t };
    x - t
}
extern "win64" fn m_isnan(x: f64) -> i32 {
    x.is_nan() as i32
}
extern "win64" fn m_finite(x: f64) -> i32 {
    x.is_finite() as i32
}
extern "win64" fn m_copysign(x: f64, y: f64) -> f64 {
    x.copysign(y)
}
extern "win64" fn m_sqrtf(x: f32) -> f32 {
    x.sqrt()
}
extern "win64" fn m_sinf(x: f32) -> f32 {
    x.sin()
}
extern "win64" fn m_cosf(x: f32) -> f32 {
    x.cos()
}
extern "win64" fn m_powf(x: f32, y: f32) -> f32 {
    x.powf(y)
}
extern "win64" fn m_lround(x: f64) -> i32 {
    x.round() as i32
}

// ---------------------------------------------------------------------------
// setjmp / longjmp (Microsoft x64 _JUMP_BUFFER layout)
// ---------------------------------------------------------------------------

core::arch::global_asm!(
    ".globl peloader_crt_setjmp",
    "peloader_crt_setjmp:",
    "mov [rcx], rdx",
    "mov [rcx+0x08], rbx",
    "lea rax, [rsp+8]",
    "mov [rcx+0x10], rax",
    "mov [rcx+0x18], rbp",
    "mov [rcx+0x20], rsi",
    "mov [rcx+0x28], rdi",
    "mov [rcx+0x30], r12",
    "mov [rcx+0x38], r13",
    "mov [rcx+0x40], r14",
    "mov [rcx+0x48], r15",
    "mov rax, [rsp]",
    "mov [rcx+0x50], rax",
    "stmxcsr [rcx+0x58]",
    "fnstcw [rcx+0x5C]",
    "movdqu [rcx+0x60], xmm6",
    "movdqu [rcx+0x70], xmm7",
    "movdqu [rcx+0x80], xmm8",
    "movdqu [rcx+0x90], xmm9",
    "movdqu [rcx+0xA0], xmm10",
    "movdqu [rcx+0xB0], xmm11",
    "movdqu [rcx+0xC0], xmm12",
    "movdqu [rcx+0xD0], xmm13",
    "movdqu [rcx+0xE0], xmm14",
    "movdqu [rcx+0xF0], xmm15",
    "xor eax, eax",
    "ret",
    "",
    ".globl peloader_crt_longjmp",
    "peloader_crt_longjmp:",
    "mov eax, edx",
    "test eax, eax",
    "jnz 2f",
    "inc eax",
    "2:",
    "mov rbx, [rcx+0x08]",
    "mov rbp, [rcx+0x18]",
    "mov rsi, [rcx+0x20]",
    "mov rdi, [rcx+0x28]",
    "mov r12, [rcx+0x30]",
    "mov r13, [rcx+0x38]",
    "mov r14, [rcx+0x40]",
    "mov r15, [rcx+0x48]",
    "ldmxcsr [rcx+0x58]",
    "fldcw [rcx+0x5C]",
    "movdqu xmm6, [rcx+0x60]",
    "movdqu xmm7, [rcx+0x70]",
    "movdqu xmm8, [rcx+0x80]",
    "movdqu xmm9, [rcx+0x90]",
    "movdqu xmm10, [rcx+0xA0]",
    "movdqu xmm11, [rcx+0xB0]",
    "movdqu xmm12, [rcx+0xC0]",
    "movdqu xmm13, [rcx+0xD0]",
    "movdqu xmm14, [rcx+0xE0]",
    "movdqu xmm15, [rcx+0xF0]",
    "mov rdx, [rcx+0x50]",
    "mov rsp, [rcx+0x10]",
    "jmp rdx",
);

extern "C" {
    fn peloader_crt_setjmp();
    fn peloader_crt_longjmp();
}

// ---------------------------------------------------------------------------
// Name table
// ---------------------------------------------------------------------------

/// Variadic functions get a register-spilling thunk (created once per name).
fn va(name: &str, implementation: usize) -> usize {
    static CACHE: OnceLock<Mutex<HashMap<String, usize>>> = OnceLock::new();
    let mut c = CACHE
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap();
    *c.entry(name.to_string())
        .or_insert_with(|| make_va_thunk(implementation))
}

pub fn resolve(name: &str) -> Option<usize> {
    let d = data();
    Some(match name {
        // data exports
        "_commode" => unsafe { core::ptr::addr_of_mut!((*d).commode) as usize },
        "_fmode" => unsafe { core::ptr::addr_of_mut!((*d).fmode) as usize },
        "__argc" => unsafe { core::ptr::addr_of_mut!((*d).argc) as usize },
        "__argv" => unsafe { core::ptr::addr_of_mut!((*d).argv) as usize },
        "__wargv" => unsafe { core::ptr::addr_of_mut!((*d).wargv) as usize },
        "_environ" => unsafe { core::ptr::addr_of_mut!((*d).environ) as usize },
        "_wenviron" => unsafe { core::ptr::addr_of_mut!((*d).wenviron) as usize },
        "__initenv" => unsafe { core::ptr::addr_of_mut!((*d).initenv) as usize },
        "__winitenv" => unsafe { core::ptr::addr_of_mut!((*d).winitenv) as usize },
        "_acmdln" => unsafe { core::ptr::addr_of_mut!((*d).acmdln) as usize },
        "_wcmdln" => unsafe { core::ptr::addr_of_mut!((*d).wcmdln) as usize },
        "_pgmptr" => unsafe { core::ptr::addr_of_mut!((*d).pgmptr) as usize },
        "_wpgmptr" => unsafe { core::ptr::addr_of_mut!((*d).wpgmptr) as usize },
        "__mb_cur_max" => unsafe { core::ptr::addr_of_mut!((*d).mb_cur_max) as usize },
        "_HUGE" => unsafe { core::ptr::addr_of_mut!((*d).huge) as usize },
        "_timezone" => unsafe { core::ptr::addr_of_mut!((*d).timezone) as usize },
        "_daylight" => unsafe { core::ptr::addr_of_mut!((*d).daylight) as usize },
        "_dstbias" => unsafe { core::ptr::addr_of_mut!((*d).dstbias) as usize },
        "_tzname" => unsafe { core::ptr::addr_of_mut!((*d).tzname) as usize },
        "_pctype" => unsafe { core::ptr::addr_of_mut!((*d).pctype) as usize },
        "_pwctype" => unsafe { core::ptr::addr_of_mut!((*d).pwctype) as usize },
        "_iob" => crt_iob_func(),
        // startup / exit
        "__getmainargs" => a!(crt_getmainargs),
        "__wgetmainargs" => a!(crt_wgetmainargs),
        "__set_app_type"
        | "_set_app_type"
        | "__setusermatherr"
        | "_set_error_mode"
        | "_set_abort_behavior" => {
            a!(crt_set_app_type)
        }
        "_initterm" => a!(crt_initterm),
        "_initterm_e" => a!(crt_initterm_e),
        "atexit" | "_crt_atexit" | "_crt_at_quick_exit" | "at_quick_exit" => a!(crt_atexit),
        "_onexit" => a!(crt_onexit),
        "__dllonexit" => a!(crt_dllonexit),
        "_register_onexit_function" => a!(crt_register_onexit_function),
        "_initialize_onexit_table"
        | "_execute_onexit_table"
        | "_configure_narrow_argv"
        | "_configure_wide_argv"
        | "_initialize_narrow_environment"
        | "_initialize_wide_environment"
        | "_seh_filter_exe"
        | "_seh_filter_dll" => {
            a!(crt_zero_status)
        }
        "exit" => a!(crt_exit),
        "_exit" | "_Exit" | "quick_exit" => a!(crt_quick_exit),
        "_cexit" => a!(crt_cexit),
        "_c_exit" => a!(crt_c_exit),
        "_amsg_exit" => a!(crt_amsg_exit),
        "abort" | "terminate" | "?terminate@@YAXXZ" => a!(crt_abort),
        "_purecall" => a!(crt_purecall),
        "_invalid_parameter_noinfo" | "_invalid_parameter" => a!(crt_invalid_parameter_noinfo),
        "_invalid_parameter_noinfo_noreturn" => a!(crt_invalid_parameter_noinfo_noreturn),
        "_set_invalid_parameter_handler"
        | "_get_invalid_parameter_handler"
        | "_set_purecall_handler"
        | "_set_new_handler"
        | "?set_terminate@@YAP6AXXZP6AXXZ@Z"
        | "_set_thread_local_invalid_parameter_handler" => {
            a!(crt_noop_ptr)
        }
        "_set_new_mode" | "_query_new_mode" | "_crt_debugger_hook" | "__crtGetShowWindowMode" => {
            a!(crt_zero)
        }
        "_configthreadlocale" => a!(crt_configthreadlocale),
        "signal" => a!(crt_signal),
        "raise" => a!(crt_raise),
        "__C_specific_handler" => crate::ntdll::resolve_kernel32_forward("__C_specific_handler")?,
        "_XcptFilter" => a!(crt_zero),
        "_controlfp" | "_control87" | "__control87_2" => a!(crt_controlfp),
        "_controlfp_s" => a!(crt_controlfp_s),
        "_clearfp" | "_statusfp" => a!(crt_zero),
        "_fpreset" | "_tzset" | "_lock" | "_unlock" | "_lock_file" | "_unlock_file" | "_mlock"
        | "_munlock" => a!(crt_noop),
        "_errno" => a!(crt_errno),
        "__doserrno" => a!(crt_doserrno),
        "__p___argc" => a!(ucrt_p_argc),
        "__p___argv" => a!(ucrt_p_argv),
        "__p___wargv" => a!(ucrt_p_wargv),
        "__p__environ" => a!(ucrt_p_environ),
        "__p__wenviron" => a!(ucrt_p_wenviron),
        "__p__acmdln" => a!(ucrt_p_acmdln),
        "__p__wcmdln" => a!(ucrt_p_wcmdln),
        "__p__commode" => a!(ucrt_p_commode),
        "__p__fmode" => a!(ucrt_p_fmode),
        "__p__pctype" => a!(ucrt_p_pctype),
        "_set_fmode" => a!(ucrt_set_fmode),
        "_get_initial_narrow_environment" => a!(ucrt_get_initial_environment),
        "_get_initial_wide_environment" => a!(ucrt_get_initial_wide_environment),
        // memory
        "malloc" | "??2@YAPEAX_K@Z" | "??_U@YAPEAX_K@Z" | "_malloc_base" => a!(crt_malloc),
        "calloc" | "_calloc_base" => a!(crt_calloc),
        "realloc" | "_realloc_base" => a!(crt_realloc),
        "free" | "??3@YAXPEAX@Z" | "??_V@YAXPEAX@Z" | "??3@YAXPEAX_K@Z" | "??_V@YAXPEAX_K@Z"
        | "_free_base" => a!(crt_free),
        "_msize" => a!(crt_msize),
        "_recalloc" => a!(crt_recalloc),
        "_aligned_malloc" => a!(crt_aligned_malloc),
        "_aligned_free" => a!(crt_aligned_free),
        "_aligned_realloc" => a!(crt_aligned_realloc),
        // strings
        "strlen" => a!(crt_strlen),
        "strnlen" => a!(crt_strnlen),
        "strcmp" | "strcoll" => a!(crt_strcmp),
        "strncmp" => a!(crt_strncmp),
        "_stricmp" | "stricmp" | "_strcmpi" | "_stricoll" => a!(crt_stricmp),
        "_strnicmp" | "strnicmp" => a!(crt_strnicmp),
        "strcpy" => a!(crt_strcpy),
        "strncpy" => a!(crt_strncpy),
        "strcat" => a!(crt_strcat),
        "strncat" => a!(crt_strncat),
        "strcpy_s" => a!(crt_strcpy_s),
        "strcat_s" => a!(crt_strcat_s),
        "strncpy_s" => a!(crt_strncpy_s),
        "strchr" => a!(crt_strchr),
        "strrchr" => a!(crt_strrchr),
        "strstr" => a!(crt_strstr),
        "strspn" => a!(crt_strspn),
        "strcspn" => a!(crt_strcspn),
        "strpbrk" => a!(crt_strpbrk),
        "strtok" => a!(crt_strtok),
        "strtok_s" => a!(crt_strtok_s),
        "strdup" | "_strdup" => a!(crt_strdup),
        "_strlwr" | "strlwr" => a!(crt_strlwr),
        "_strupr" | "strupr" => a!(crt_strupr),
        "strxfrm" => a!(crt_strxfrm),
        "strerror" => a!(crt_strerror),
        "strerror_s" => a!(crt_strerror_s),
        "memcpy" | "memmove" => a!(crt_memcpy),
        "memset" => a!(crt_memset),
        "memcmp" => a!(crt_memcmp),
        "_memicmp" => a!(crt_memicmp),
        "memchr" => a!(crt_memchr),
        "memcpy_s" | "memmove_s" => a!(crt_memcpy_s),
        "wcslen" => a!(crt_wcslen),
        "wcsnlen" => a!(crt_wcsnlen),
        "wcscmp" | "wcscoll" => a!(crt_wcscmp),
        "wcsncmp" => a!(crt_wcsncmp),
        "_wcsicmp" | "_wcsicoll" => a!(crt_wcsicmp),
        "wcscpy" => a!(crt_wcscpy),
        "wcsncpy" => a!(crt_wcsncpy),
        "wcscat" => a!(crt_wcscat),
        "wcschr" => a!(crt_wcschr),
        "wcsrchr" => a!(crt_wcsrchr),
        "wcsstr" => a!(crt_wcsstr),
        "_wcsdup" | "wcsdup" => a!(crt_wcsdup),
        "wcsxfrm" => a!(crt_wcsxfrm),
        "wcstombs" => a!(crt_wcstombs),
        "mbstowcs" => a!(crt_mbstowcs),
        "mbtowc" => a!(crt_mbtowc),
        "wctomb" => a!(crt_wctomb),
        "mblen" => a!(crt_mblen),
        "btowc" => a!(crt_btowc),
        // conversions
        "atoi" | "atol" => a!(crt_atoi),
        "atoll" | "_atoi64" => a!(crt_atoll),
        "atof" => a!(crt_atof),
        "strtol" => a!(crt_strtol),
        "strtoul" => a!(crt_strtoul),
        "strtoll" | "_strtoi64" => a!(crt_strtoll),
        "strtoull" | "_strtoui64" => a!(crt_strtoull),
        "strtod" => a!(crt_strtod),
        "strtof" => a!(crt_strtof),
        "wcstol" => a!(crt_wcstol),
        "wcstod" => a!(crt_wcstod),
        "_wtoi" | "_wtol" => a!(crt_wtoi),
        "_itoa" | "_ltoa" | "itoa" => a!(crt_itoa),
        "_i64toa" => a!(crt_i64toa),
        "_ui64toa" | "_ultoa" => a!(crt_ui64toa),
        "abs" | "labs" => a!(crt_abs),
        "llabs" | "_abs64" => a!(crt_llabs),
        "div" | "ldiv" => a!(crt_div),
        // ctype
        "isalpha" | "_isalpha_l" => a!(crt_isalpha),
        "isdigit" | "_isdigit_l" => a!(crt_isdigit),
        "isalnum" => a!(crt_isalnum),
        "isspace" | "_isspace_l" => a!(crt_isspace),
        "isupper" => a!(crt_isupper),
        "islower" => a!(crt_islower),
        "isxdigit" => a!(crt_isxdigit),
        "ispunct" => a!(crt_ispunct),
        "iscntrl" => a!(crt_iscntrl),
        "isblank" => a!(crt_isblank),
        "isprint" => a!(crt_isprint),
        "isgraph" => a!(crt_isgraph),
        "_isctype" | "_isctype_l" => a!(crt_isctype),
        "toupper" | "_toupper" => a!(crt_toupper),
        "tolower" | "_tolower" => a!(crt_tolower),
        "__pctype_func" | "__pwctype_func" => a!(crt_pctype_func),
        "iswalpha" => a!(crt_iswalpha),
        "iswdigit" => a!(crt_iswdigit),
        "iswalnum" => a!(crt_iswalnum),
        "iswspace" => a!(crt_iswspace),
        "iswupper" => a!(crt_iswupper),
        "iswlower" => a!(crt_iswlower),
        "iswxdigit" => a!(crt_iswxdigit),
        "iswpunct" => a!(crt_iswpunct),
        "iswprint" | "iswgraph" => a!(crt_iswprint),
        "iswcntrl" => a!(crt_iswcntrl),
        "iswctype" | "is_wctype" | "_iswctype_l" => a!(crt_iswctype),
        "towupper" => a!(crt_towupper),
        "towlower" => a!(crt_towlower),
        // stdio
        "printf" => va(name, a!(va_printf)),
        "fprintf" => va(name, a!(va_fprintf)),
        "sprintf" => va(name, a!(va_sprintf)),
        "snprintf" => va(name, a!(va_snprintf_c99)),
        "_snprintf" => va(name, a!(va_snprintf_ms)),
        "sprintf_s" | "_snprintf_s" => va(name, a!(va_sprintf_s)),
        "_scprintf" => va(name, a!(va_scprintf)),
        "wprintf" => va(name, a!(va_wprintf)),
        "fwprintf" => va(name, a!(va_fwprintf)),
        "swprintf" => va(name, a!(va_swprintf_ms)),
        "_snwprintf" => va(name, a!(va_snwprintf)),
        "sscanf" | "sscanf_s" => va(name, a!(va_sscanf)),
        "scanf" | "scanf_s" => va(name, a!(va_scanf)),
        "fscanf" | "fscanf_s" => va(name, a!(va_fscanf)),
        "vprintf" => a!(crt_vprintf),
        "vfprintf" => a!(crt_vfprintf),
        "vsprintf" => a!(crt_vsprintf),
        "_vsnprintf" => a!(crt_vsnprintf_ms),
        "vsnprintf" => a!(crt_vsnprintf_c99),
        "_vscprintf" => a!(crt_vscprintf),
        "vfwprintf" => a!(crt_vfwprintf),
        "_vsnwprintf" => a!(crt_vsnwprintf),
        "vsscanf" => a!(crt_vsscanf),
        "__stdio_common_vfprintf" | "__stdio_common_vfprintf_s" | "__stdio_common_vfprintf_p" => {
            a!(ucrt_vfprintf)
        }
        "__stdio_common_vfwprintf" | "__stdio_common_vfwprintf_s" => a!(ucrt_vfwprintf),
        "__stdio_common_vsprintf" | "__stdio_common_vsprintf_p" => a!(ucrt_vsprintf),
        "__stdio_common_vsprintf_s" => a!(ucrt_vsprintf_s),
        "__stdio_common_vsnprintf_s" => a!(ucrt_vsnprintf_s),
        "__stdio_common_vswprintf" | "__stdio_common_vswprintf_s" => a!(ucrt_vswprintf),
        "__stdio_common_vsscanf" => a!(ucrt_vsscanf),
        "__stdio_common_vfscanf" => a!(ucrt_vfscanf),
        "puts" => a!(crt_puts),
        "fputs" => a!(crt_fputs),
        "fputc" | "putc" | "_fputc_nolock" | "_putc_nolock" => a!(crt_fputc),
        "putchar" | "_putchar_nolock" => a!(crt_putchar),
        "fputwc" | "putwc" => a!(crt_fputwc),
        "fputws" => a!(crt_fputws),
        "fwrite" | "_fwrite_nolock" => a!(crt_fwrite),
        "fread" | "_fread_nolock" => a!(crt_fread),
        "fgetc" | "getc" | "_fgetc_nolock" | "_getc_nolock" => a!(crt_fgetc),
        "getchar" => a!(crt_getchar),
        "fgetwc" | "getwc" => a!(crt_fgetwc),
        "ungetc" | "_ungetc_nolock" => a!(crt_ungetc),
        "ungetwc" => a!(crt_ungetwc),
        "fgets" => a!(crt_fgets),
        "fgetws" => a!(crt_fgetws),
        "gets" => a!(crt_gets),
        "fopen" => a!(crt_fopen),
        "_wfopen" => a!(crt_wfopen),
        "fopen_s" => a!(crt_fopen_s),
        "_fdopen" => a!(crt_fdopen),
        "freopen" => a!(crt_freopen),
        "fclose" | "_fclose_nolock" => a!(crt_fclose),
        "fflush" | "_fflush_nolock" => a!(crt_fflush),
        "_flushall" => a!(crt_zero),
        "feof" => a!(crt_feof),
        "ferror" => a!(crt_ferror),
        "clearerr" => a!(crt_clearerr),
        "fseek" | "_fseek_nolock" => a!(crt_fseek),
        "_fseeki64" | "_fseeki64_nolock" => a!(crt_fseeki64),
        "ftell" | "_ftell_nolock" => a!(crt_ftell),
        "_ftelli64" | "_ftelli64_nolock" => a!(crt_ftelli64),
        "rewind" => a!(crt_rewind),
        "fgetpos" => a!(crt_fgetpos),
        "fsetpos" => a!(crt_fsetpos),
        "setvbuf" => a!(crt_setvbuf),
        "setbuf" => a!(crt_setbuf),
        "_fileno" | "fileno" => a!(crt_fileno),
        "tmpfile" => a!(crt_tmpfile),
        "_flsbuf" => a!(crt_flsbuf),
        "_filbuf" => a!(crt_filbuf),
        "__iob_func" => a!(crt_iob_func),
        "__acrt_iob_func" => a!(crt_acrt_iob_func),
        "_lock_file2" => a!(crt_lock_file),
        "perror" => a!(crt_perror),
        "_getch" | "_getwch" => a!(crt_getch),
        "_getche" | "_getwche" => a!(crt_getche),
        "_kbhit" => a!(crt_kbhit),
        "_putch" | "_putwch" => a!(crt_putch),
        // low-level io
        "_open" | "open" => a!(crt_open),
        "_wopen" => a!(crt_wopen),
        "_close" | "close" => a!(crt_close),
        "_read" | "read" => a!(crt_read),
        "_write" | "write" => a!(crt_write),
        "_lseek" | "lseek" | "_tell" => a!(crt_lseek),
        "_lseeki64" | "_telli64" => a!(crt_lseeki64),
        "_isatty" | "isatty" => a!(crt_isatty),
        "_setmode" => a!(crt_setmode),
        "_get_osfhandle" => a!(crt_get_osfhandle),
        "_open_osfhandle" => a!(crt_open_osfhandle),
        "_dup" => a!(crt_dup),
        "_dup2" => a!(crt_dup2),
        "_commit" => a!(crt_zero),
        "_filelength" => a!(crt_filelength),
        "_filelengthi64" => a!(crt_filelengthi64),
        "_fstat64" | "_fstat64i32" | "_fstati64" | "_fstat" => a!(crt_fstat64),
        "_stat64" | "_stat64i32" | "_stati64" | "_stat" => a!(crt_stat64),
        "_wstat64" | "_wstat64i32" | "_wstati64" | "_wstat" => a!(crt_wstat64),
        "_access" | "access" | "_access_s" => a!(crt_access),
        "remove" | "_unlink" | "unlink" => a!(crt_unlink),
        "_wremove" | "_wunlink" => a!(crt_wunlink),
        "rename" => a!(crt_rename),
        "_mkdir" | "mkdir" => a!(crt_mkdir),
        "_rmdir" | "rmdir" => a!(crt_rmdir),
        "_chdir" | "chdir" => a!(crt_chdir),
        "_getcwd" | "getcwd" => a!(crt_getcwd),
        "_fullpath" => a!(crt_fullpath),
        "_getpid" | "getpid" => a!(crt_getpid),
        // environment & process
        "getenv" => a!(crt_getenv),
        "_wgetenv" => a!(crt_wgetenv),
        "_putenv" | "putenv" => a!(crt_putenv),
        "system" => a!(crt_system),
        "srand" => a!(crt_srand),
        "rand" => a!(crt_rand),
        "rand_s" => a!(crt_rand_s),
        "qsort" => a!(crt_qsort),
        "qsort_s" => a!(crt_qsort_s),
        "bsearch" => a!(crt_bsearch),
        "_beginthreadex" => a!(crt_beginthreadex),
        "_beginthread" => a!(crt_beginthread),
        "_endthreadex" | "_endthread" => a!(crt_endthreadex),
        // locale
        "localeconv" => a!(crt_localeconv),
        "setlocale" => a!(crt_setlocale),
        "_wsetlocale" => a!(crt_wsetlocale),
        "___lc_codepage_func" | "___lc_collate_cp_func" => a!(crt_lc_codepage),
        "___mb_cur_max_func" | "___mb_cur_max_l_func" => a!(crt_mb_cur_max),
        // time
        "time" | "_time64" => a!(crt_time64),
        "_time32" => a!(crt_time32),
        "clock" => a!(crt_clock),
        "difftime" | "_difftime64" => a!(crt_difftime),
        "localtime" | "_localtime64" => a!(crt_localtime64),
        "_localtime32" => a!(crt_localtime32),
        "gmtime" | "_gmtime64" => a!(crt_gmtime64),
        "_gmtime32" => a!(crt_gmtime32),
        "localtime_s" | "_localtime64_s" => a!(crt_localtime64_s),
        "gmtime_s" | "_gmtime64_s" => a!(crt_gmtime64_s),
        "mktime" | "_mktime64" => a!(crt_mktime64),
        "_mkgmtime" | "_mkgmtime64" => a!(crt_mkgmtime64),
        "strftime" | "_strftime_l" => a!(crt_strftime),
        "wcsftime" | "_wcsftime_l" => a!(crt_wcsftime),
        "asctime" => a!(crt_asctime),
        "ctime" | "_ctime64" => a!(crt_ctime64),
        // math
        "sqrt" => a!(m_sqrt),
        "sin" => a!(m_sin),
        "cos" => a!(m_cos),
        "tan" => a!(m_tan),
        "asin" => a!(m_asin),
        "acos" => a!(m_acos),
        "atan" => a!(m_atan),
        "atan2" => a!(m_atan2),
        "sinh" => a!(m_sinh),
        "cosh" => a!(m_cosh),
        "tanh" => a!(m_tanh),
        "exp" => a!(m_exp),
        "exp2" => a!(m_exp2),
        "expm1" => a!(m_expm1),
        "log" => a!(m_log),
        "log10" => a!(m_log10),
        "log2" => a!(m_log2),
        "log1p" => a!(m_log1p),
        "pow" => a!(m_pow),
        "floor" => a!(m_floor),
        "ceil" => a!(m_ceil),
        "fabs" => a!(m_fabs),
        "fmod" => a!(m_fmod),
        "round" => a!(m_round),
        "trunc" => a!(m_trunc),
        "cbrt" => a!(m_cbrt),
        "hypot" | "_hypot" => a!(m_hypot),
        "ldexp" => a!(m_ldexp),
        "frexp" => a!(m_frexp),
        "modf" => a!(m_modf),
        "_isnan" | "isnan" => a!(m_isnan),
        "_finite" | "isfinite" => a!(m_finite),
        "_copysign" | "copysign" => a!(m_copysign),
        "sqrtf" => a!(m_sqrtf),
        "sinf" => a!(m_sinf),
        "cosf" => a!(m_cosf),
        "powf" => a!(m_powf),
        "lround" => a!(m_lround),
        // setjmp
        "_setjmp" | "setjmp" | "_setjmpex" | "_setjmp3" => {
            peloader_crt_setjmp as *const () as usize
        }
        "longjmp" => peloader_crt_longjmp as *const () as usize,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strftime_basics() {
        let tm = Tm {
            sec: 5,
            min: 4,
            hour: 13,
            mday: 26,
            mon: 10,
            year: 126,
            wday: 4,
            yday: 329,
            isdst: 0,
        };
        assert_eq!(
            String::from_utf8(strftime_impl(b"%Y-%m-%d %H:%M:%S %a %b %p", &tm)).unwrap(),
            "2026-11-26 13:04:05 Thu Nov PM"
        );
    }

    #[test]
    fn time_round_trip() {
        let t = 1_764_165_845; // 2025-11-26 14:04:05 UTC
        let tm = tm_from_secs(t);
        assert_eq!(secs_from_tm(&tm), t);
        assert_eq!((tm.year, tm.mon, tm.mday), (125, 10, 26));
    }

    #[test]
    fn ms_rand_sequence() {
        crt_srand(1);
        assert_eq!([crt_rand(), crt_rand(), crt_rand()], [41, 18467, 6334]);
    }

    #[test]
    fn integer_parsing() {
        let mut end: *const u8 = core::ptr::null();
        let s = b"  0x1Fz\0";
        assert_eq!(crt_strtol(s.as_ptr(), &mut end, 0), 31);
        assert_eq!(unsafe { *end }, b'z');
        assert_eq!(crt_atoi(b"-42\0".as_ptr()), -42);
        assert_eq!(crt_strtod(b"3.25e2x\0".as_ptr(), &mut end), 325.0);
    }
}
