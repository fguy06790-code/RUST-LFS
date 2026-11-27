//! advapi32 (registry, user name, security, random numbers, event logging), bcrypt
//! random numbers, and the shell32 / ole32 helpers programs commonly use
//! (special folders, CommandLineToArgvW, ShellExecute, CoTaskMem*).
//!
//! The registry lives in memory and is pre-filled with the Windows 10 version keys
//! programs ask for; writes are visible for the life of the process.

use std::collections::BTreeMap;
use std::os::raw::{c_char, c_void};
use std::sync::{Mutex, OnceLock};

use crate::handles::{self, Obj};
use crate::kernel32::{fail, heap_alloc, heap_free};
use crate::ntdll;
use crate::winpath::{self, ansi_ptr_to_string, copy_out_ansi, copy_out_wide, wide_ptr_to_string};

macro_rules! a {
    ($f:expr) => {
        $f as *const () as usize
    };
}

const ERROR_SUCCESS: i32 = 0;
const ERROR_FILE_NOT_FOUND: i32 = 2;
const ERROR_INVALID_HANDLE: i32 = 6;
const ERROR_MORE_DATA: i32 = 234;
const ERROR_NO_MORE_ITEMS: i32 = 259;

const REG_SZ: u32 = 1;
const REG_EXPAND_SZ: u32 = 2;
const REG_DWORD: u32 = 4;
const REG_MULTI_SZ: u32 = 7;

unsafe fn put<T>(p: *mut T, v: T) {
    if !p.is_null() {
        core::ptr::write_unaligned(p, v);
    }
}

#[derive(Default)]
struct Key {
    values: BTreeMap<String, (String, u32, Vec<u8>)>,
}

struct Registry {
    keys: BTreeMap<String, Key>,
}

fn root_name(h: usize) -> Option<&'static str> {
    Some(match h as u32 {
        0x8000_0000 => "HKEY_CLASSES_ROOT",
        0x8000_0001 => "HKEY_CURRENT_USER",
        0x8000_0002 => "HKEY_LOCAL_MACHINE",
        0x8000_0003 => "HKEY_USERS",
        0x8000_0004 => "HKEY_PERFORMANCE_DATA",
        0x8000_0005 => "HKEY_CURRENT_CONFIG",
        _ => return None,
    })
}

fn wide_bytes(s: &str) -> Vec<u8> {
    let mut v: Vec<u8> = s.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
    v.extend_from_slice(&[0, 0]);
    v
}

fn cpu_name() -> String {
    std::fs::read_to_string("/proc/cpuinfo")
        .ok()
        .and_then(|t| {
            t.lines()
                .find(|l| l.starts_with("model name"))
                .and_then(|l| l.split_once(':'))
                .map(|(_, v)| v.trim().to_string())
        })
        .unwrap_or_else(|| "x86-64 Processor".into())
}

fn registry() -> &'static Mutex<Registry> {
    static R: OnceLock<Mutex<Registry>> = OnceLock::new();
    R.get_or_init(|| {
        let mut r = Registry {
            keys: BTreeMap::new(),
        };
        let mut set = |key: &str, name: &str, ty: u32, data: Vec<u8>| {
            let mut path = String::new();
            for part in key.split('\\') {
                if !path.is_empty() {
                    path.push('\\');
                }
                path.push_str(part);
                r.keys.entry(path.to_lowercase()).or_default();
            }
            if !name.is_empty() || !data.is_empty() {
                r.keys
                    .entry(key.to_lowercase())
                    .or_default()
                    .values
                    .insert(name.to_lowercase(), (name.to_string(), ty, data));
            }
        };
        let cv = "HKEY_LOCAL_MACHINE\\SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion";
        for (n, v) in [
            ("ProductName", "Windows 10 Pro"),
            ("EditionID", "Professional"),
            ("CurrentVersion", "6.3"),
            ("CurrentBuild", "19045"),
            ("CurrentBuildNumber", "19045"),
            ("ReleaseId", "2009"),
            ("DisplayVersion", "22H2"),
            ("SystemRoot", "C:\\windows"),
            ("RegisteredOwner", "Seal Linux"),
        ] {
            set(cv, n, REG_SZ, wide_bytes(v));
        }
        set(
            cv,
            "CurrentMajorVersionNumber",
            REG_DWORD,
            10u32.to_le_bytes().to_vec(),
        );
        set(
            cv,
            "CurrentMinorVersionNumber",
            REG_DWORD,
            0u32.to_le_bytes().to_vec(),
        );
        let cpu = "HKEY_LOCAL_MACHINE\\HARDWARE\\DESCRIPTION\\System\\CentralProcessor\\0";
        set(cpu, "ProcessorNameString", REG_SZ, wide_bytes(&cpu_name()));
        set(cpu, "~MHz", REG_DWORD, 3000u32.to_le_bytes().to_vec());
        set(
            "HKEY_LOCAL_MACHINE\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion",
            "ProgramFilesDir",
            REG_SZ,
            wide_bytes("C:\\Program Files"),
        );
        set("HKEY_CURRENT_USER\\Software", "", REG_SZ, Vec::new());
        set("HKEY_CURRENT_USER\\Environment", "", REG_SZ, Vec::new());
        set("HKEY_CLASSES_ROOT", "", REG_SZ, Vec::new());
        set("HKEY_USERS", "", REG_SZ, Vec::new());
        set("HKEY_CURRENT_CONFIG", "", REG_SZ, Vec::new());
        Mutex::new(r)
    })
}

fn key_path(h: usize) -> Option<String> {
    if let Some(r) = root_name(h) {
        return Some(r.to_string());
    }
    handles::with(h, |o| match o {
        Obj::RegKey(p) => Some(p.clone()),
        _ => None,
    })
    .flatten()
}

fn join(base: &str, sub: &str) -> String {
    let sub = sub.trim_matches('\\');
    if sub.is_empty() {
        base.to_string()
    } else {
        format!("{}\\{}", base, sub)
    }
}

/// CloseHandle on a registry key handle.
pub fn close_key(h: usize) -> bool {
    root_name(h).is_some()
}

fn open_key(h: usize, sub: &str, create: bool, out: *mut usize, disposition: *mut u32) -> i32 {
    let Some(base) = key_path(h) else {
        return ERROR_INVALID_HANDLE;
    };
    let path = join(&base, sub);
    let mut reg = registry().lock().unwrap();
    let exists = reg.keys.contains_key(&path.to_lowercase());
    if !exists {
        if !create {
            return ERROR_FILE_NOT_FOUND;
        }
        let mut p = String::new();
        for part in path.split('\\') {
            if !p.is_empty() {
                p.push('\\');
            }
            p.push_str(part);
            reg.keys.entry(p.to_lowercase()).or_default();
        }
    }
    drop(reg);
    unsafe {
        put(out, handles::insert(Obj::RegKey(path)));
        put(disposition, if exists { 2 } else { 1 }); // REG_OPENED_EXISTING_KEY / REG_CREATED_NEW_KEY
    }
    ERROR_SUCCESS
}

fn opt_a(p: *const c_char) -> String {
    if p.is_null() {
        String::new()
    } else {
        unsafe { ansi_ptr_to_string(p) }
    }
}

fn opt_w(p: *const u16) -> String {
    if p.is_null() {
        String::new()
    } else {
        unsafe { wide_ptr_to_string(p) }
    }
}

extern "win64" fn reg_open_key_ex_a(
    h: usize,
    sub: *const c_char,
    _opt: u32,
    _sam: u32,
    out: *mut usize,
) -> i32 {
    open_key(h, &opt_a(sub), false, out, core::ptr::null_mut())
}

extern "win64" fn reg_open_key_ex_w(
    h: usize,
    sub: *const u16,
    _opt: u32,
    _sam: u32,
    out: *mut usize,
) -> i32 {
    open_key(h, &opt_w(sub), false, out, core::ptr::null_mut())
}

extern "win64" fn reg_open_key_a(h: usize, sub: *const c_char, out: *mut usize) -> i32 {
    open_key(h, &opt_a(sub), false, out, core::ptr::null_mut())
}

extern "win64" fn reg_open_key_w(h: usize, sub: *const u16, out: *mut usize) -> i32 {
    open_key(h, &opt_w(sub), false, out, core::ptr::null_mut())
}

#[allow(clippy::too_many_arguments)]
extern "win64" fn reg_create_key_ex_a(
    h: usize,
    sub: *const c_char,
    _r: u32,
    _c: *const c_char,
    _o: u32,
    _s: u32,
    _sa: usize,
    out: *mut usize,
    disp: *mut u32,
) -> i32 {
    open_key(h, &opt_a(sub), true, out, disp)
}

#[allow(clippy::too_many_arguments)]
extern "win64" fn reg_create_key_ex_w(
    h: usize,
    sub: *const u16,
    _r: u32,
    _c: *const u16,
    _o: u32,
    _s: u32,
    _sa: usize,
    out: *mut usize,
    disp: *mut u32,
) -> i32 {
    open_key(h, &opt_w(sub), true, out, disp)
}

extern "win64" fn reg_create_key_a(h: usize, sub: *const c_char, out: *mut usize) -> i32 {
    open_key(h, &opt_a(sub), true, out, core::ptr::null_mut())
}

extern "win64" fn reg_create_key_w(h: usize, sub: *const u16, out: *mut usize) -> i32 {
    open_key(h, &opt_w(sub), true, out, core::ptr::null_mut())
}

extern "win64" fn reg_open_current_user(_sam: u32, out: *mut usize) -> i32 {
    unsafe { put(out, 0x8000_0001) };
    ERROR_SUCCESS
}

extern "win64" fn reg_close_key(h: usize) -> i32 {
    if root_name(h).is_some() {
        return ERROR_SUCCESS;
    }
    match handles::remove(h) {
        Some(_) => ERROR_SUCCESS,
        None => ERROR_INVALID_HANDLE,
    }
}

fn get_value(h: usize, name: &str) -> Result<(u32, Vec<u8>), i32> {
    let path = key_path(h).ok_or(ERROR_INVALID_HANDLE)?;
    let reg = registry().lock().unwrap();
    let key = reg
        .keys
        .get(&path.to_lowercase())
        .ok_or(ERROR_FILE_NOT_FOUND)?;
    key.values
        .get(&name.to_lowercase())
        .map(|(_, t, d)| (*t, d.clone()))
        .ok_or(ERROR_FILE_NOT_FOUND)
}

/// REG_SZ data is stored as UTF-16; narrow APIs convert it.
fn narrow_data(ty: u32, data: &[u8]) -> Vec<u8> {
    if matches!(ty, REG_SZ | REG_EXPAND_SZ | REG_MULTI_SZ) {
        let units: Vec<u16> = data
            .chunks(2)
            .map(|c| u16::from_le_bytes([c[0], *c.get(1).unwrap_or(&0)]))
            .collect();
        String::from_utf16_lossy(&units).into_bytes()
    } else {
        data.to_vec()
    }
}

unsafe fn return_data(
    ty: u32,
    data: &[u8],
    type_out: *mut u32,
    buf: *mut u8,
    len: *mut u32,
) -> i32 {
    put(type_out, ty);
    if len.is_null() {
        return ERROR_SUCCESS;
    }
    let cap = *len as usize;
    *len = data.len() as u32;
    if buf.is_null() {
        return ERROR_SUCCESS;
    }
    if data.len() > cap {
        return ERROR_MORE_DATA;
    }
    core::ptr::copy_nonoverlapping(data.as_ptr(), buf, data.len());
    ERROR_SUCCESS
}

extern "win64" fn reg_query_value_ex_w(
    h: usize,
    name: *const u16,
    _r: *mut u32,
    ty: *mut u32,
    buf: *mut u8,
    len: *mut u32,
) -> i32 {
    match get_value(h, &opt_w(name)) {
        Ok((t, d)) => unsafe { return_data(t, &d, ty, buf, len) },
        Err(e) => e,
    }
}

extern "win64" fn reg_query_value_ex_a(
    h: usize,
    name: *const c_char,
    _r: *mut u32,
    ty: *mut u32,
    buf: *mut u8,
    len: *mut u32,
) -> i32 {
    match get_value(h, &opt_a(name)) {
        Ok((t, d)) => unsafe { return_data(t, &narrow_data(t, &d), ty, buf, len) },
        Err(e) => e,
    }
}

#[allow(clippy::too_many_arguments)]
extern "win64" fn reg_get_value_w(
    h: usize,
    sub: *const u16,
    value: *const u16,
    _flags: u32,
    ty: *mut u32,
    buf: *mut u8,
    len: *mut u32,
) -> i32 {
    let mut k = 0usize;
    let r = open_key(h, &opt_w(sub), false, &mut k, core::ptr::null_mut());
    if r != ERROR_SUCCESS {
        return r;
    }
    let res = reg_query_value_ex_w(k, value, core::ptr::null_mut(), ty, buf, len);
    reg_close_key(k);
    res
}

#[allow(clippy::too_many_arguments)]
extern "win64" fn reg_get_value_a(
    h: usize,
    sub: *const c_char,
    value: *const c_char,
    _flags: u32,
    ty: *mut u32,
    buf: *mut u8,
    len: *mut u32,
) -> i32 {
    let mut k = 0usize;
    let r = open_key(h, &opt_a(sub), false, &mut k, core::ptr::null_mut());
    if r != ERROR_SUCCESS {
        return r;
    }
    let res = reg_query_value_ex_a(k, value, core::ptr::null_mut(), ty, buf, len);
    reg_close_key(k);
    res
}

fn set_value(h: usize, name: String, ty: u32, data: Vec<u8>) -> i32 {
    let Some(path) = key_path(h) else {
        return ERROR_INVALID_HANDLE;
    };
    let mut reg = registry().lock().unwrap();
    reg.keys
        .entry(path.to_lowercase())
        .or_default()
        .values
        .insert(name.to_lowercase(), (name, ty, data));
    ERROR_SUCCESS
}

extern "win64" fn reg_set_value_ex_w(
    h: usize,
    name: *const u16,
    _r: u32,
    ty: u32,
    data: *const u8,
    len: u32,
) -> i32 {
    let d = if data.is_null() {
        Vec::new()
    } else {
        unsafe { core::slice::from_raw_parts(data, len as usize) }.to_vec()
    };
    set_value(h, opt_w(name), ty, d)
}

extern "win64" fn reg_set_value_ex_a(
    h: usize,
    name: *const c_char,
    _r: u32,
    ty: u32,
    data: *const u8,
    len: u32,
) -> i32 {
    let raw = if data.is_null() {
        Vec::new()
    } else {
        unsafe { core::slice::from_raw_parts(data, len as usize) }.to_vec()
    };
    let d = if matches!(ty, REG_SZ | REG_EXPAND_SZ | REG_MULTI_SZ) {
        let s = String::from_utf8_lossy(&raw)
            .trim_end_matches('\0')
            .to_string();
        wide_bytes(&s)
    } else {
        raw
    };
    set_value(h, opt_a(name), ty, d)
}

fn delete_value(h: usize, name: String) -> i32 {
    let Some(path) = key_path(h) else {
        return ERROR_INVALID_HANDLE;
    };
    let mut reg = registry().lock().unwrap();
    match reg
        .keys
        .get_mut(&path.to_lowercase())
        .and_then(|k| k.values.remove(&name.to_lowercase()))
    {
        Some(_) => ERROR_SUCCESS,
        None => ERROR_FILE_NOT_FOUND,
    }
}

extern "win64" fn reg_delete_value_w(h: usize, name: *const u16) -> i32 {
    delete_value(h, opt_w(name))
}

extern "win64" fn reg_delete_value_a(h: usize, name: *const c_char) -> i32 {
    delete_value(h, opt_a(name))
}

fn delete_key(h: usize, sub: String) -> i32 {
    let Some(base) = key_path(h) else {
        return ERROR_INVALID_HANDLE;
    };
    let path = join(&base, &sub).to_lowercase();
    let mut reg = registry().lock().unwrap();
    let prefix = format!("{}\\", path);
    if reg.keys.keys().any(|k| k.starts_with(&prefix)) {
        return 5; // ERROR_ACCESS_DENIED: key has subkeys
    }
    match reg.keys.remove(&path) {
        Some(_) => ERROR_SUCCESS,
        None => ERROR_FILE_NOT_FOUND,
    }
}

extern "win64" fn reg_delete_key_w(h: usize, sub: *const u16) -> i32 {
    delete_key(h, opt_w(sub))
}

extern "win64" fn reg_delete_key_a(h: usize, sub: *const c_char) -> i32 {
    delete_key(h, opt_a(sub))
}

extern "win64" fn reg_delete_key_ex_w(h: usize, sub: *const u16, _sam: u32, _r: u32) -> i32 {
    delete_key(h, opt_w(sub))
}

fn subkeys(path: &str) -> Vec<String> {
    let reg = registry().lock().unwrap();
    let prefix = format!("{}\\", path.to_lowercase());
    let mut names: Vec<String> = reg
        .keys
        .keys()
        .filter_map(|k| {
            k.strip_prefix(&prefix)
                .filter(|rest| !rest.contains('\\'))
                .map(|s| s.to_string())
        })
        .collect();
    names.sort();
    names
}

#[allow(clippy::too_many_arguments)]
extern "win64" fn reg_enum_key_ex_w(
    h: usize,
    idx: u32,
    name: *mut u16,
    len: *mut u32,
    _r: *mut u32,
    _c: *mut u16,
    _cl: *mut u32,
    _t: *mut u64,
) -> i32 {
    let Some(path) = key_path(h) else {
        return ERROR_INVALID_HANDLE;
    };
    let keys = subkeys(&path);
    match keys.get(idx as usize) {
        Some(k) => unsafe {
            let n = copy_out_wide(k, name, *len);
            if n >= *len {
                return ERROR_MORE_DATA;
            }
            *len = n;
            ERROR_SUCCESS
        },
        None => ERROR_NO_MORE_ITEMS,
    }
}

#[allow(clippy::too_many_arguments)]
extern "win64" fn reg_enum_key_ex_a(
    h: usize,
    idx: u32,
    name: *mut c_char,
    len: *mut u32,
    _r: *mut u32,
    _c: *mut c_char,
    _cl: *mut u32,
    _t: *mut u64,
) -> i32 {
    let Some(path) = key_path(h) else {
        return ERROR_INVALID_HANDLE;
    };
    let keys = subkeys(&path);
    match keys.get(idx as usize) {
        Some(k) => unsafe {
            let n = copy_out_ansi(k, name, *len);
            if n >= *len {
                return ERROR_MORE_DATA;
            }
            *len = n;
            ERROR_SUCCESS
        },
        None => ERROR_NO_MORE_ITEMS,
    }
}

#[allow(clippy::too_many_arguments)]
extern "win64" fn reg_enum_value_w(
    h: usize,
    idx: u32,
    name: *mut u16,
    nlen: *mut u32,
    _r: *mut u32,
    ty: *mut u32,
    buf: *mut u8,
    len: *mut u32,
) -> i32 {
    let Some(path) = key_path(h) else {
        return ERROR_INVALID_HANDLE;
    };
    let entry = {
        let reg = registry().lock().unwrap();
        reg.keys
            .get(&path.to_lowercase())
            .and_then(|k| k.values.values().nth(idx as usize).cloned())
    };
    match entry {
        Some((n, t, d)) => unsafe {
            let w = copy_out_wide(&n, name, *nlen);
            if w >= *nlen {
                return ERROR_MORE_DATA;
            }
            *nlen = w;
            return_data(t, &d, ty, buf, len)
        },
        None => ERROR_NO_MORE_ITEMS,
    }
}

#[allow(clippy::too_many_arguments)]
extern "win64" fn reg_query_info_key_w(
    h: usize,
    _class: *mut u16,
    _cclass: *mut u32,
    _r: *mut u32,
    nsub: *mut u32,
    maxsub: *mut u32,
    maxclass: *mut u32,
    nvalues: *mut u32,
    maxname: *mut u32,
    maxval: *mut u32,
    _sd: *mut u32,
    _t: *mut u64,
) -> i32 {
    let Some(path) = key_path(h) else {
        return ERROR_INVALID_HANDLE;
    };
    let keys = subkeys(&path);
    let reg = registry().lock().unwrap();
    let values = reg
        .keys
        .get(&path.to_lowercase())
        .map(|k| k.values.values().cloned().collect::<Vec<_>>())
        .unwrap_or_default();
    unsafe {
        put(nsub, keys.len() as u32);
        put(
            maxsub,
            keys.iter().map(|k| k.len()).max().unwrap_or(0) as u32,
        );
        put(maxclass, 0);
        put(nvalues, values.len() as u32);
        put(
            maxname,
            values.iter().map(|v| v.0.len()).max().unwrap_or(0) as u32,
        );
        put(
            maxval,
            values.iter().map(|v| v.2.len()).max().unwrap_or(0) as u32,
        );
    }
    ERROR_SUCCESS
}

extern "win64" fn reg_ok() -> i32 {
    ERROR_SUCCESS
}

// ---------------------------------------------------------------------------
// User, security, crypto, events
// ---------------------------------------------------------------------------

pub fn user_name() -> String {
    std::env::var("USER")
        .or_else(|_| std::env::var("LOGNAME"))
        .unwrap_or_else(|_| "seal".into())
}

extern "win64" fn get_user_name_a(buf: *mut c_char, size: *mut u32) -> i32 {
    if size.is_null() {
        return fail(87, 0);
    }
    let name = user_name();
    unsafe {
        let n = copy_out_ansi(&name, buf, *size);
        if n >= *size {
            *size = n;
            return fail(122, 0);
        }
        *size = n + 1;
    }
    1
}

extern "win64" fn get_user_name_w(buf: *mut u16, size: *mut u32) -> i32 {
    if size.is_null() {
        return fail(87, 0);
    }
    let name = user_name();
    unsafe {
        let n = copy_out_wide(&name, buf, *size);
        if n >= *size {
            *size = n;
            return fail(122, 0);
        }
        *size = n + 1;
    }
    1
}

extern "win64" fn open_process_token(_proc: usize, _access: u32, out: *mut usize) -> i32 {
    unsafe { put(out, handles::insert(Obj::Null)) };
    1
}

extern "win64" fn open_thread_token(_t: usize, _a: u32, _self: i32, _out: *mut usize) -> i32 {
    fail(1008, 0) // ERROR_NO_TOKEN
}

extern "win64" fn get_token_information(
    _tok: usize,
    class: u32,
    buf: *mut u8,
    len: u32,
    ret: *mut u32,
) -> i32 {
    match class {
        18 | 20 => {
            // TokenElevationType (1 = default) / TokenElevation (0 = not elevated)
            unsafe { put(ret, 4) };
            if len < 4 || buf.is_null() {
                return fail(122, 0);
            }
            unsafe { put(buf as *mut u32, if class == 18 { 1 } else { 0 }) };
            1
        }
        _ => fail(50, 0),
    }
}

extern "win64" fn allocate_and_initialize_sid(
    _auth: *const u8,
    _count: u8,
    _a: u32,
    _b: u32,
    _c: u32,
    _d: u32,
    _e: u32,
    _f: u32,
    _g: u32,
    _h: u32,
    out: *mut usize,
) -> i32 {
    unsafe { put(out, heap_alloc(0, 8, 32) as usize) };
    1
}

extern "win64" fn free_sid(sid: *mut c_void) -> usize {
    heap_free(0, 0, sid);
    0
}

extern "win64" fn check_token_membership(_tok: usize, _sid: usize, member: *mut i32) -> i32 {
    unsafe { put(member, 0) };
    1
}

extern "win64" fn ok_true() -> i32 {
    1
}

extern "win64" fn ok_false() -> i32 {
    0
}

extern "win64" fn rtl_gen_random(buf: *mut u8, len: u32) -> u8 {
    ntdll::random_fill(buf, len as usize) as u8
}

extern "win64" fn crypt_acquire_context(
    out: *mut usize,
    _c: usize,
    _p: usize,
    _t: u32,
    _f: u32,
) -> i32 {
    unsafe { put(out, 1) };
    1
}

extern "win64" fn crypt_gen_random(_prov: usize, len: u32, buf: *mut u8) -> i32 {
    ntdll::random_fill(buf, len as usize) as i32
}

extern "win64" fn bcrypt_gen_random(_alg: usize, buf: *mut u8, len: u32, _flags: u32) -> u32 {
    if ntdll::random_fill(buf, len as usize) {
        0
    } else {
        0xC000_000D
    }
}

extern "win64" fn bcrypt_open_algorithm_provider(
    out: *mut usize,
    _alg: *const u16,
    _impl: *const u16,
    _flags: u32,
) -> u32 {
    unsafe { put(out, 1) };
    0
}

extern "win64" fn bcrypt_status_ok() -> u32 {
    0
}

extern "win64" fn event_register(_guid: *const u8, _cb: usize, _ctx: usize, out: *mut u64) -> u32 {
    unsafe { put(out, 1) };
    0
}

extern "win64" fn status_zero() -> u32 {
    0
}

extern "win64" fn register_event_source(_server: usize, _name: usize) -> usize {
    handles::insert(Obj::Null)
}

// ---------------------------------------------------------------------------
// shell32 / ole32
// ---------------------------------------------------------------------------

fn profile_dir() -> String {
    format!("C:\\users\\{}", user_name())
}

fn csidl_path(csidl: u32) -> Option<String> {
    Some(match csidl & 0xFF {
        0x00 | 0x10 => format!("{}\\Desktop", profile_dir()),
        0x05 => format!("{}\\Documents", profile_dir()),
        0x1A => format!("{}\\AppData\\Roaming", profile_dir()),
        0x1C => format!("{}\\AppData\\Local", profile_dir()),
        0x28 => profile_dir(),
        0x23 => "C:\\ProgramData".into(),
        0x26 | 0x2A => "C:\\Program Files".into(),
        0x24 => "C:\\windows".into(),
        0x25 | 0x29 => "C:\\windows\\system32".into(),
        0x14 => "C:\\windows\\Fonts".into(),
        0x0D => format!("{}\\Music", profile_dir()),
        0x27 => format!("{}\\Pictures", profile_dir()),
        0x0E => format!("{}\\Videos", profile_dir()),
        _ => return None,
    })
}

fn ensure_dir(win: &str) {
    let _ = std::fs::create_dir_all(winpath::win_to_unix(win));
}

extern "win64" fn sh_get_folder_path_w(
    _hwnd: usize,
    csidl: u32,
    _tok: usize,
    _flags: u32,
    out: *mut u16,
) -> u32 {
    match csidl_path(csidl) {
        Some(p) => {
            ensure_dir(&p);
            unsafe { copy_out_wide(&p, out, 260) };
            0
        }
        None => 0x8007_0057, // E_INVALIDARG
    }
}

extern "win64" fn sh_get_folder_path_a(
    _hwnd: usize,
    csidl: u32,
    _tok: usize,
    _flags: u32,
    out: *mut c_char,
) -> u32 {
    match csidl_path(csidl) {
        Some(p) => {
            ensure_dir(&p);
            unsafe { copy_out_ansi(&p, out, 260) };
            0
        }
        None => 0x8007_0057,
    }
}

extern "win64" fn sh_get_special_folder_path_w(
    _hwnd: usize,
    out: *mut u16,
    csidl: u32,
    _create: i32,
) -> i32 {
    (sh_get_folder_path_w(0, csidl, 0, 0, out) == 0) as i32
}

extern "win64" fn sh_get_special_folder_path_a(
    _hwnd: usize,
    out: *mut c_char,
    csidl: u32,
    _create: i32,
) -> i32 {
    (sh_get_folder_path_a(0, csidl, 0, 0, out) == 0) as i32
}

fn guid_string(g: *const u8) -> String {
    let b = unsafe { core::slice::from_raw_parts(g, 16) };
    format!(
        "{:08X}-{:04X}-{:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}",
        u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
        u16::from_le_bytes([b[4], b[5]]),
        u16::from_le_bytes([b[6], b[7]]),
        b[8],
        b[9],
        b[10],
        b[11],
        b[12],
        b[13],
        b[14],
        b[15]
    )
}

extern "win64" fn sh_get_known_folder_path(
    id: *const u8,
    _flags: u32,
    _tok: usize,
    out: *mut *mut u16,
) -> u32 {
    let csidl = match guid_string(id).as_str() {
        "3EB685DB-65F9-4CF6-A03A-E3EF65729F3D" => 0x1A,
        "F1B32785-6FBA-4FCF-9D55-7B8E7F157091" => 0x1C,
        "FDD39AD0-238F-46AF-ADB4-6C85480369C7" => 0x05,
        "B4BFCC3A-DB2C-424C-B029-7FE99A87C641" => 0x10,
        "5E6C858F-0E22-4760-9AFE-EA3317B67173" => 0x28,
        "62AB5D82-FDC1-4DC3-A9DD-070D1D495D97" => 0x23,
        "905E63B6-C1BF-494E-B29C-65B732D3D21A" => 0x26,
        "F38BF404-1D43-42F2-9305-67DE0B28FC23" => 0x24,
        "1AC14E77-02E7-4E5D-B744-2EB1AE5198B7" => 0x25,
        "4BD8D571-6D19-48D3-BE97-422220080E43" => 0x0D,
        "33E28130-4E1E-4676-835A-98395C3BC3BB" => 0x27,
        "18989B1D-99B5-455B-841C-AB7C74E4DDFC" => 0x0E,
        "374DE290-123F-4565-9164-39C4925E467B" => {
            let p = format!("{}\\Downloads", profile_dir());
            return known_folder_out(&p, out);
        }
        _ => return 0x8000_4005, // E_FAIL
    };
    match csidl_path(csidl) {
        Some(p) => known_folder_out(&p, out),
        None => 0x8000_4005,
    }
}

fn known_folder_out(p: &str, out: *mut *mut u16) -> u32 {
    ensure_dir(p);
    let w = winpath::to_wide_nul(p);
    let buf = heap_alloc(0, 0, w.len() * 2) as *mut u16;
    unsafe {
        core::ptr::copy_nonoverlapping(w.as_ptr(), buf, w.len());
        put(out, buf);
    }
    0
}

extern "win64" fn co_task_mem_alloc(n: usize) -> *mut c_void {
    heap_alloc(0, 0, n)
}

extern "win64" fn co_task_mem_free(p: *mut c_void) {
    heap_free(0, 0, p);
}

extern "win64" fn co_task_mem_realloc(p: *mut c_void, n: usize) -> *mut c_void {
    crate::kernel32::heap_re_alloc(0, 0, p, n)
}

extern "win64" fn co_initialize(_r: usize) -> u32 {
    0
}

extern "win64" fn command_line_to_argv_w(cmd: *const u16, argc: *mut i32) -> *mut *mut u16 {
    let line = if cmd.is_null() || unsafe { *cmd } == 0 {
        crate::kernel32::command_line()
    } else {
        unsafe { wide_ptr_to_string(cmd) }
    };
    let args = winpath::split_command_line(&line);
    let wides: Vec<Vec<u16>> = args.iter().map(|a| winpath::to_wide_nul(a)).collect();
    let ptr_bytes = (wides.len() + 1) * 8;
    let total = ptr_bytes + wides.iter().map(|w| w.len() * 2).sum::<usize>();
    let block = heap_alloc(0, 8, total) as *mut u8;
    if block.is_null() {
        return core::ptr::null_mut();
    }
    let mut off = ptr_bytes;
    for (i, w) in wides.iter().enumerate() {
        unsafe {
            let dst = block.add(off) as *mut u16;
            core::ptr::copy_nonoverlapping(w.as_ptr(), dst, w.len());
            *(block as *mut *mut u16).add(i) = dst;
        }
        off += w.len() * 2;
    }
    unsafe { put(argc, wides.len() as i32) };
    block as *mut *mut u16
}

fn shell_execute(file: String, params: String) -> usize {
    let target = if file.contains("://") {
        file.clone()
    } else {
        winpath::win_to_unix(&file).to_string_lossy().into_owned()
    };
    let is_exe = file.to_lowercase().ends_with(".exe");
    let result = if is_exe {
        let mut c = std::process::Command::new(
            std::env::current_exe().unwrap_or_else(|_| "peloader".into()),
        );
        c.arg("--").arg(&target);
        c.args(winpath::split_command_line(&params));
        c.spawn()
    } else {
        std::process::Command::new("xdg-open").arg(&target).spawn()
    };
    match result {
        Ok(_) => 42,
        Err(_) => 2,
    }
}

extern "win64" fn shell_execute_w(
    _hwnd: usize,
    _op: *const u16,
    file: *const u16,
    params: *const u16,
    _dir: *const u16,
    _show: i32,
) -> usize {
    shell_execute(opt_w(file), opt_w(params))
}

extern "win64" fn shell_execute_a(
    _hwnd: usize,
    _op: *const c_char,
    file: *const c_char,
    params: *const c_char,
    _dir: *const c_char,
    _show: i32,
) -> usize {
    shell_execute(opt_a(file), opt_a(params))
}

/// Resolves advapi32 / bcrypt / shell32 / ole32 / secur32 functions.
pub fn resolve(name: &str) -> Option<usize> {
    let r = match name {
        "RegOpenKeyExA" => a!(reg_open_key_ex_a),
        "RegOpenKeyExW" => a!(reg_open_key_ex_w),
        "RegOpenKeyA" => a!(reg_open_key_a),
        "RegOpenKeyW" => a!(reg_open_key_w),
        "RegCreateKeyExA" => a!(reg_create_key_ex_a),
        "RegCreateKeyExW" => a!(reg_create_key_ex_w),
        "RegCreateKeyA" => a!(reg_create_key_a),
        "RegCreateKeyW" => a!(reg_create_key_w),
        "RegOpenCurrentUser" => a!(reg_open_current_user),
        "RegCloseKey" => a!(reg_close_key),
        "RegQueryValueExW" => a!(reg_query_value_ex_w),
        "RegQueryValueExA" => a!(reg_query_value_ex_a),
        "RegGetValueW" => a!(reg_get_value_w),
        "RegGetValueA" => a!(reg_get_value_a),
        "RegSetValueExW" => a!(reg_set_value_ex_w),
        "RegSetValueExA" => a!(reg_set_value_ex_a),
        "RegDeleteValueW" => a!(reg_delete_value_w),
        "RegDeleteValueA" => a!(reg_delete_value_a),
        "RegDeleteKeyW" => a!(reg_delete_key_w),
        "RegDeleteKeyA" => a!(reg_delete_key_a),
        "RegDeleteKeyExW" => a!(reg_delete_key_ex_w),
        "RegEnumKeyExW" => a!(reg_enum_key_ex_w),
        "RegEnumKeyExA" => a!(reg_enum_key_ex_a),
        "RegEnumValueW" => a!(reg_enum_value_w),
        "RegQueryInfoKeyW" => a!(reg_query_info_key_w),
        "RegFlushKey" | "RegNotifyChangeKeyValue" | "RegDisablePredefinedCache" => a!(reg_ok),
        "GetUserNameA" => a!(get_user_name_a),
        "GetUserNameW" => a!(get_user_name_w),
        "OpenProcessToken" => a!(open_process_token),
        "OpenThreadToken" => a!(open_thread_token),
        "GetTokenInformation" => a!(get_token_information),
        "AllocateAndInitializeSid" => a!(allocate_and_initialize_sid),
        "FreeSid" => a!(free_sid),
        "CheckTokenMembership" => a!(check_token_membership),
        "InitializeSecurityDescriptor"
        | "SetSecurityDescriptorDacl"
        | "IsValidSid"
        | "LookupPrivilegeValueA"
        | "LookupPrivilegeValueW"
        | "AdjustTokenPrivileges"
        | "DeregisterEventSource"
        | "ReportEventA"
        | "ReportEventW"
        | "CryptReleaseContext"
        | "ImpersonateSelf"
        | "RevertToSelf" => a!(ok_true),
        "EqualSid" => a!(ok_false),
        "SystemFunction036" | "RtlGenRandom" => a!(rtl_gen_random),
        "CryptAcquireContextA" | "CryptAcquireContextW" => a!(crypt_acquire_context),
        "CryptGenRandom" => a!(crypt_gen_random),
        "BCryptGenRandom" => a!(bcrypt_gen_random),
        "BCryptOpenAlgorithmProvider" => a!(bcrypt_open_algorithm_provider),
        "BCryptCloseAlgorithmProvider" => a!(bcrypt_status_ok),
        "EventRegister" => a!(event_register),
        "EventUnregister"
        | "EventWrite"
        | "EventWriteTransfer"
        | "EventWriteString"
        | "EventSetInformation"
        | "EventActivityIdControl"
        | "RegisterTraceGuidsW"
        | "UnregisterTraceGuids"
        | "TraceEvent" => a!(status_zero),
        "EventEnabled" | "EventProviderEnabled" => a!(ok_false),
        "RegisterEventSourceA" | "RegisterEventSourceW" => a!(register_event_source),
        "SHGetFolderPathW" => a!(sh_get_folder_path_w),
        "SHGetFolderPathA" => a!(sh_get_folder_path_a),
        "SHGetSpecialFolderPathW" => a!(sh_get_special_folder_path_w),
        "SHGetSpecialFolderPathA" => a!(sh_get_special_folder_path_a),
        "SHGetKnownFolderPath" => a!(sh_get_known_folder_path),
        "CommandLineToArgvW" => a!(command_line_to_argv_w),
        "ShellExecuteW" => a!(shell_execute_w),
        "ShellExecuteA" => a!(shell_execute_a),
        "CoTaskMemAlloc" => a!(co_task_mem_alloc),
        "CoTaskMemFree" => a!(co_task_mem_free),
        "CoTaskMemRealloc" => a!(co_task_mem_realloc),
        "CoInitialize" | "CoInitializeEx" | "OleInitialize" | "CoUninitialize"
        | "OleUninitialize" => a!(co_initialize),
        _ => return None,
    };
    Some(r)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_round_trip() {
        let mut k = 0usize;
        assert_eq!(
            open_key(
                0x8000_0001,
                "Software\\SealTest",
                true,
                &mut k,
                core::ptr::null_mut()
            ),
            0
        );
        assert_eq!(
            set_value(k, "Answer".into(), REG_DWORD, 42u32.to_le_bytes().to_vec()),
            0
        );
        assert_eq!(
            get_value(k, "answer").unwrap(),
            (REG_DWORD, 42u32.to_le_bytes().to_vec())
        );
        let mut cv = 0usize;
        assert_eq!(
            open_key(
                0x8000_0002,
                "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion",
                false,
                &mut cv,
                core::ptr::null_mut()
            ),
            0
        );
        let (t, d) = get_value(cv, "ProductName").unwrap();
        assert_eq!(t, REG_SZ);
        assert_eq!(
            String::from_utf8(narrow_data(t, &d))
                .unwrap()
                .trim_end_matches('\0'),
            "Windows 10 Pro"
        );
    }
}
