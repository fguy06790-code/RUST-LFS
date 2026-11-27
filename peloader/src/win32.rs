//! Which built-in implementation serves each Windows DLL, the optional X11 GUI plugin
//! (`libpeloader_gui.so`), and user32 functions that do not need a display.

use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::OnceLock;

use crate::winpath::{ansi_ptr_to_string, wide_ptr_to_string};
use crate::{advapi32, crt, kernel32, ntdll, shlwapi, stubs, sys, ws2_32};

static TRACE: AtomicBool = AtomicBool::new(false);
static HEADLESS: AtomicBool = AtomicBool::new(false);
static IMAGE_BASE: AtomicUsize = AtomicUsize::new(0);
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

pub fn trace_enabled() -> bool {
    TRACE.load(Ordering::Relaxed)
}

/// Who provides a DLL.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DllKind {
    /// kernel32 / kernelbase / api-ms-win-core-*: always built in (talks to the kernel)
    Kernel,
    /// ntdll: always built in
    Ntdll,
    /// C runtime: a real DLL if available, otherwise built in
    Crt,
    /// advapi32, bcrypt, shell32, ole32...: built in (the real ones need NT internals)
    Advapi,
    /// user32 / gdi32 / win32u: built in (X11 plugin + display-less helpers)
    Gui,
    /// ws2_32 / wsock32 / mswsock: built in on Linux sockets (the real ones drive AFD.sys)
    Net,
    /// shlwapi / version: built in (on Windows 10/11 they are thin layers over kernelbase)
    Shell,
    /// Everything else: only real DLLs
    None,
}

pub fn dll_kind(name: &str) -> DllKind {
    let lower = name.to_ascii_lowercase();
    let s = lower.strip_suffix(".dll").unwrap_or(&lower);
    if s == "ntdll" {
        return DllKind::Ntdll;
    }
    if s == "kernel32"
        || s == "kernelbase"
        || s.starts_with("api-ms-win-core-")
        || s.starts_with("api-ms-win-base-")
        || s.starts_with("api-ms-win-eventing-")
        || s.starts_with("api-ms-win-appmodel-")
        || s.starts_with("api-ms-win-power-")
        || s.starts_with("api-ms-win-downlevel-kernel32")
        || s.starts_with("ext-ms-win-kernel32")
        || s.starts_with("ext-ms-win-ntdsapi")
    {
        return DllKind::Kernel;
    }
    if s == "msvcrt"
        || s == "ucrtbase"
        || s.starts_with("api-ms-win-crt-")
        || (s.starts_with("msvcr") && s[5..].chars().all(|c| c.is_ascii_digit()))
    {
        return DllKind::Crt;
    }
    if matches!(
        s,
        "advapi32"
            | "sechost"
            | "bcrypt"
            | "bcryptprimitives"
            | "cryptbase"
            | "shell32"
            | "ole32"
            | "secur32"
            | "userenv"
    ) || s.starts_with("api-ms-win-security-")
        || s.starts_with("api-ms-win-downlevel-advapi32")
        || s.starts_with("ext-ms-win-advapi32")
    {
        return DllKind::Advapi;
    }
    if matches!(s, "user32" | "gdi32" | "win32u" | "gdi32full")
        || s.starts_with("api-ms-win-ntuser-")
        || s.starts_with("ext-ms-win-ntuser-")
        || s.starts_with("ext-ms-win-gdi-")
    {
        return DllKind::Gui;
    }
    if matches!(s, "ws2_32" | "wsock32" | "mswsock") || s.starts_with("api-ms-win-net-") {
        return DllKind::Net;
    }
    if matches!(s, "shlwapi" | "version") {
        return DllKind::Shell;
    }
    DllKind::None
}

/// True for DLLs peloader always implements itself (never loaded from disk by default).
pub fn always_builtin(kind: DllKind) -> bool {
    matches!(
        kind,
        DllKind::Kernel
            | DllKind::Ntdll
            | DllKind::Advapi
            | DllKind::Gui
            | DllKind::Net
            | DllKind::Shell
    )
}

/// Resolves an import by ordinal from a built-in DLL.
pub fn resolve_builtin_ordinal(dll: &str, ordinal: u16) -> Option<usize> {
    let lower = dll.to_ascii_lowercase();
    let stem = lower.strip_suffix(".dll").unwrap_or(&lower);
    match dll_kind(stem) {
        DllKind::Net => ws2_32::ordinal_name(ordinal).and_then(ws2_32::resolve),
        _ => None,
    }
}

/// Resolves `func` from a built-in DLL. `None`: not a built-in DLL at all.
pub fn resolve_builtin(dll: &str, func: &str) -> Option<Result<usize, String>> {
    let lower = dll.to_ascii_lowercase();
    let stem = lower.strip_suffix(".dll").unwrap_or(&lower);
    let found = match dll_kind(stem) {
        DllKind::Kernel => kernel32::resolve(func)
            .or_else(|| ntdll::resolve(func))
            .or_else(|| advapi32::resolve(func))
            .or_else(|| shlwapi::resolve(func)),
        DllKind::Net => ws2_32::resolve(func),
        DllKind::Shell => shlwapi::resolve(func).or_else(|| kernel32::resolve(func)),
        DllKind::Ntdll => ntdll::resolve(func),
        DllKind::Crt => crt::resolve(func),
        DllKind::Advapi => advapi32::resolve(func).or_else(|| kernel32::resolve(func)),
        DllKind::Gui => resolve_gui(stem, func),
        DllKind::None => return None,
    };
    Some(found.ok_or_else(|| format!("unimplemented {}.dll function: {}", stem, func)))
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
                candidates.push(
                    dir.join("libpeloader_gui.so")
                        .to_string_lossy()
                        .into_owned(),
                );
                candidates.push(
                    dir.join("../lib/peloader/libpeloader_gui.so")
                        .to_string_lossy()
                        .into_owned(),
                );
            }
        }
        candidates.push("/usr/lib/peloader/libpeloader_gui.so".to_string());
        candidates.push("/usr/local/lib/peloader/libpeloader_gui.so".to_string());
        for path in candidates {
            let Ok(cpath) = CString::new(path.as_str()) else {
                continue;
            };
            unsafe {
                let handle = sys::dlopen(cpath.as_ptr(), sys::RTLD_NOW | sys::RTLD_LOCAL);
                if handle.is_null() {
                    continue;
                }
                let sym = sys::dlsym(handle, c"peloader_gui_resolve".as_ptr());
                if sym.is_null() {
                    continue;
                }
                let resolve: GuiResolveFn = core::mem::transmute(sym);
                let trace_sym = sys::dlsym(handle, c"peloader_gui_set_trace".as_ptr());
                if !trace_sym.is_null() {
                    let set_gui_trace: GuiSetTraceFn = core::mem::transmute(trace_sym);
                    set_gui_trace(trace_enabled() as c_int);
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

fn resolve_gui(stem: &str, func: &str) -> Option<usize> {
    let plugin_dll = if stem.contains("gdi") {
        "gdi32"
    } else {
        "user32"
    };
    if !HEADLESS.load(Ordering::Relaxed) {
        if let Some(plugin) = load_gui_plugin() {
            let c_dll = CString::new(plugin_dll).ok()?;
            let c_func = CString::new(func).ok()?;
            let addr = (plugin.resolve)(c_dll.as_ptr(), c_func.as_ptr());
            if addr != 0 {
                return Some(addr);
            }
        }
    }
    user32_base(func)
}

// ---------------------------------------------------------------------------
// user32 functions that work without a display
// ---------------------------------------------------------------------------

fn message_box_text(caption: &str, body: &str) {
    println!("+--------------------------------------------------+");
    println!("| [MessageBox] {}", caption);
    println!("+--------------------------------------------------+");
    for line in body.lines() {
        println!("| {}", line);
    }
    println!("+--------------------------------------------------+");
}

extern "win64" fn message_box_a(
    _hwnd: usize,
    text: *const c_char,
    caption: *const c_char,
    _t: u32,
) -> i32 {
    message_box_text(&unsafe { ansi_ptr_to_string(caption) }, &unsafe {
        ansi_ptr_to_string(text)
    });
    1 // IDOK
}

extern "win64" fn message_box_w(
    _hwnd: usize,
    text: *const u16,
    caption: *const u16,
    _t: u32,
) -> i32 {
    message_box_text(&unsafe { wide_ptr_to_string(caption) }, &unsafe {
        wide_ptr_to_string(text)
    });
    1
}

extern "win64" fn message_box_ex_a(
    hwnd: usize,
    text: *const c_char,
    caption: *const c_char,
    t: u32,
    _lang: u16,
) -> i32 {
    message_box_a(hwnd, text, caption, t)
}

extern "win64" fn message_box_ex_w(
    hwnd: usize,
    text: *const u16,
    caption: *const u16,
    t: u32,
    _lang: u16,
) -> i32 {
    message_box_w(hwnd, text, caption, t)
}

extern "win64" fn char_upper_a(s: *mut u8) -> *mut u8 {
    let v = s as usize;
    if v >> 16 == 0 {
        return (v as u8).to_ascii_uppercase() as usize as *mut u8;
    }
    unsafe {
        let mut p = s;
        while *p != 0 {
            *p = (*p).to_ascii_uppercase();
            p = p.add(1);
        }
    }
    s
}

extern "win64" fn char_lower_a(s: *mut u8) -> *mut u8 {
    let v = s as usize;
    if v >> 16 == 0 {
        return (v as u8).to_ascii_lowercase() as usize as *mut u8;
    }
    unsafe {
        let mut p = s;
        while *p != 0 {
            *p = (*p).to_ascii_lowercase();
            p = p.add(1);
        }
    }
    s
}

fn map_w(c: u16, upper: bool) -> u16 {
    let ch = char::from_u32(c as u32).unwrap_or('?');
    let m: Vec<char> = if upper {
        ch.to_uppercase().collect()
    } else {
        ch.to_lowercase().collect()
    };
    if m.len() == 1 && (m[0] as u32) < 0x10000 {
        m[0] as u16
    } else {
        c
    }
}

extern "win64" fn char_upper_w(s: *mut u16) -> *mut u16 {
    let v = s as usize;
    if v >> 16 == 0 {
        return map_w(v as u16, true) as usize as *mut u16;
    }
    unsafe {
        let mut p = s;
        while *p != 0 {
            *p = map_w(*p, true);
            p = p.add(1);
        }
    }
    s
}

extern "win64" fn char_lower_w(s: *mut u16) -> *mut u16 {
    let v = s as usize;
    if v >> 16 == 0 {
        return map_w(v as u16, false) as usize as *mut u16;
    }
    unsafe {
        let mut p = s;
        while *p != 0 {
            *p = map_w(*p, false);
            p = p.add(1);
        }
    }
    s
}

extern "win64" fn char_upper_buff_a(s: *mut u8, n: u32) -> u32 {
    for i in 0..n as usize {
        unsafe { *s.add(i) = (*s.add(i)).to_ascii_uppercase() };
    }
    n
}

extern "win64" fn char_lower_buff_a(s: *mut u8, n: u32) -> u32 {
    for i in 0..n as usize {
        unsafe { *s.add(i) = (*s.add(i)).to_ascii_lowercase() };
    }
    n
}

extern "win64" fn char_next_a(p: *const u8) -> *const u8 {
    unsafe {
        if *p == 0 {
            p
        } else {
            p.add(1)
        }
    }
}

extern "win64" fn char_next_w(p: *const u16) -> *const u16 {
    unsafe {
        if *p == 0 {
            p
        } else {
            p.add(1)
        }
    }
}

extern "win64" fn char_prev_a(start: *const u8, p: *const u8) -> *const u8 {
    if p > start {
        unsafe { p.sub(1) }
    } else {
        start
    }
}

extern "win64" fn is_char_alpha(c: u32) -> i32 {
    char::from_u32(c & 0xFFFF).map_or(false, |ch| ch.is_alphabetic()) as i32
}

extern "win64" fn is_char_alnum(c: u32) -> i32 {
    char::from_u32(c & 0xFFFF).map_or(false, |ch| ch.is_alphanumeric()) as i32
}

extern "win64" fn is_char_upper(c: u32) -> i32 {
    char::from_u32(c & 0xFFFF).map_or(false, |ch| ch.is_uppercase()) as i32
}

extern "win64" fn is_char_lower(c: u32) -> i32 {
    char::from_u32(c & 0xFFFF).map_or(false, |ch| ch.is_lowercase()) as i32
}

extern "win64" fn wsprintf_a(args: *const u64) -> u64 {
    unsafe {
        let buf = *args as *mut u8;
        let mut va = crate::fmt::VaList::new(args.add(2));
        let out = crate::fmt::format_c(
            *args.add(1) as *const u8,
            &mut va,
            crate::fmt::Flavor::Msvcrt,
        );
        let n = out.len().min(1023);
        core::ptr::copy_nonoverlapping(out.as_ptr(), buf, n);
        *buf.add(n) = 0;
        n as u64
    }
}

extern "win64" fn wsprintf_w(args: *const u64) -> u64 {
    unsafe {
        let buf = *args as *mut u16;
        let mut va = crate::fmt::VaList::new(args.add(2));
        let out = crate::fmt::format_w(
            *args.add(1) as *const u16,
            &mut va,
            crate::fmt::Flavor::Msvcrt,
        );
        let w: Vec<u16> = String::from_utf8_lossy(&out)
            .encode_utf16()
            .take(1023)
            .collect();
        core::ptr::copy_nonoverlapping(w.as_ptr(), buf, w.len());
        *buf.add(w.len()) = 0;
        w.len() as u64
    }
}

extern "win64" fn wvsprintf_a(buf: *mut u8, fmt: *const u8, va: *const u64) -> i32 {
    let mut list = crate::fmt::VaList::new(va);
    let out = unsafe { crate::fmt::format_c(fmt, &mut list, crate::fmt::Flavor::Msvcrt) };
    let n = out.len().min(1023);
    unsafe {
        core::ptr::copy_nonoverlapping(out.as_ptr(), buf, n);
        *buf.add(n) = 0;
    }
    n as i32
}

extern "win64" fn get_system_metrics(index: i32) -> i32 {
    match index {
        0 => 1920,
        1 => 1080,
        80 => 1, // SM_CMONITORS
        _ => 0,
    }
}

extern "win64" fn load_string_a(module: usize, id: u32, buf: *mut c_char, max: i32) -> i32 {
    match crate::resources::load_string(module, id) {
        Some(s) if max > 0 => unsafe {
            let n = crate::winpath::copy_out_ansi(&s, buf, max as u32);
            n.min(max as u32 - 1) as i32
        },
        _ => 0,
    }
}

extern "win64" fn load_string_w(module: usize, id: u32, buf: *mut u16, max: i32) -> i32 {
    match crate::resources::load_string(module, id) {
        Some(s) if max > 0 => unsafe {
            let n = crate::winpath::copy_out_wide(&s, buf, max as u32);
            n.min(max as u32 - 1) as i32
        },
        _ => 0,
    }
}

extern "win64" fn ret_one() -> i32 {
    1
}

extern "win64" fn ret_zero() -> usize {
    0
}

extern "win64" fn ret_96() -> u32 {
    96
}

extern "win64" fn desktop_window() -> usize {
    0x0001_0010
}

// OEM <-> ANSI: peloader uses UTF-8 for both code pages, so these copy.
extern "win64" fn char_to_oem_a(src: *const c_char, dst: *mut c_char) -> i32 {
    if src.is_null() || dst.is_null() {
        return 0;
    }
    unsafe {
        if src as usize != dst as usize {
            let n = CStr::from_ptr(src).to_bytes_with_nul().len();
            core::ptr::copy(src, dst, n);
        }
    }
    1
}

extern "win64" fn char_to_oem_buff_a(src: *const c_char, dst: *mut c_char, len: u32) -> i32 {
    if src.is_null() || dst.is_null() {
        return 0;
    }
    unsafe { core::ptr::copy(src, dst, len as usize) };
    1
}

extern "win64" fn char_to_oem_w(src: *const u16, dst: *mut c_char) -> i32 {
    if src.is_null() || dst.is_null() {
        return 0;
    }
    let s = unsafe { wide_ptr_to_string(src) };
    unsafe {
        core::ptr::copy_nonoverlapping(s.as_ptr() as *const c_char, dst, s.len());
        *dst.add(s.len()) = 0;
    }
    1
}

extern "win64" fn oem_to_char_w(src: *const c_char, dst: *mut u16) -> i32 {
    if src.is_null() || dst.is_null() {
        return 0;
    }
    let s = unsafe { ansi_ptr_to_string(src) };
    let w: Vec<u16> = s.encode_utf16().chain([0]).collect();
    unsafe { core::ptr::copy_nonoverlapping(w.as_ptr(), dst, w.len()) };
    1
}

macro_rules! a {
    ($f:expr) => {
        $f as *const () as usize
    };
}

fn user32_base(func: &str) -> Option<usize> {
    Some(match func {
        "MessageBoxA" => a!(message_box_a),
        "MessageBoxW" => a!(message_box_w),
        "MessageBoxExA" => a!(message_box_ex_a),
        "MessageBoxExW" => a!(message_box_ex_w),
        "CharUpperA" => a!(char_upper_a),
        "CharLowerA" => a!(char_lower_a),
        "CharUpperW" => a!(char_upper_w),
        "CharLowerW" => a!(char_lower_w),
        "CharUpperBuffA" => a!(char_upper_buff_a),
        "CharLowerBuffA" => a!(char_lower_buff_a),
        "CharNextA" => a!(char_next_a),
        "CharNextW" => a!(char_next_w),
        "CharPrevA" => a!(char_prev_a),
        "IsCharAlphaA" | "IsCharAlphaW" => a!(is_char_alpha),
        "IsCharAlphaNumericA" | "IsCharAlphaNumericW" => a!(is_char_alnum),
        "IsCharUpperA" | "IsCharUpperW" => a!(is_char_upper),
        "IsCharLowerA" | "IsCharLowerW" => a!(is_char_lower),
        "wsprintfA" => stubs::make_va_thunk(a!(wsprintf_a)),
        "wsprintfW" => stubs::make_va_thunk(a!(wsprintf_w)),
        "wvsprintfA" => a!(wvsprintf_a),
        "GetSystemMetrics" | "GetSystemMetricsForDpi" => a!(get_system_metrics),
        "LoadStringA" => a!(load_string_a),
        "LoadStringW" => a!(load_string_w),
        "MessageBeep"
        | "SetProcessDPIAware"
        | "SetProcessDpiAwarenessContext"
        | "SetThreadDpiAwarenessContext" => a!(ret_one),
        "GetForegroundWindow"
        | "GetActiveWindow"
        | "GetFocus"
        | "GetKeyState"
        | "GetAsyncKeyState"
        | "IsWindow"
        | "FindWindowA"
        | "FindWindowW"
        | "GetWindowThreadProcessId"
        | "GetClipboardData"
        | "OpenClipboard" => a!(ret_zero),
        "GetDesktopWindow" | "GetShellWindow" => a!(desktop_window),
        "GetDpiForSystem" | "GetDpiForWindow" => a!(ret_96),
        "CharToOemA" | "OemToCharA" | "AnsiToOem" | "OemToAnsi" => a!(char_to_oem_a),
        "CharToOemBuffA" | "OemToCharBuffA" => a!(char_to_oem_buff_a),
        "CharToOemW" => a!(char_to_oem_w),
        "OemToCharW" => a!(oem_to_char_w),
        _ => return None,
    })
}

/// Headless fallback kept for callers that ask for it by name.
#[allow(dead_code)]
pub fn headless_message_box(text: *const c_char, caption: *const c_char) {
    let body = unsafe { CStr::from_ptr(text) }
        .to_string_lossy()
        .into_owned();
    let title = unsafe { CStr::from_ptr(caption) }
        .to_string_lossy()
        .into_owned();
    message_box_text(&title, &body);
}
