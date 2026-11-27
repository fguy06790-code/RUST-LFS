//! PE module loader.
//!
//! Maps the executable and DLLs into memory, applies base relocations, resolves
//! imports, sets up TLS, registers modules in PEB->Ldr, runs TLS callbacks and
//! DllMain, and answers the address / unwind-table queries exception handling needs.
//!
//! Where a DLL comes from:
//! * Kernel-facing DLLs (ntdll, kernel32, kernelbase, api-ms-win-core-*, user32, gdi32,
//!   advapi32, shell32, ...) are always peloader's built-in implementations, because the
//!   real ones make Windows system calls that Linux does not have.
//! * Every other DLL is loaded from disk if found, in Windows search order: the
//!   program's directory, `--dll-dir`, `$PELOADER_DLL_PATH`, `C:\windows\system32`
//!   (user-imported Windows DLLs), then LiberNT's DLLs in /usr/lib/peloader/sys32.
//! * The C runtime (msvcrt / ucrtbase / api-ms-win-crt-*) falls back to peloader's
//!   built-in implementation when no DLL is found (or with `--builtin msvcrt`).

use std::collections::{HashMap, HashSet};
use std::fs;
use std::os::raw::{c_int, c_void};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use crate::pe::{
    PeFile, IMAGE_DIRECTORY_ENTRY_BASERELOC, IMAGE_DIRECTORY_ENTRY_EXCEPTION,
    IMAGE_DIRECTORY_ENTRY_EXPORT, IMAGE_DIRECTORY_ENTRY_IMPORT, IMAGE_DIRECTORY_ENTRY_TLS,
    IMAGE_REL_BASED_ABSOLUTE, IMAGE_REL_BASED_DIR64, IMAGE_REL_BASED_HIGHLOW,
    IMAGE_SCN_MEM_EXECUTE, IMAGE_SCN_MEM_READ, IMAGE_SCN_MEM_WRITE,
};
use crate::win32::{self, DllKind};
use crate::{kernel32, nt, stubs, sys, winpath};

const PAGE_SIZE: usize = 4096;
const DLL_PROCESS_DETACH: u32 = 0;
const DLL_PROCESS_ATTACH: u32 = 1;
const DLL_THREAD_ATTACH: u32 = 2;
const DLL_THREAD_DETACH: u32 = 3;

static DLL_DIRS: OnceLock<Mutex<Vec<PathBuf>>> = OnceLock::new();
static PREFER_NATIVE: Mutex<Option<HashSet<String>>> = Mutex::new(None);
static FORCE_BUILTIN: Mutex<Option<HashSet<String>>> = Mutex::new(None);
static MODULES: OnceLock<Mutex<Registry>> = OnceLock::new();
static MAIN_EXE: Mutex<Option<(PathBuf, String)>> = Mutex::new(None);
static TRACE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[derive(Default)]
struct Registry {
    by_name: HashMap<String, Module>,
    order: Vec<String>,
}

#[derive(Clone)]
struct Module {
    base: usize,
    size: usize,
    entry: usize,
    is_dll: bool,
    builtin: Option<String>,
    path_win: String,
    exports_by_name: HashMap<String, ExportTarget>,
    exports_by_ordinal: HashMap<u16, ExportTarget>,
    pdata: (u32, u32),
    tls_callbacks: Vec<usize>,
    attached: bool,
}

#[derive(Clone)]
enum ExportTarget {
    Address(usize),
    Forwarder(String, String),
}

/// A DLL's exports, by name and by ordinal.
type ExportTables = (HashMap<String, ExportTarget>, HashMap<u16, ExportTarget>);

fn trace_on() -> bool {
    TRACE.load(std::sync::atomic::Ordering::Relaxed)
}

fn align_up(val: usize, align: usize) -> usize {
    (val + align - 1) & !(align - 1)
}

/// Canonical registry key for a DLL name: lower case file name with ".dll".
/// API sets map to the DLL that implements them.
pub fn normalize_dll_key(name: &str) -> String {
    let lower = name.to_ascii_lowercase();
    let base = lower
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(&lower)
        .to_string();
    let stem = base.strip_suffix(".dll").unwrap_or(&base).to_string();
    if stem.starts_with("api-ms-win-crt-") {
        return "ucrtbase.dll".into();
    }
    if win32::dll_kind(&stem) == DllKind::Kernel && stem != "kernel32" {
        return "kernelbase.dll".into();
    }
    if base.contains('.') && !base.ends_with(".dll") {
        return base;
    }
    format!("{}.dll", stem)
}

fn dll_dirs() -> &'static Mutex<Vec<PathBuf>> {
    DLL_DIRS.get_or_init(|| {
        let mut dirs = Vec::new();
        if let Ok(env_paths) = std::env::var("PELOADER_DLL_PATH") {
            dirs.extend(
                env_paths
                    .split(':')
                    .filter(|p| !p.is_empty())
                    .map(PathBuf::from),
            );
        }
        dirs.push(winpath::system32_dir());
        dirs.push(PathBuf::from("/usr/lib/peloader/sys32"));
        dirs.push(PathBuf::from("/usr/local/lib/peloader/sys32"));
        Mutex::new(dirs)
    })
}

fn modules() -> &'static Mutex<Registry> {
    MODULES.get_or_init(|| Mutex::new(Registry::default()))
}

pub fn set_trace(on: bool) {
    TRACE.store(on, std::sync::atomic::Ordering::Relaxed);
}

pub fn add_dll_search_dir(dir: PathBuf) {
    if let Ok(mut list) = dll_dirs().lock() {
        list.insert(0, dir);
    }
}

pub fn add_prefer_native(dll_name: &str) {
    PREFER_NATIVE
        .lock()
        .unwrap()
        .get_or_insert_with(HashSet::new)
        .insert(normalize_dll_key(dll_name));
}

pub fn add_force_builtin(dll_name: &str) {
    FORCE_BUILTIN
        .lock()
        .unwrap()
        .get_or_insert_with(HashSet::new)
        .insert(normalize_dll_key(dll_name));
}

fn in_set(set: &Mutex<Option<HashSet<String>>>, key: &str) -> bool {
    set.lock()
        .unwrap()
        .as_ref()
        .is_some_and(|s| s.contains(key))
}

pub fn find_dll_on_disk(dll_name: &str) -> Option<PathBuf> {
    let direct = Path::new(dll_name);
    if (dll_name.contains('/') || dll_name.contains('\\')) && direct.is_file() {
        return Some(direct.to_path_buf());
    }
    if dll_name.contains(':') || dll_name.contains('\\') {
        let p = winpath::win_to_unix(dll_name);
        if p.is_file() {
            return Some(p);
        }
    }
    let key = dll_name.to_ascii_lowercase();
    let key = key.rsplit(['/', '\\']).next().unwrap_or(&key).to_string();
    let file = if key.contains('.') {
        key
    } else {
        format!("{}.dll", key)
    };
    let dirs = dll_dirs().lock().ok()?.clone();
    for dir in dirs {
        let exact = dir.join(&file);
        if exact.is_file() {
            return Some(exact);
        }
        if let Ok(rd) = fs::read_dir(&dir) {
            for entry in rd.flatten() {
                if entry.file_name().to_string_lossy().to_ascii_lowercase() == file
                    && entry.path().is_file()
                {
                    return Some(entry.path());
                }
            }
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Queries used by kernel32 / seh
// ---------------------------------------------------------------------------

pub fn main_exe_dir() -> Option<PathBuf> {
    MAIN_EXE
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|(p, _)| p.parent().map(|d| d.to_path_buf()))
}

pub fn main_exe_win_path() -> Option<String> {
    MAIN_EXE.lock().unwrap().as_ref().map(|(_, w)| w.clone())
}

pub fn find_loaded_module_base(dll_name: &str) -> Option<usize> {
    let key = normalize_dll_key(dll_name);
    modules().lock().ok()?.by_name.get(&key).map(|m| m.base)
}

pub fn module_base_for_address(addr: usize) -> Option<usize> {
    let reg = modules().lock().ok()?;
    reg.by_name
        .values()
        .find(|m| addr >= m.base && addr < m.base + m.size)
        .map(|m| m.base)
}

pub fn describe_address(addr: usize) -> Option<(String, usize)> {
    let reg = modules().lock().ok()?;
    reg.by_name
        .iter()
        .find(|(_, m)| addr >= m.base && addr < m.base + m.size)
        .map(|(n, m)| (n.clone(), addr - m.base))
}

/// (image base, .pdata RVA, .pdata size) for the module containing `pc`.
pub fn exception_directory(pc: usize) -> Option<(usize, u32, u32)> {
    let reg = modules().lock().ok()?;
    let m = reg
        .by_name
        .values()
        .find(|m| pc >= m.base && pc < m.base + m.size)?;
    if m.pdata.1 == 0 {
        return None;
    }
    Some((m.base, m.pdata.0, m.pdata.1))
}

pub fn module_file_name(module: usize) -> Option<String> {
    let reg = modules().lock().ok()?;
    if module == 0 {
        let (_, w) = MAIN_EXE.lock().unwrap().clone()?;
        return Some(w);
    }
    reg.by_name
        .values()
        .find(|m| m.base == module)
        .map(|m| m.path_win.clone())
}

pub fn get_module_handle(name: Option<&str>) -> usize {
    match name {
        None => nt_image_base(),
        Some(n) => {
            let key = normalize_dll_key(n);
            if let Some(b) = find_loaded_module_base(&key) {
                return b;
            }
            // Built-in DLLs are "already loaded" in every process.
            if win32::dll_kind(key.trim_end_matches(".dll")) != DllKind::None
                && win32::dll_kind(key.trim_end_matches(".dll")) != DllKind::Crt
            {
                return load_library(&key).unwrap_or(0);
            }
            0
        }
    }
}

fn nt_image_base() -> usize {
    let reg = modules().lock().unwrap();
    let main = MAIN_EXE.lock().unwrap();
    main.as_ref()
        .and_then(|(p, _)| {
            let key = p.file_name()?.to_string_lossy().to_ascii_lowercase();
            reg.by_name.get(&key).map(|m| m.base)
        })
        .unwrap_or(0)
}

pub fn load_library(name: &str) -> Result<usize, String> {
    load_dll_by_name(name, trace_on())
}

pub fn get_proc_address(module: usize, name: &str) -> Option<usize> {
    let (builtin, target) = {
        let reg = modules().lock().ok()?;
        let m = reg.by_name.values().find(|m| m.base == module)?;
        (m.builtin.clone(), m.exports_by_name.get(name).cloned())
    };
    if let Some(stem) = builtin {
        return win32::resolve_builtin(&stem, name).and_then(|r| r.ok());
    }
    resolve_export_target(target?).ok()
}

pub fn get_proc_address_ordinal(module: usize, ordinal: u16) -> Option<usize> {
    let (builtin, target) = {
        let reg = modules().lock().ok()?;
        let m = reg.by_name.values().find(|m| m.base == module)?;
        (
            m.builtin.clone(),
            m.exports_by_ordinal.get(&ordinal).cloned(),
        )
    };
    if let Some(stem) = builtin {
        return win32::resolve_builtin_ordinal(&stem, ordinal);
    }
    resolve_export_target(target?).ok()
}

fn resolve_export_target(target: ExportTarget) -> Result<usize, String> {
    match target {
        ExportTarget::Address(addr) => Ok(addr),
        ExportTarget::Forwarder(dll, func) => {
            if let Some(ord) = func.strip_prefix('#') {
                let base = load_dll_by_name(&dll, trace_on())?;
                return get_proc_address_ordinal(base, ord.parse().unwrap_or(0))
                    .ok_or_else(|| format!("{}!{}", dll, func));
            }
            resolve_symbol(&dll, &func, trace_on()).map(|(a, _)| a)
        }
    }
}

// ---------------------------------------------------------------------------
// Loading
// ---------------------------------------------------------------------------

/// A minimal in-memory PE header for a built-in DLL, so GetModuleHandle returns a
/// real image base whose headers parse.
fn make_builtin_module(key: &str) -> usize {
    let size = 0x2000;
    let base = unsafe {
        sys::mmap(
            core::ptr::null_mut(),
            size,
            sys::PROT_READ | sys::PROT_WRITE,
            sys::MAP_PRIVATE | sys::MAP_ANONYMOUS,
            -1,
            0,
        )
    } as usize;
    let w = |off: usize, bytes: &[u8]| unsafe {
        core::ptr::copy_nonoverlapping(bytes.as_ptr(), (base + off) as *mut u8, bytes.len());
    };
    w(0, b"MZ");
    w(0x3C, &0x40u32.to_le_bytes());
    w(0x40, b"PE\0\0");
    w(0x44, &0x8664u16.to_le_bytes());
    w(0x54, &0xF0u16.to_le_bytes());
    w(0x56, &0x2022u16.to_le_bytes());
    w(0x58, &0x020Bu16.to_le_bytes());
    w(0x58 + 56, &(size as u32).to_le_bytes());
    w(0x58 + 60, &0x400u32.to_le_bytes());
    w(0x58 + 68, &3u16.to_le_bytes());
    w(0x58 + 108, &16u32.to_le_bytes());
    unsafe {
        sys::mprotect(base as *mut c_void, size, sys::PROT_READ);
    }
    let stem = key.trim_end_matches(".dll").to_string();
    let path_win = format!("C:\\windows\\system32\\{}", key);
    let mut reg = modules().lock().unwrap();
    reg.by_name.insert(
        key.to_string(),
        Module {
            base,
            size,
            entry: 0,
            is_dll: true,
            builtin: Some(stem),
            path_win: path_win.clone(),
            exports_by_name: HashMap::new(),
            exports_by_ordinal: HashMap::new(),
            pdata: (0, 0),
            tls_callbacks: Vec::new(),
            attached: true,
        },
    );
    reg.order.push(key.to_string());
    drop(reg);
    nt::register_module(base, size, 0, &path_win);
    base
}

pub fn load_dll_by_name(dll_name: &str, trace: bool) -> Result<usize, String> {
    let key = normalize_dll_key(dll_name);
    if let Some(base) = find_loaded_module_base(&key) {
        return Ok(base);
    }
    let stem = key.trim_end_matches(".dll").to_string();
    let kind = win32::dll_kind(&stem);
    let prefer_native = in_set(&PREFER_NATIVE, &key);
    let force_builtin = in_set(&FORCE_BUILTIN, &key);

    let kernel_facing = win32::always_builtin(kind);
    if (kernel_facing && !prefer_native) || (kind == DllKind::Crt && force_builtin) {
        if trace {
            eprintln!("[peloader] {} -> built-in", key);
        }
        return Ok(make_builtin_module(&key));
    }

    match find_dll_on_disk(dll_name).or_else(|| find_dll_on_disk(&key)) {
        Some(path) => load_native_dll(&key, &path, trace),
        None if kind != DllKind::None => {
            if trace {
                eprintln!("[peloader] {} -> built-in (no native DLL found)", key);
            }
            Ok(make_builtin_module(&key))
        }
        None if std::env::var_os("PELOADER_STRICT").is_some() => Err(format!(
            "DLL '{}' not found (searched the program's folder, --dll-dir, $PELOADER_DLL_PATH, {}, /usr/lib/peloader/sys32)",
            dll_name,
            winpath::system32_dir().display()
        )),
        None => {
            // Many programs import DLLs they rarely use (printing, help, telemetry). Like a
            // missing optional feature on Windows, the program still starts; calls into the
            // missing DLL fail (return 0) instead of the whole program refusing to load.
            eprintln!(
                "peloader: warning: DLL '{}' not found; its functions fail if the program calls them \
                 (copy it next to the program, or run: seal-store windows import)",
                dll_name
            );
            Ok(make_builtin_module(&key))
        }
    }
}

fn load_native_dll(key: &str, path: &Path, trace: bool) -> Result<usize, String> {
    if trace {
        eprintln!(
            "[peloader] loading native DLL '{}' from {}",
            key,
            path.display()
        );
    }
    let raw =
        fs::read(path).map_err(|e| format!("failed reading DLL '{}': {}", path.display(), e))?;
    let pe = PeFile::parse(&raw)
        .map_err(|e| format!("invalid PE32+ DLL '{}': {}", path.display(), e))?;
    let image = LoadedImage::map_and_relocate(&pe, &raw, trace)?;
    let (exports_by_name, exports_by_ordinal) = image.parse_exports(&pe, trace)?;
    let base = image.base as usize;
    let entry = if pe.address_of_entry_point != 0 {
        base + pe.address_of_entry_point as usize
    } else {
        0
    };
    let path_win = winpath::unix_to_win(path);
    let pdata = pe
        .data_dir(IMAGE_DIRECTORY_ENTRY_EXCEPTION)
        .map(|d| (d.virtual_address, d.size))
        .unwrap_or((0, 0));

    // Register before resolving imports so circular DLL dependencies terminate.
    {
        let mut reg = modules().lock().unwrap();
        reg.by_name.insert(
            key.to_string(),
            Module {
                base,
                size: image.size,
                entry,
                is_dll: pe.is_dll(),
                builtin: None,
                path_win: path_win.clone(),
                exports_by_name,
                exports_by_ordinal,
                pdata,
                tls_callbacks: Vec::new(),
                attached: false,
            },
        );
        reg.order.push(key.to_string());
    }

    if let Err(e) = image
        .resolve_imports(&pe, trace)
        .and_then(|_| image.apply_protections(&pe))
    {
        // `image` is unmapped when it drops here, so forget the module everywhere.
        let mut reg = modules().lock().unwrap();
        reg.by_name.remove(key);
        reg.order.retain(|k| k != key);
        return Err(e);
    }
    // Only now in PEB->Ldr: the loader lists have no removal, and a failed load is unmapped.
    nt::register_module(base, image.size, entry, &path_win);
    let callbacks = image.setup_tls(&pe);
    if let Some(m) = modules().lock().unwrap().by_name.get_mut(key) {
        m.tls_callbacks = callbacks.clone();
    }
    // The mapping lives for the whole process (IAT / GetProcAddress pointers).
    core::mem::forget(image);

    run_tls_callbacks(&callbacks, base, DLL_PROCESS_ATTACH);
    if pe.is_dll() && entry != 0 {
        if trace {
            eprintln!(
                "[peloader] DllMain({}) at 0x{:016x} (DLL_PROCESS_ATTACH)",
                key, entry
            );
        }
        let dll_main: extern "win64" fn(usize, u32, usize) -> i32 =
            unsafe { core::mem::transmute(entry) };
        if dll_main(base, DLL_PROCESS_ATTACH, 0) == 0 {
            // A DLL whose start-up needs something peloader lacks (for example imm32, which asks
            // user32 for its input-method table) would stop the whole program. Keep going: most
            // programs never use that part of the DLL.
            if std::env::var_os("PELOADER_STRICT").is_some() {
                return Err(format!("DllMain for '{}' returned FALSE", key));
            }
            eprintln!(
                "peloader: warning: DLL '{}' did not start up completely; continuing",
                key
            );
        }
    }
    if let Some(m) = modules().lock().unwrap().by_name.get_mut(key) {
        m.attached = true;
    }
    Ok(base)
}

fn run_tls_callbacks(callbacks: &[usize], base: usize, reason: u32) {
    for cb in callbacks {
        let f: extern "win64" fn(usize, u32, usize) = unsafe { core::mem::transmute(*cb) };
        f(base, reason, 0);
    }
}

/// DLL_PROCESS_DETACH for native DLLs, newest first (called from ExitProcess).
pub fn detach_all_dlls() {
    static DONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if DONE.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    let list: Vec<Module> = {
        let reg = modules().lock().unwrap();
        reg.order
            .iter()
            .rev()
            .filter_map(|k| reg.by_name.get(k).cloned())
            .collect()
    };
    for m in list {
        if m.builtin.is_none() && m.is_dll && m.attached && m.entry != 0 {
            let dll_main: extern "win64" fn(usize, u32, usize) -> i32 =
                unsafe { core::mem::transmute(m.entry) };
            dll_main(m.base, DLL_PROCESS_DETACH, 1);
        }
    }
}

/// DLL_THREAD_ATTACH / DETACH notifications for a thread created by CreateThread.
pub fn notify_thread(attach: bool) {
    let list: Vec<Module> = {
        let reg = modules().lock().unwrap();
        reg.order
            .iter()
            .filter_map(|k| reg.by_name.get(k).cloned())
            .collect()
    };
    let reason = if attach {
        DLL_THREAD_ATTACH
    } else {
        DLL_THREAD_DETACH
    };
    for m in list {
        if m.builtin.is_some() || !m.attached {
            continue;
        }
        run_tls_callbacks(&m.tls_callbacks, m.base, reason);
        if m.is_dll && m.entry != 0 {
            let dll_main: extern "win64" fn(usize, u32, usize) -> i32 =
                unsafe { core::mem::transmute(m.entry) };
            dll_main(m.base, reason, 0);
        }
    }
}

/// Resolves `dll!func` for an import. Returns (address, implemented). Functions that
/// do not exist become thunks that report the missing function only if called.
fn resolve_symbol(dll_name: &str, func_name: &str, trace: bool) -> Result<(usize, bool), String> {
    let base = load_dll_by_name(dll_name, trace)?;
    let (builtin, target) = {
        let reg = modules().lock().unwrap();
        let m = reg
            .by_name
            .values()
            .find(|m| m.base == base)
            .ok_or("module vanished")?;
        (m.builtin.clone(), m.exports_by_name.get(func_name).cloned())
    };
    if let Some(stem) = builtin {
        return match win32::resolve_builtin(&stem, func_name) {
            Some(Ok(addr)) => Ok((addr, true)),
            _ => Ok((stubs::make_stub(&format!("{}.dll", stem), func_name), false)),
        };
    }
    match target {
        Some(t) => resolve_export_target(t).map(|a| (a, true)),
        None => Ok((stubs::make_stub(dll_name, func_name), false)),
    }
}

/// ResolveDelayLoadedAPI (kernelbase): the back end of the delay-load helper that
/// MSVC links into programs built with /DELAYLOAD. Loads the DLL on first use, resolves
/// the import behind `thunk` and patches the delay IAT slot.
pub extern "win64" fn resolve_delay_loaded_api(
    base: usize,
    desc: *const u32,
    _dll_hook: usize,
    _system_hook: usize,
    thunk: *mut usize,
    _flags: u32,
) -> usize {
    if desc.is_null() || thunk.is_null() {
        return 0;
    }
    unsafe {
        let rd = |i: usize| core::ptr::read_unaligned(desc.add(i)) as usize;
        let rva_based = rd(0) & 1 != 0;
        let addr = |v: usize| if rva_based { base + v } else { v };
        let dll = std::ffi::CStr::from_ptr(addr(rd(1)) as *const std::os::raw::c_char)
            .to_string_lossy()
            .into_owned();
        let handle_slot = addr(rd(2)) as *mut usize;
        let iat = addr(rd(3));
        let int = addr(rd(4));
        let index = (thunk as usize - iat) / 8;
        let entry = core::ptr::read_unaligned((int + index * 8) as *const u64);
        let trace = trace_on();
        if !handle_slot.is_null() && *handle_slot == 0 {
            *handle_slot = load_dll_by_name(&dll, trace).unwrap_or(0);
        }
        let target = if entry & (1u64 << 63) != 0 {
            let ord = (entry & 0xFFFF) as u16;
            resolve_ordinal(&dll, ord, trace)
                .unwrap_or_else(|_| stubs::make_stub(&dll, &format!("#{}", ord)))
        } else {
            let name_ptr = addr(entry as usize) + 2; // skip the hint
            let name = std::ffi::CStr::from_ptr(name_ptr as *const std::os::raw::c_char)
                .to_string_lossy()
                .into_owned();
            if trace {
                eprintln!("[peloader] delay-load {}!{}", dll, name);
            }
            resolve_symbol(&dll, &name, trace)
                .map(|(a, _)| a)
                .unwrap_or_else(|_| stubs::make_stub(&dll, &name))
        };
        core::ptr::write_unaligned(thunk, target);
        target
    }
}

fn resolve_ordinal(dll_name: &str, ordinal: u16, trace: bool) -> Result<usize, String> {
    let base = load_dll_by_name(dll_name, trace)?;
    Ok(get_proc_address_ordinal(base, ordinal)
        .unwrap_or_else(|| stubs::make_stub(dll_name, &format!("#{}", ordinal))))
}

pub struct LoadedImage {
    pub base: *mut u8,
    pub size: usize,
    entry_rva: u32,
}

impl Drop for LoadedImage {
    fn drop(&mut self) {
        if !self.base.is_null() && self.size > 0 {
            unsafe {
                sys::munmap(self.base as *mut c_void, self.size);
            }
        }
    }
}

impl LoadedImage {
    /// Loads the main executable: maps it, builds the process environment (PEB/TEB),
    /// resolves imports (initializing DLLs), and runs the executable's TLS callbacks.
    pub fn load_main(
        pe: &PeFile,
        raw: &[u8],
        exe_path: &Path,
        trace: bool,
    ) -> Result<Self, String> {
        set_trace(trace);
        let image = Self::map_and_relocate(pe, raw, trace)?;
        let base = image.base as usize;
        let exe_win = winpath::unix_to_win(exe_path);
        *MAIN_EXE.lock().unwrap() = Some((exe_path.to_path_buf(), exe_win.clone()));

        let cmd = kernel32::command_line();
        nt::init_process(&nt::ProcessInfo {
            image_base: base,
            image_path: &exe_win,
            command_line: &cmd,
            current_dir: &format!("{}\\", winpath::current_dir_win().trim_end_matches('\\')),
            environment_block: kernel32::environment_block_ptr(),
            std_handles: [
                crate::handles::std_handle(0),
                crate::handles::std_handle(1),
                crate::handles::std_handle(2),
            ],
            subsystem: pe.subsystem,
        });
        let callbacks_preview = image.tls_template(pe);
        if let Some(t) = callbacks_preview {
            nt::register_tls(t);
        }
        nt::init_thread();

        let key = exe_path
            .file_name()
            .map(|n| n.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_else(|| "main.exe".into());
        let pdata = pe
            .data_dir(IMAGE_DIRECTORY_ENTRY_EXCEPTION)
            .map(|d| (d.virtual_address, d.size))
            .unwrap_or((0, 0));
        let (exports_by_name, exports_by_ordinal) = image.parse_exports(pe, trace)?;
        {
            let mut reg = modules().lock().unwrap();
            reg.by_name.insert(
                key.clone(),
                Module {
                    base,
                    size: image.size,
                    entry: base + pe.address_of_entry_point as usize,
                    is_dll: false,
                    builtin: None,
                    path_win: exe_win.clone(),
                    exports_by_name,
                    exports_by_ordinal,
                    pdata,
                    tls_callbacks: Vec::new(),
                    attached: true,
                },
            );
            reg.order.push(key.clone());
        }
        nt::register_module(
            base,
            image.size,
            base + pe.address_of_entry_point as usize,
            &exe_win,
        );

        image.resolve_imports(pe, trace)?;
        image.apply_protections(pe)?;
        let callbacks = image.tls_callbacks(pe);
        if let Some(m) = modules().lock().unwrap().by_name.get_mut(&key) {
            m.tls_callbacks = callbacks.clone();
        }
        if trace && !callbacks.is_empty() {
            eprintln!("[peloader] running {} TLS callback(s)", callbacks.len());
        }
        run_tls_callbacks(&callbacks, base, DLL_PROCESS_ATTACH);
        Ok(image)
    }

    fn map_and_relocate(pe: &PeFile, raw: &[u8], trace: bool) -> Result<Self, String> {
        if pe.size_of_image == 0 {
            return Err("PE image has SizeOfImage == 0".into());
        }
        let image_size = align_up(pe.size_of_image as usize, PAGE_SIZE);
        let mut mapped = unsafe {
            sys::mmap(
                pe.image_base as *mut c_void,
                image_size,
                sys::PROT_READ | sys::PROT_WRITE,
                sys::MAP_PRIVATE | sys::MAP_ANONYMOUS | sys::MAP_FIXED_NOREPLACE,
                -1,
                0,
            )
        };
        if mapped == sys::map_failed() {
            mapped = unsafe {
                sys::mmap(
                    core::ptr::null_mut(),
                    image_size,
                    sys::PROT_READ | sys::PROT_WRITE,
                    sys::MAP_PRIVATE | sys::MAP_ANONYMOUS,
                    -1,
                    0,
                )
            };
        }
        if mapped == sys::map_failed() {
            return Err("mmap failed while allocating PE image memory".into());
        }

        let image = LoadedImage {
            base: mapped as *mut u8,
            size: image_size,
            entry_rva: pe.address_of_entry_point,
        };
        if trace {
            eprintln!(
                "[peloader] mapped {} bytes at 0x{:016x} (preferred 0x{:016x})",
                image.size, image.base as usize, pe.image_base
            );
        }
        if image.base as u64 != pe.image_base && pe.characteristics & 0x0001 != 0 {
            return Err("image cannot be relocated (IMAGE_FILE_RELOCS_STRIPPED) and its preferred address is taken".into());
        }

        let hdr_len = (pe.size_of_headers as usize).min(raw.len()).min(image.size);
        unsafe {
            core::ptr::copy_nonoverlapping(raw.as_ptr(), image.base, hdr_len);
        }

        for sec in &pe.sections {
            let va = sec.virtual_address as usize;
            let raw_off = sec.pointer_to_raw_data as usize;
            let raw_size = sec.size_of_raw_data as usize;
            if va >= image.size {
                return Err(format!(
                    "section '{}' VirtualAddress 0x{:x} outside image size 0x{:x}",
                    sec.name, va, image.size
                ));
            }
            // Nothing in the file for this section (uninitialized data, or a broken header
            // pointing past the end of the file): it stays zero-filled.
            if raw_size == 0 || raw_off >= raw.len() {
                continue;
            }
            let copy_len = raw_size.min(image.size - va).min(raw.len() - raw_off);
            unsafe {
                core::ptr::copy_nonoverlapping(
                    raw.as_ptr().add(raw_off),
                    image.base.add(va),
                    copy_len,
                );
            }
            if trace {
                eprintln!(
                    "[peloader] section {:8} -> 0x{:016x} ({} raw bytes)",
                    sec.name,
                    image.base as usize + va,
                    copy_len
                );
            }
        }
        image.apply_relocations(pe, trace)?;
        Ok(image)
    }

    fn read_u16(&self, rva: usize) -> Result<u16, String> {
        if rva.checked_add(2).is_none_or(|end| end > self.size) {
            return Err(format!("RVA 0x{:x} out of bounds for u16", rva));
        }
        unsafe { Ok(core::ptr::read_unaligned(self.base.add(rva) as *const u16)) }
    }

    fn read_u32(&self, rva: usize) -> Result<u32, String> {
        if rva.checked_add(4).is_none_or(|end| end > self.size) {
            return Err(format!("RVA 0x{:x} out of bounds for u32", rva));
        }
        unsafe { Ok(core::ptr::read_unaligned(self.base.add(rva) as *const u32)) }
    }

    fn read_u64(&self, rva: usize) -> Result<u64, String> {
        if rva.checked_add(8).is_none_or(|end| end > self.size) {
            return Err(format!("RVA 0x{:x} out of bounds for u64", rva));
        }
        unsafe { Ok(core::ptr::read_unaligned(self.base.add(rva) as *const u64)) }
    }

    fn write_u32(&self, rva: usize, val: u32) -> Result<(), String> {
        if rva.checked_add(4).is_none_or(|end| end > self.size) {
            return Err(format!("RVA 0x{:x} out of bounds for u32 write", rva));
        }
        unsafe {
            core::ptr::write_unaligned(self.base.add(rva) as *mut u32, val);
        }
        Ok(())
    }

    fn write_u64(&self, rva: usize, val: u64) -> Result<(), String> {
        if rva.checked_add(8).is_none_or(|end| end > self.size) {
            return Err(format!("RVA 0x{:x} out of bounds for u64 write", rva));
        }
        unsafe {
            core::ptr::write_unaligned(self.base.add(rva) as *mut u64, val);
        }
        Ok(())
    }

    fn read_cstr(&self, rva: usize) -> Result<String, String> {
        if rva >= self.size {
            return Err(format!("string RVA 0x{:x} out of image bounds", rva));
        }
        let mut bytes = Vec::new();
        let mut cur = rva;
        while cur < self.size {
            let b = unsafe { *self.base.add(cur) };
            if b == 0 {
                return Ok(String::from_utf8_lossy(&bytes).into_owned());
            }
            bytes.push(b);
            cur += 1;
        }
        Err(format!("unterminated string at RVA 0x{:x}", rva))
    }

    fn parse_exports(&self, pe: &PeFile, trace: bool) -> Result<ExportTables, String> {
        let mut by_name = HashMap::new();
        let mut by_ord = HashMap::new();
        let dir = match pe.data_dir(IMAGE_DIRECTORY_ENTRY_EXPORT) {
            Some(d) => d,
            None => return Ok((by_name, by_ord)),
        };
        let exp_start = dir.virtual_address as usize;
        let exp_end = exp_start.saturating_add(dir.size as usize);
        let ord_base = self.read_u32(exp_start + 16)?;
        let num_funcs = self.read_u32(exp_start + 20)? as usize;
        let num_names = self.read_u32(exp_start + 24)? as usize;
        let addr_funcs = self.read_u32(exp_start + 28)? as usize;
        let addr_names = self.read_u32(exp_start + 32)? as usize;
        let addr_ords = self.read_u32(exp_start + 36)? as usize;

        let make_target = |fn_rva: usize| -> Result<ExportTarget, String> {
            if fn_rva >= exp_start && fn_rva < exp_end {
                let fwd = self.read_cstr(fn_rva)?;
                if let Some((dll, sym)) = fwd.split_once('.') {
                    return Ok(ExportTarget::Forwarder(dll.to_string(), sym.to_string()));
                }
            }
            Ok(ExportTarget::Address(self.base as usize + fn_rva))
        };
        for idx in 0..num_funcs {
            let fn_rva = self.read_u32(addr_funcs + idx * 4)? as usize;
            if fn_rva != 0 {
                by_ord.insert((ord_base as usize + idx) as u16, make_target(fn_rva)?);
            }
        }
        for i in 0..num_names {
            let name_rva = self.read_u32(addr_names + i * 4)? as usize;
            let ord_idx = self.read_u16(addr_ords + i * 2)? as usize;
            if ord_idx < num_funcs {
                let fn_rva = self.read_u32(addr_funcs + ord_idx * 4)? as usize;
                if fn_rva != 0 {
                    by_name.insert(self.read_cstr(name_rva)?, make_target(fn_rva)?);
                }
            }
        }
        if trace {
            eprintln!(
                "[peloader] parsed {} named exports ({} ordinals) from module at 0x{:016x}",
                by_name.len(),
                by_ord.len(),
                self.base as usize
            );
        }
        Ok((by_name, by_ord))
    }

    fn apply_relocations(&self, pe: &PeFile, trace: bool) -> Result<(), String> {
        let delta = (self.base as u64).wrapping_sub(pe.image_base);
        if delta == 0 {
            return Ok(());
        }
        let dir = match pe.data_dir(IMAGE_DIRECTORY_ENTRY_BASERELOC) {
            Some(d) => d,
            None => {
                if trace {
                    eprintln!(
                        "[peloader] warning: relocated by 0x{:016x} but PE has no .reloc directory",
                        delta
                    );
                }
                return Ok(());
            }
        };
        let mut offset = dir.virtual_address as usize;
        let end = offset
            .checked_add(dir.size as usize)
            .ok_or("relocation directory overflow")?;
        if end > self.size {
            return Err("relocation directory extends past image end".into());
        }
        let mut applied = 0usize;
        while offset + 8 <= end {
            let page_rva = self.read_u32(offset)? as usize;
            let block_size = self.read_u32(offset + 4)? as usize;
            if block_size < 8 {
                break;
            }
            let block_end = (offset + block_size).min(end);
            let mut entry_off = offset + 8;
            while entry_off + 2 <= block_end {
                let entry = self.read_u16(entry_off)?;
                let rel_type = entry >> 12;
                let target_rva = page_rva + (entry & 0x0FFF) as usize;
                match rel_type {
                    IMAGE_REL_BASED_ABSOLUTE => {}
                    IMAGE_REL_BASED_HIGHLOW => {
                        let old = self.read_u32(target_rva)?;
                        self.write_u32(target_rva, old.wrapping_add(delta as u32))?;
                        applied += 1;
                    }
                    IMAGE_REL_BASED_DIR64 => {
                        let old = self.read_u64(target_rva)?;
                        self.write_u64(target_rva, old.wrapping_add(delta))?;
                        applied += 1;
                    }
                    other => return Err(format!("unsupported base relocation type: {}", other)),
                }
                entry_off += 2;
            }
            offset += block_size;
        }
        if trace {
            eprintln!(
                "[peloader] applied {} base relocations (delta=0x{:016x})",
                applied, delta
            );
        }
        Ok(())
    }

    fn resolve_imports(&self, pe: &PeFile, trace: bool) -> Result<(), String> {
        let dir = match pe.data_dir(IMAGE_DIRECTORY_ENTRY_IMPORT) {
            Some(d) => d,
            None => return Ok(()),
        };
        let mut desc_rva = dir.virtual_address as usize;
        loop {
            let orig_first_thunk = self.read_u32(desc_rva)?;
            let name_rva = self.read_u32(desc_rva + 12)?;
            let first_thunk = self.read_u32(desc_rva + 16)?;
            if orig_first_thunk == 0 && name_rva == 0 && first_thunk == 0 {
                break;
            }
            let dll_name = self.read_cstr(name_rva as usize)?;
            let mut ilt_rva = if orig_first_thunk != 0 {
                orig_first_thunk as usize
            } else {
                first_thunk as usize
            };
            let mut iat_rva = first_thunk as usize;
            loop {
                let entry = self.read_u64(ilt_rva)?;
                if entry == 0 {
                    break;
                }
                let (label, addr, implemented) = if entry & (1u64 << 63) != 0 {
                    let ordinal = (entry & 0xFFFF) as u16;
                    (
                        format!("#{}", ordinal),
                        resolve_ordinal(&dll_name, ordinal, trace)?,
                        true,
                    )
                } else {
                    let func_name = self.read_cstr((entry & 0x7FFF_FFFF) as usize + 2)?;
                    let (a, ok) = resolve_symbol(&dll_name, &func_name, trace)?;
                    (func_name, a, ok)
                };
                self.write_u64(iat_rva, addr as u64)?;
                if trace {
                    eprintln!(
                        "[peloader] IAT[0x{:06x}] {}!{} -> 0x{:016x}{}",
                        iat_rva,
                        dll_name,
                        label,
                        addr,
                        if implemented {
                            ""
                        } else {
                            " (unimplemented stub)"
                        }
                    );
                }
                ilt_rva += 8;
                iat_rva += 8;
            }
            desc_rva += 20;
        }
        Ok(())
    }

    /// True when the `len` bytes at address `addr` lie inside this image.
    fn contains(&self, addr: usize, len: usize) -> bool {
        let base = self.base as usize;
        addr >= base
            && addr
                .checked_add(len)
                .is_some_and(|end| end <= base + self.size)
    }

    /// The image's TLS template (raw data copied into each thread's TLS block).
    ///
    /// The directory holds absolute addresses that peloader copies from and writes to, so
    /// each is checked to lie inside the image; broken parts are dropped with a warning
    /// instead of crashing peloader.
    fn tls_template(&self, pe: &PeFile) -> Option<nt::TlsTemplate> {
        /// Larger zero-fill areas than this are certainly a broken header.
        const MAX_ZERO_FILL: usize = 64 << 20;
        let d = pe.data_dir(IMAGE_DIRECTORY_ENTRY_TLS)?;
        let t = d.virtual_address as usize;
        let start = self.read_u64(t).ok()? as usize;
        let end = self.read_u64(t + 8).ok()? as usize;
        let mut index_va = self.read_u64(t + 16).ok()? as usize;
        let mut zero_fill = self.read_u32(t + 32).ok()? as usize;
        let mut raw_len = end.saturating_sub(start);
        if raw_len > 0 && !self.contains(start, raw_len) {
            eprintln!(
                "[peloader] warning: TLS data 0x{start:x}..0x{end:x} is outside the image; ignored"
            );
            raw_len = 0;
        }
        if index_va != 0 && !self.contains(index_va, 4) {
            eprintln!(
                "[peloader] warning: TLS index slot 0x{index_va:x} is outside the image; ignored"
            );
            index_va = 0;
        }
        if zero_fill > MAX_ZERO_FILL {
            eprintln!(
                "[peloader] warning: TLS zero-fill of {zero_fill} bytes is not plausible; ignored"
            );
            zero_fill = 0;
        }
        Some(nt::TlsTemplate {
            raw_start: start,
            raw_len,
            zero_fill,
            index_slot: index_va,
        })
    }

    fn tls_callbacks(&self, pe: &PeFile) -> Vec<usize> {
        let mut out = Vec::new();
        let Some(d) = pe.data_dir(IMAGE_DIRECTORY_ENTRY_TLS) else {
            return out;
        };
        let t = d.virtual_address as usize;
        let Ok(list) = self.read_u64(t + 24) else {
            return out;
        };
        let mut p = list as usize;
        while self.contains(p, 8) {
            let cb = unsafe { core::ptr::read_unaligned(p as *const u64) } as usize;
            if cb == 0 {
                break;
            }
            out.push(cb);
            p += 8;
        }
        out
    }

    /// TLS for a DLL loaded at runtime: give it the next TLS index and a block for the
    /// current thread. Returns its TLS callbacks.
    fn setup_tls(&self, pe: &PeFile) -> Vec<usize> {
        if let Some(t) = self.tls_template(pe) {
            nt::register_tls(t);
        }
        self.tls_callbacks(pe)
    }

    fn apply_protections(&self, pe: &PeFile) -> Result<(), String> {
        let num_pages = self.size / PAGE_SIZE;
        let mut page_prots: Vec<c_int> = vec![sys::PROT_NONE; num_pages];
        let hdr_pages = align_up(pe.size_of_headers as usize, PAGE_SIZE) / PAGE_SIZE;
        for p in page_prots.iter_mut().take(hdr_pages.min(num_pages)) {
            *p |= sys::PROT_READ;
        }
        for sec in &pe.sections {
            let mut prot: c_int = sys::PROT_NONE;
            if sec.characteristics & IMAGE_SCN_MEM_READ != 0 {
                prot |= sys::PROT_READ;
            }
            if sec.characteristics & IMAGE_SCN_MEM_WRITE != 0 {
                prot |= sys::PROT_WRITE;
            }
            if sec.characteristics & IMAGE_SCN_MEM_EXECUTE != 0 {
                prot |= sys::PROT_EXEC | sys::PROT_READ;
            }
            let start = sec.virtual_address as usize;
            let span = (sec.virtual_size as usize).max(sec.size_of_raw_data as usize);
            if span == 0 {
                continue;
            }
            let first_page = start / PAGE_SIZE;
            let last_page = align_up(start + span, PAGE_SIZE) / PAGE_SIZE;
            for p in page_prots
                .iter_mut()
                .take(last_page.min(num_pages))
                .skip(first_page)
            {
                *p |= prot;
            }
        }
        let mut p = 0;
        while p < num_pages {
            let prot = page_prots[p];
            let start = p;
            while p < num_pages && page_prots[p] == prot {
                p += 1;
            }
            let len = (p - start) * PAGE_SIZE;
            let rc = unsafe {
                sys::mprotect(self.base.add(start * PAGE_SIZE) as *mut c_void, len, prot)
            };
            if rc != 0 {
                return Err(format!(
                    "mprotect failed for pages {}..{} (prot=0x{:x})",
                    start, p, prot
                ));
            }
        }
        Ok(())
    }

    pub fn execute(&self, trace: bool) -> Result<u32, String> {
        let entry_off = self.entry_rva as usize;
        if entry_off == 0 || entry_off >= self.size {
            return Err(format!("invalid entry point RVA: 0x{:x}", self.entry_rva));
        }
        win32::set_image_base(self.base as usize);
        let entry_addr = self.base as usize + entry_off;
        if trace {
            eprintln!("[peloader] jumping to entry point 0x{:016x}", entry_addr);
        }
        // mainCRTStartup/WinMainCRTStartup take no arguments; the PEB pointer in RCX
        // matches what the Windows loader passes.
        let entry: extern "win64" fn(usize) -> u32 =
            unsafe { core::mem::transmute(entry_addr as *const ()) };
        Ok(entry(nt::peb()))
    }
}

/// Reads a PE file straight from its bytes (file offsets, not a loaded image), for the
/// `--info` and `--check` reports. Every read is bounds-checked, so malformed files only
/// produce shorter answers.
struct RawPe<'a> {
    pe: &'a PeFile,
    raw: &'a [u8],
}

/// One entry of the import directory.
struct RawImport {
    /// DLL name as written in the program.
    dll: String,
    /// File offset of the import lookup table (falls back to the address table).
    thunks: Option<usize>,
}

impl<'a> RawPe<'a> {
    fn new(pe: &'a PeFile, raw: &'a [u8]) -> Self {
        Self { pe, raw }
    }

    /// File offset of `rva`, if a section maps it.
    fn off(&self, rva: usize) -> Option<usize> {
        self.pe.sections.iter().find_map(|s| {
            let va = s.virtual_address as usize;
            let size = (s.virtual_size as usize).max(s.size_of_raw_data as usize);
            (rva >= va && rva < va + size).then(|| rva - va + s.pointer_to_raw_data as usize)
        })
    }

    fn u32_at(&self, off: usize) -> Option<u32> {
        let b = self.raw.get(off..off.checked_add(4)?)?;
        Some(u32::from_le_bytes(b.try_into().ok()?))
    }

    fn u64_at(&self, off: usize) -> Option<u64> {
        let b = self.raw.get(off..off.checked_add(8)?)?;
        Some(u64::from_le_bytes(b.try_into().ok()?))
    }

    /// The NUL-terminated string at file offset `off` (to the end of the file if unterminated).
    fn cstr_at(&self, off: usize) -> String {
        let Some(b) = self.raw.get(off..) else {
            return String::new();
        };
        let end = b.iter().position(|c| *c == 0).unwrap_or(b.len());
        String::from_utf8_lossy(&b[..end]).into_owned()
    }

    /// The string at `rva`, or an empty string if no section maps it.
    fn cstr_at_rva(&self, rva: usize) -> String {
        self.off(rva).map(|o| self.cstr_at(o)).unwrap_or_default()
    }

    /// The program's import directory, in file order.
    fn imports(&self) -> Vec<RawImport> {
        let mut out = Vec::new();
        let Some(mut d) = self
            .pe
            .data_dir(IMAGE_DIRECTORY_ENTRY_IMPORT)
            .and_then(|dir| self.off(dir.virtual_address as usize))
        else {
            return out;
        };
        // Each descriptor is 20 bytes: lookup table, time stamp, forwarder chain, name, address table.
        while let (Some(oft), Some(name_rva), Some(ft)) =
            (self.u32_at(d), self.u32_at(d + 12), self.u32_at(d + 16))
        {
            if oft == 0 && name_rva == 0 && ft == 0 {
                break;
            }
            out.push(RawImport {
                dll: self.cstr_at_rva(name_rva as usize),
                thunks: self.off(if oft != 0 { oft } else { ft } as usize),
            });
            d += 20;
        }
        out
    }

    /// The 64-bit thunks of one import table, up to the terminating zero.
    fn thunks(&self, start: Option<usize>) -> Vec<u64> {
        let Some(mut t) = start else {
            return Vec::new();
        };
        let mut out = Vec::new();
        while let Some(entry) = self.u64_at(t).filter(|e| *e != 0) {
            out.push(entry);
            t += 8;
        }
        out
    }
}

/// One line per imported DLL for `--info`: where it would come from.
pub fn describe_imports(pe: &PeFile, raw: &[u8]) -> Vec<(String, String, usize)> {
    let view = RawPe::new(pe, raw);
    view.imports()
        .into_iter()
        .map(|imp| {
            let count = view.thunks(imp.thunks).len();
            let key = normalize_dll_key(&imp.dll);
            let kind = win32::dll_kind(key.trim_end_matches(".dll"));
            let source = match kind {
                k if win32::always_builtin(k) => "built-in".to_string(),
                _ => match find_dll_on_disk(&imp.dll).or_else(|| find_dll_on_disk(&key)) {
                    Some(p) if !in_set(&FORCE_BUILTIN, &key) => format!("native {}", p.display()),
                    _ if kind == DllKind::Crt => "built-in (no native DLL found)".to_string(),
                    _ => "MISSING".to_string(),
                },
            };
            (imp.dll, source, count)
        })
        .collect()
}

/// Export names of a DLL file on disk, read from its export table without loading it.
fn export_names_from_file(path: &Path) -> Option<HashSet<String>> {
    let raw = fs::read(path).ok()?;
    let pe = PeFile::parse(&raw).ok()?;
    let view = RawPe::new(&pe, &raw);
    let d = view.off(pe.data_dir(IMAGE_DIRECTORY_ENTRY_EXPORT)?.virtual_address as usize)?;
    let count = view.u32_at(d + 24)? as usize;
    let names = view.off(view.u32_at(d + 32)? as usize)?;
    Some(
        (0..count.min(65536))
            .filter_map(|i| view.u32_at(names + i * 4))
            .map(|rva| view.cstr_at_rva(rva as usize))
            .filter(|name| !name.is_empty())
            .collect(),
    )
}

/// `peloader --check`: the imported functions of a program that neither peloader's built-in
/// Windows API nor a DLL on disk (the program's folder, your Windows DLLs, LiberNT) provides.
/// Reads files only; nothing is loaded or run. An empty list means peloader covers every
/// import (the program can still need behaviour peloader lacks, but nothing is missing).
pub fn missing_imports(pe: &PeFile, raw: &[u8]) -> Vec<String> {
    let view = RawPe::new(pe, raw);
    let mut missing = Vec::new();
    for imp in view.imports() {
        let key = normalize_dll_key(&imp.dll);
        let stem = key.trim_end_matches(".dll");
        let kind = win32::dll_kind(stem);
        let builtin = win32::always_builtin(kind) && !in_set(&PREFER_NATIVE, &key);
        let exports = if builtin || (kind == DllKind::Crt && in_set(&FORCE_BUILTIN, &key)) {
            None
        } else {
            find_dll_on_disk(&imp.dll)
                .or_else(|| find_dll_on_disk(&key))
                .and_then(|p| export_names_from_file(&p))
        };
        if !builtin && exports.is_none() && kind == DllKind::None {
            missing.push(format!("{} (DLL not found)", imp.dll));
            continue;
        }
        for entry in view.thunks(imp.thunks) {
            if entry & (1u64 << 63) != 0 {
                continue; // by ordinal: cannot be checked by name
            }
            // Hint/name entry: a 2-byte hint, then the name.
            let func = view.cstr_at_rva((entry & 0x7FFF_FFFF) as usize + 2);
            let ok = match &exports {
                Some(names) => names.contains(&func),
                None => matches!(win32::resolve_builtin(stem, &func), Some(Ok(_))),
            };
            if !ok {
                missing.push(format!("{}!{}", imp.dll, func));
            }
        }
    }
    missing
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Corrupted programs must never make the parser or the `--check` / `--info` readers
    /// panic: they read untrusted files, so every bad offset has to end in a clean "no".
    #[test]
    fn corrupted_programs_do_not_panic() {
        let good = include_bytes!("../../tests/hello_dll.exe");
        assert!(PeFile::parse(good).is_ok());
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for round in 0..2000 {
            let mut bad = good.to_vec();
            // Mostly hit the headers (offsets, sizes, directories), sometimes anywhere.
            let span = if round % 4 == 0 {
                bad.len()
            } else {
                0x400.min(bad.len())
            };
            for _ in 0..1 + next() % 8 {
                let at = (next() as usize) % span;
                bad[at] = next() as u8;
            }
            if round % 50 == 0 {
                bad.truncate((next() as usize) % good.len());
            }
            if let Ok(pe) = PeFile::parse(&bad) {
                let _ = describe_imports(&pe, &bad);
                let _ = missing_imports(&pe, &bad);
            }
        }
    }
}
