//! kernel32 file, directory, console, pipe and child-process functions.

use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::mem::ManuallyDrop;
use std::os::raw::{c_char, c_int, c_void};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::io::{AsRawFd, FromRawFd};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock};

use crate::handles::{self, FindState, Obj, Signal};
use crate::kernel32::{
    fail, filetime_from_system, io_error_code, trace, ERROR_ALREADY_EXISTS, ERROR_FILE_EXISTS,
    ERROR_FILE_NOT_FOUND, ERROR_INVALID_HANDLE, ERROR_INVALID_PARAMETER, ERROR_NO_MORE_FILES,
    ERROR_PATH_NOT_FOUND,
};
use crate::winpath::{
    self, ansi_ptr_to_string, copy_out_ansi, copy_out_wide, quote_arg, split_command_line,
    unix_to_win, wide_ptr_to_string, win_to_unix,
};
use crate::{loader, nt, sys};

macro_rules! a {
    ($f:expr) => {
        $f as *const () as usize
    };
}

const INVALID_HANDLE_VALUE: usize = usize::MAX;
const INVALID_FILE_ATTRIBUTES: u32 = 0xFFFF_FFFF;
const FILE_ATTRIBUTE_READONLY: u32 = 0x1;
const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
const FILE_ATTRIBUTE_ARCHIVE: u32 = 0x20;
const FILE_ATTRIBUTE_NORMAL: u32 = 0x80;

unsafe fn put<T>(p: *mut T, v: T) {
    if !p.is_null() {
        core::ptr::write_unaligned(p, v);
    }
}

fn opt_a(p: *const c_char) -> Option<String> {
    if p.is_null() {
        None
    } else {
        Some(unsafe { ansi_ptr_to_string(p) })
    }
}

fn opt_w(p: *const u16) -> Option<String> {
    if p.is_null() {
        None
    } else {
        Some(unsafe { wide_ptr_to_string(p) })
    }
}

// ---------------------------------------------------------------------------
// Handle I/O helpers
// ---------------------------------------------------------------------------

enum Target {
    Fd(i32),
    File(Arc<File>),
    Null,
}

fn io_target(h: usize) -> Option<Target> {
    handles::with(h, |o| match o {
        Obj::Std(fd) => Some(Target::Fd(*fd)),
        Obj::File(f) => Some(Target::File(f.clone())),
        Obj::Null => Some(Target::Null),
        _ => None,
    })
    .flatten()
}

/// Runs `f` on a `File` view of a std fd without closing the fd afterwards.
fn with_fd_file<R>(fd: i32, f: impl FnOnce(&File) -> R) -> R {
    let file = ManuallyDrop::new(unsafe { File::from_raw_fd(fd) });
    f(&file)
}

pub fn write_handle(h: usize, data: &[u8]) -> Result<usize, u32> {
    match io_target(h) {
        Some(Target::Fd(fd)) => {
            let n = unsafe { sys::write(fd, data.as_ptr() as *const c_void, data.len()) };
            if n < 0 {
                Err(io_error_code(&std::io::Error::last_os_error()))
            } else {
                Ok(n as usize)
            }
        }
        Some(Target::File(f)) => (&*f).write(data).map_err(|e| io_error_code(&e)),
        Some(Target::Null) => Ok(data.len()),
        None => Err(ERROR_INVALID_HANDLE),
    }
}

pub fn read_handle(h: usize, buf: &mut [u8]) -> Result<usize, u32> {
    match io_target(h) {
        Some(Target::Fd(fd)) => {
            let n = unsafe { sys::read(fd, buf.as_mut_ptr() as *mut c_void, buf.len()) };
            if n < 0 {
                Err(io_error_code(&std::io::Error::last_os_error()))
            } else {
                Ok(n as usize)
            }
        }
        Some(Target::File(f)) => (&*f).read(buf).map_err(|e| io_error_code(&e)),
        Some(Target::Null) => Ok(0),
        None => Err(ERROR_INVALID_HANDLE),
    }
}

fn seek_handle(h: usize, pos: SeekFrom) -> Result<u64, u32> {
    match io_target(h) {
        Some(Target::Fd(fd)) => {
            with_fd_file(fd, |mut f| f.seek(pos)).map_err(|e| io_error_code(&e))
        }
        Some(Target::File(f)) => (&*f).seek(pos).map_err(|e| io_error_code(&e)),
        Some(Target::Null) => Ok(0),
        None => Err(ERROR_INVALID_HANDLE),
    }
}

fn metadata_handle(h: usize) -> Result<fs::Metadata, u32> {
    match io_target(h) {
        Some(Target::Fd(fd)) => with_fd_file(fd, |f| f.metadata()).map_err(|e| io_error_code(&e)),
        Some(Target::File(f)) => f.metadata().map_err(|e| io_error_code(&e)),
        _ => Err(ERROR_INVALID_HANDLE),
    }
}

fn is_console(h: usize) -> Option<i32> {
    match io_target(h) {
        Some(Target::Fd(fd)) if unsafe { sys::isatty(fd) } == 1 => Some(fd),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Std handles, ReadFile / WriteFile
// ---------------------------------------------------------------------------

extern "win64" fn get_std_handle(n: u32) -> usize {
    match n as i32 {
        -10 => handles::std_handle(0),
        -11 => handles::std_handle(1),
        -12 => handles::std_handle(2),
        _ => fail(ERROR_INVALID_HANDLE, INVALID_HANDLE_VALUE),
    }
}

extern "win64" fn set_std_handle(n: u32, h: usize) -> i32 {
    let idx = match n as i32 {
        -10 => 0,
        -11 => 1,
        -12 => 2,
        _ => return fail(ERROR_INVALID_HANDLE, 0),
    };
    handles::set_std_handle(idx, h);
    1
}

extern "win64" fn write_file(
    h: usize,
    buf: *const u8,
    len: u32,
    written: *mut u32,
    _ov: *mut c_void,
) -> i32 {
    unsafe { put(written, 0) };
    if buf.is_null() && len > 0 {
        return fail(ERROR_INVALID_PARAMETER, 0);
    }
    let data = if len == 0 {
        &[][..]
    } else {
        unsafe { core::slice::from_raw_parts(buf, len as usize) }
    };
    match write_handle(h, data) {
        Ok(n) => {
            unsafe { put(written, n as u32) };
            1
        }
        Err(e) => fail(e, 0),
    }
}

extern "win64" fn read_file(
    h: usize,
    buf: *mut u8,
    len: u32,
    read: *mut u32,
    _ov: *mut c_void,
) -> i32 {
    unsafe { put(read, 0) };
    if buf.is_null() && len > 0 {
        return fail(ERROR_INVALID_PARAMETER, 0);
    }
    if len == 0 {
        return 1;
    }
    let data = unsafe { core::slice::from_raw_parts_mut(buf, len as usize) };
    match read_handle(h, data) {
        Ok(n) => {
            unsafe { put(read, n as u32) };
            1
        }
        Err(crate::kernel32::ERROR_BROKEN_PIPE) => fail(crate::kernel32::ERROR_BROKEN_PIPE, 0),
        Err(e) => fail(e, 0),
    }
}

/// Paths of handles opened with FILE_FLAG_DELETE_ON_CLOSE.
fn delete_on_close() -> &'static Mutex<HashMap<usize, PathBuf>> {
    static M: OnceLock<Mutex<HashMap<usize, PathBuf>>> = OnceLock::new();
    M.get_or_init(|| Mutex::new(HashMap::new()))
}

extern "win64" fn close_handle(h: usize) -> i32 {
    if h == handles::CURRENT_PROCESS || h == handles::CURRENT_THREAD {
        return 1;
    }
    match handles::remove(h) {
        Some(_) => {
            if let Some(p) = delete_on_close().lock().unwrap().remove(&h) {
                let _ = fs::remove_file(p);
            }
            1
        }
        None => {
            // Registry keys and module pseudo-handles are closed elsewhere.
            if crate::advapi32::close_key(h) {
                1
            } else {
                fail(ERROR_INVALID_HANDLE, 0)
            }
        }
    }
}

extern "win64" fn duplicate_handle(
    _sp: usize,
    h: usize,
    _dp: usize,
    out: *mut usize,
    _access: u32,
    _inherit: i32,
    options: u32,
) -> i32 {
    let src = if h == handles::CURRENT_PROCESS || h == handles::CURRENT_THREAD {
        unsafe { put(out, h) };
        return 1;
    } else {
        h
    };
    match handles::duplicate(src) {
        Some(d) => {
            unsafe { put(out, d) };
            if options & 1 != 0 {
                handles::remove(src); // DUPLICATE_CLOSE_SOURCE
            }
            1
        }
        None => fail(ERROR_INVALID_HANDLE, 0),
    }
}

const FILE_TYPE_DISK: u32 = 1;
const FILE_TYPE_CHAR: u32 = 2;
const FILE_TYPE_PIPE: u32 = 3;

extern "win64" fn get_file_type(h: usize) -> u32 {
    use std::os::unix::fs::FileTypeExt;
    if let Some(Target::Null) = io_target(h) {
        return FILE_TYPE_CHAR;
    }
    match metadata_handle(h) {
        Ok(m) => {
            let t = m.file_type();
            if t.is_char_device() {
                FILE_TYPE_CHAR
            } else if t.is_fifo() || t.is_socket() {
                FILE_TYPE_PIPE
            } else {
                FILE_TYPE_DISK
            }
        }
        Err(e) => fail(e, 0),
    }
}

// ---------------------------------------------------------------------------
// CreateFile & file information
// ---------------------------------------------------------------------------

const GENERIC_READ: u32 = 0x8000_0000;
const GENERIC_WRITE: u32 = 0x4000_0000;
const GENERIC_EXECUTE: u32 = 0x2000_0000;
const GENERIC_ALL: u32 = 0x1000_0000;
const FILE_FLAG_DELETE_ON_CLOSE: u32 = 0x0400_0000;

fn create_file(path: String, access: u32, disposition: u32, flags: u32) -> usize {
    let upper = path.to_ascii_uppercase();
    let tail = upper.rsplit('\\').next().unwrap_or(&upper).to_string();
    if tail == "CONOUT$" || tail == "CON" {
        return handles::insert(Obj::Std(1));
    }
    if tail == "CONIN$" {
        return handles::insert(Obj::Std(0));
    }
    if tail == "NUL" {
        return handles::insert(Obj::Null);
    }
    let unix = win_to_unix(&path);
    let read = access & (GENERIC_READ | GENERIC_ALL | GENERIC_EXECUTE | 0x1 | 0x20) != 0;
    let write = access & (GENERIC_WRITE | GENERIC_ALL | 0x2) != 0;
    let append = access & 0x4 != 0 && !write;
    let existed = unix.exists();

    if unix.is_dir() {
        return match File::open(&unix) {
            Ok(f) => handles::insert(Obj::File(Arc::new(f))),
            Err(e) => fail(io_error_code(&e), INVALID_HANDLE_VALUE),
        };
    }

    let mut o = OpenOptions::new();
    o.read(read || (!write && !append));
    if write {
        o.write(true);
    }
    if append {
        o.append(true);
    }
    match disposition {
        1 => {
            o.write(true).create_new(true);
        }
        2 => {
            o.write(true).create(true).truncate(true);
        }
        3 => {}
        4 => {
            if write || append {
                o.create(true);
            } else {
                o.write(true).create(true);
            }
        }
        5 => {
            o.write(true).truncate(true);
        }
        _ => return fail(ERROR_INVALID_PARAMETER, INVALID_HANDLE_VALUE),
    }
    match o.open(&unix) {
        Ok(f) => {
            let h = handles::insert(Obj::File(Arc::new(f)));
            if flags & FILE_FLAG_DELETE_ON_CLOSE != 0 {
                delete_on_close().lock().unwrap().insert(h, unix.clone());
            }
            nt::set_last_error(if existed && (disposition == 2 || disposition == 4) {
                ERROR_ALREADY_EXISTS
            } else {
                0
            });
            trace(|| format!("CreateFile({:?} -> {}) = 0x{:x}", path, unix.display(), h));
            h
        }
        Err(e) => {
            let mut code = io_error_code(&e);
            if disposition == 1 && existed {
                code = ERROR_FILE_EXISTS;
            } else if code == ERROR_FILE_NOT_FOUND && !unix.parent().is_none_or(|p| p.exists()) {
                code = ERROR_PATH_NOT_FOUND;
            }
            trace(|| format!("CreateFile({:?}) failed: error {}", path, code));
            fail(code, INVALID_HANDLE_VALUE)
        }
    }
}

extern "win64" fn create_file_a(
    name: *const c_char,
    access: u32,
    _share: u32,
    _sa: *mut c_void,
    disp: u32,
    flags: u32,
    _tmpl: usize,
) -> usize {
    if name.is_null() {
        return fail(ERROR_INVALID_PARAMETER, INVALID_HANDLE_VALUE);
    }
    create_file(unsafe { ansi_ptr_to_string(name) }, access, disp, flags)
}

extern "win64" fn create_file_w(
    name: *const u16,
    access: u32,
    _share: u32,
    _sa: *mut c_void,
    disp: u32,
    flags: u32,
    _tmpl: usize,
) -> usize {
    if name.is_null() {
        return fail(ERROR_INVALID_PARAMETER, INVALID_HANDLE_VALUE);
    }
    create_file(unsafe { wide_ptr_to_string(name) }, access, disp, flags)
}

extern "win64" fn create_file2(
    name: *const u16,
    access: u32,
    _share: u32,
    disp: u32,
    _params: *mut c_void,
) -> usize {
    create_file_w(name, access, 0, core::ptr::null_mut(), disp, 0, 0)
}

fn seek_from(dist: i64, method: u32) -> Option<SeekFrom> {
    match method {
        0 => Some(SeekFrom::Start(dist.max(0) as u64)),
        1 => Some(SeekFrom::Current(dist)),
        2 => Some(SeekFrom::End(dist)),
        _ => None,
    }
}

extern "win64" fn set_file_pointer(h: usize, dist: i32, high: *mut i32, method: u32) -> u32 {
    let d = if high.is_null() {
        dist as i64
    } else {
        ((unsafe { *high } as i64) << 32) | (dist as u32 as i64)
    };
    let Some(pos) = seek_from(d, method) else {
        return fail(ERROR_INVALID_PARAMETER, 0xFFFF_FFFF);
    };
    match seek_handle(h, pos) {
        Ok(p) => {
            unsafe { put(high, (p >> 32) as i32) };
            nt::set_last_error(0);
            p as u32
        }
        Err(e) => fail(e, 0xFFFF_FFFF),
    }
}

extern "win64" fn set_file_pointer_ex(h: usize, dist: i64, newpos: *mut i64, method: u32) -> i32 {
    let Some(pos) = seek_from(dist, method) else {
        return fail(ERROR_INVALID_PARAMETER, 0);
    };
    match seek_handle(h, pos) {
        Ok(p) => {
            unsafe { put(newpos, p as i64) };
            1
        }
        Err(e) => fail(e, 0),
    }
}

extern "win64" fn get_file_size(h: usize, high: *mut u32) -> u32 {
    match metadata_handle(h) {
        Ok(m) => {
            unsafe { put(high, (m.len() >> 32) as u32) };
            nt::set_last_error(0);
            m.len() as u32
        }
        Err(e) => fail(e, 0xFFFF_FFFF),
    }
}

extern "win64" fn get_file_size_ex(h: usize, out: *mut i64) -> i32 {
    match metadata_handle(h) {
        Ok(m) => {
            unsafe { put(out, m.len() as i64) };
            1
        }
        Err(e) => fail(e, 0),
    }
}

extern "win64" fn set_end_of_file(h: usize) -> i32 {
    let pos = match seek_handle(h, SeekFrom::Current(0)) {
        Ok(p) => p,
        Err(e) => return fail(e, 0),
    };
    match io_target(h) {
        Some(Target::File(f)) => match f.set_len(pos) {
            Ok(()) => 1,
            Err(e) => fail(io_error_code(&e), 0),
        },
        Some(Target::Fd(fd)) => match with_fd_file(fd, |f| f.set_len(pos)) {
            Ok(()) => 1,
            Err(e) => fail(io_error_code(&e), 0),
        },
        _ => fail(ERROR_INVALID_HANDLE, 0),
    }
}

extern "win64" fn flush_file_buffers(h: usize) -> i32 {
    if io_target(h).is_some() {
        1
    } else {
        fail(ERROR_INVALID_HANDLE, 0)
    }
}

fn attributes_of(path: &Path, m: &fs::Metadata) -> u32 {
    let mut a = if m.is_dir() {
        FILE_ATTRIBUTE_DIRECTORY
    } else {
        FILE_ATTRIBUTE_ARCHIVE
    };
    if m.permissions().mode() & 0o200 == 0 {
        a |= FILE_ATTRIBUTE_READONLY;
    }
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    if name.starts_with('.') && name != "." && name != ".." {
        a |= FILE_ATTRIBUTE_HIDDEN;
    }
    a
}

fn times_of(m: &fs::Metadata) -> (u64, u64, u64) {
    let w = m.modified().map(filetime_from_system).unwrap_or(0);
    let a = m.accessed().map(filetime_from_system).unwrap_or(w);
    let c = m.created().map(filetime_from_system).unwrap_or(w);
    (c, a, w)
}

extern "win64" fn get_file_information_by_handle(h: usize, info: *mut u8) -> i32 {
    let m = match metadata_handle(h) {
        Ok(m) => m,
        Err(e) => return fail(e, 0),
    };
    let (c, a, w) = times_of(&m);
    unsafe {
        put(
            info as *mut u32,
            if m.is_dir() {
                FILE_ATTRIBUTE_DIRECTORY
            } else {
                FILE_ATTRIBUTE_ARCHIVE
            },
        );
        put(info.add(4) as *mut u64, c);
        put(info.add(12) as *mut u64, a);
        put(info.add(20) as *mut u64, w);
        put(info.add(28) as *mut u32, m.dev() as u32);
        put(info.add(32) as *mut u32, (m.len() >> 32) as u32);
        put(info.add(36) as *mut u32, m.len() as u32);
        put(info.add(40) as *mut u32, m.nlink() as u32);
        put(info.add(44) as *mut u32, (m.ino() >> 32) as u32);
        put(info.add(48) as *mut u32, m.ino() as u32);
    }
    1
}

extern "win64" fn get_file_information_by_handle_ex(
    h: usize,
    class: u32,
    buf: *mut u8,
    size: u32,
) -> i32 {
    let m = match metadata_handle(h) {
        Ok(m) => m,
        Err(e) => return fail(e, 0),
    };
    let (c, a, w) = times_of(&m);
    unsafe {
        match class {
            0 if size >= 40 => {
                put(buf as *mut u64, c);
                put(buf.add(8) as *mut u64, a);
                put(buf.add(16) as *mut u64, w);
                put(buf.add(24) as *mut u64, w);
                put(
                    buf.add(32) as *mut u32,
                    if m.is_dir() {
                        FILE_ATTRIBUTE_DIRECTORY
                    } else {
                        FILE_ATTRIBUTE_ARCHIVE
                    },
                );
                1
            }
            1 if size >= 24 => {
                put(buf as *mut u64, m.blocks() * 512);
                put(buf.add(8) as *mut u64, m.len());
                put(buf.add(16) as *mut u32, m.nlink() as u32);
                put(buf.add(20), 0u8);
                put(buf.add(21), m.is_dir() as u8);
                1
            }
            _ => fail(ERROR_INVALID_PARAMETER, 0),
        }
    }
}

extern "win64" fn set_file_information_by_handle(
    h: usize,
    class: u32,
    buf: *const u8,
    _size: u32,
) -> i32 {
    match class {
        4 => {
            // FileDispositionInfo: delete when closed
            if unsafe { *buf } != 0 {
                if let Some(p) = handle_path(h) {
                    delete_on_close().lock().unwrap().insert(h, p);
                }
            }
            1
        }
        6 => match io_target(h) {
            Some(Target::File(f)) => {
                let len = unsafe { core::ptr::read_unaligned(buf as *const u64) };
                match f.set_len(len) {
                    Ok(()) => 1,
                    Err(e) => fail(io_error_code(&e), 0),
                }
            }
            _ => fail(ERROR_INVALID_HANDLE, 0),
        },
        _ => 1,
    }
}

fn handle_path(h: usize) -> Option<PathBuf> {
    match io_target(h)? {
        Target::File(f) => fs::read_link(format!("/proc/self/fd/{}", f.as_raw_fd())).ok(),
        Target::Fd(fd) => fs::read_link(format!("/proc/self/fd/{}", fd)).ok(),
        Target::Null => None,
    }
}

extern "win64" fn get_file_time(h: usize, c: *mut u64, a: *mut u64, w: *mut u64) -> i32 {
    match metadata_handle(h) {
        Ok(m) => {
            let (ct, at, wt) = times_of(&m);
            unsafe {
                put(c, ct);
                put(a, at);
                put(w, wt);
            }
            1
        }
        Err(e) => fail(e, 0),
    }
}

extern "win64" fn set_file_time(_h: usize, _c: *const u64, _a: *const u64, _w: *const u64) -> i32 {
    1
}

fn file_attributes(path: String) -> u32 {
    let unix = win_to_unix(&path);
    match fs::metadata(&unix) {
        Ok(m) => attributes_of(&unix, &m),
        Err(e) => fail(io_error_code(&e), INVALID_FILE_ATTRIBUTES),
    }
}

extern "win64" fn get_file_attributes_a(name: *const c_char) -> u32 {
    file_attributes(unsafe { ansi_ptr_to_string(name) })
}

extern "win64" fn get_file_attributes_w(name: *const u16) -> u32 {
    file_attributes(unsafe { wide_ptr_to_string(name) })
}

fn file_attributes_ex(path: String, data: *mut u8) -> i32 {
    let unix = win_to_unix(&path);
    match fs::metadata(&unix) {
        Ok(m) => {
            let (c, a, w) = times_of(&m);
            unsafe {
                put(data as *mut u32, attributes_of(&unix, &m));
                put(data.add(4) as *mut u64, c);
                put(data.add(12) as *mut u64, a);
                put(data.add(20) as *mut u64, w);
                put(data.add(28) as *mut u32, (m.len() >> 32) as u32);
                put(data.add(32) as *mut u32, m.len() as u32);
            }
            1
        }
        Err(e) => fail(io_error_code(&e), 0),
    }
}

extern "win64" fn get_file_attributes_ex_a(name: *const c_char, _level: u32, data: *mut u8) -> i32 {
    file_attributes_ex(unsafe { ansi_ptr_to_string(name) }, data)
}

extern "win64" fn get_file_attributes_ex_w(name: *const u16, _level: u32, data: *mut u8) -> i32 {
    file_attributes_ex(unsafe { wide_ptr_to_string(name) }, data)
}

fn set_attributes(path: String, attrs: u32) -> i32 {
    let unix = win_to_unix(&path);
    match fs::metadata(&unix) {
        Ok(m) => {
            let mut perm = m.permissions();
            let mode = perm.mode();
            perm.set_mode(if attrs & FILE_ATTRIBUTE_READONLY != 0 {
                mode & !0o222
            } else {
                mode | 0o200
            });
            let _ = fs::set_permissions(&unix, perm);
            1
        }
        Err(e) => fail(io_error_code(&e), 0),
    }
}

extern "win64" fn set_file_attributes_a(name: *const c_char, attrs: u32) -> i32 {
    set_attributes(unsafe { ansi_ptr_to_string(name) }, attrs)
}

extern "win64" fn set_file_attributes_w(name: *const u16, attrs: u32) -> i32 {
    set_attributes(unsafe { wide_ptr_to_string(name) }, attrs)
}

fn result_io(r: std::io::Result<()>) -> i32 {
    match r {
        Ok(()) => 1,
        Err(e) => fail(io_error_code(&e), 0),
    }
}

extern "win64" fn delete_file_a(name: *const c_char) -> i32 {
    result_io(fs::remove_file(win_to_unix(&unsafe {
        ansi_ptr_to_string(name)
    })))
}

extern "win64" fn delete_file_w(name: *const u16) -> i32 {
    result_io(fs::remove_file(win_to_unix(&unsafe {
        wide_ptr_to_string(name)
    })))
}

fn copy_file(src: String, dst: String, fail_if_exists: bool) -> i32 {
    let (s, d) = (win_to_unix(&src), win_to_unix(&dst));
    if fail_if_exists && d.exists() {
        return fail(ERROR_FILE_EXISTS, 0);
    }
    result_io(fs::copy(&s, &d).map(|_| ()))
}

extern "win64" fn copy_file_a(src: *const c_char, dst: *const c_char, fail_if_exists: i32) -> i32 {
    copy_file(
        unsafe { ansi_ptr_to_string(src) },
        unsafe { ansi_ptr_to_string(dst) },
        fail_if_exists != 0,
    )
}

extern "win64" fn copy_file_w(src: *const u16, dst: *const u16, fail_if_exists: i32) -> i32 {
    copy_file(
        unsafe { wide_ptr_to_string(src) },
        unsafe { wide_ptr_to_string(dst) },
        fail_if_exists != 0,
    )
}

extern "win64" fn copy_file_ex_w(
    src: *const u16,
    dst: *const u16,
    _p: usize,
    _d: usize,
    _c: *mut i32,
    flags: u32,
) -> i32 {
    copy_file_w(src, dst, (flags & 1) as i32)
}

fn move_file(src: String, dst: Option<String>, flags: u32) -> i32 {
    let s = win_to_unix(&src);
    let Some(dst) = dst else {
        return 1; // delete-after-reboot requests are accepted and ignored
    };
    let d = win_to_unix(&dst);
    if flags & 1 == 0 && d.exists() {
        return fail(ERROR_ALREADY_EXISTS, 0);
    }
    match fs::rename(&s, &d) {
        Ok(()) => 1,
        Err(e) if e.raw_os_error() == Some(18) => {
            // EXDEV: copy across file systems, then remove the source
            result_io(fs::copy(&s, &d).and_then(|_| fs::remove_file(&s)))
        }
        Err(e) => fail(io_error_code(&e), 0),
    }
}

extern "win64" fn move_file_a(src: *const c_char, dst: *const c_char) -> i32 {
    move_file(unsafe { ansi_ptr_to_string(src) }, opt_a(dst), 0)
}

extern "win64" fn move_file_w(src: *const u16, dst: *const u16) -> i32 {
    move_file(unsafe { wide_ptr_to_string(src) }, opt_w(dst), 0)
}

extern "win64" fn move_file_ex_a(src: *const c_char, dst: *const c_char, flags: u32) -> i32 {
    move_file(unsafe { ansi_ptr_to_string(src) }, opt_a(dst), flags)
}

extern "win64" fn move_file_ex_w(src: *const u16, dst: *const u16, flags: u32) -> i32 {
    move_file(unsafe { wide_ptr_to_string(src) }, opt_w(dst), flags)
}

fn create_dir(path: String) -> i32 {
    let unix = win_to_unix(&path);
    match fs::create_dir(&unix) {
        Ok(()) => 1,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => fail(ERROR_ALREADY_EXISTS, 0),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => fail(ERROR_PATH_NOT_FOUND, 0),
        Err(e) => fail(io_error_code(&e), 0),
    }
}

extern "win64" fn create_directory_a(name: *const c_char, _sa: *mut c_void) -> i32 {
    create_dir(unsafe { ansi_ptr_to_string(name) })
}

extern "win64" fn create_directory_w(name: *const u16, _sa: *mut c_void) -> i32 {
    create_dir(unsafe { wide_ptr_to_string(name) })
}

extern "win64" fn remove_directory_a(name: *const c_char) -> i32 {
    result_io(fs::remove_dir(win_to_unix(&unsafe {
        ansi_ptr_to_string(name)
    })))
}

extern "win64" fn remove_directory_w(name: *const u16) -> i32 {
    result_io(fs::remove_dir(win_to_unix(&unsafe {
        wide_ptr_to_string(name)
    })))
}

extern "win64" fn get_current_directory_a(len: u32, buf: *mut c_char) -> u32 {
    unsafe { copy_out_ansi(&winpath::current_dir_win(), buf, len) }
}

extern "win64" fn get_current_directory_w(len: u32, buf: *mut u16) -> u32 {
    unsafe { copy_out_wide(&winpath::current_dir_win(), buf, len) }
}

fn set_cwd(path: String) -> i32 {
    result_io(std::env::set_current_dir(win_to_unix(&path)))
}

extern "win64" fn set_current_directory_a(name: *const c_char) -> i32 {
    set_cwd(unsafe { ansi_ptr_to_string(name) })
}

extern "win64" fn set_current_directory_w(name: *const u16) -> i32 {
    set_cwd(unsafe { wide_ptr_to_string(name) })
}

/// Absolute, normalized Windows form of `name` (GetFullPathName semantics).
pub fn full_path_name(name: &str) -> String {
    let cwd = winpath::current_dir_win();
    let n = name.replace('/', "\\");
    let joined = if n.len() >= 2 && n.as_bytes()[1] == b':' {
        if n.len() == 2 {
            format!("{}\\", n)
        } else if n.as_bytes()[2] != b'\\' {
            format!("{}\\{}", &n[..2], &n[2..])
        } else {
            n.clone()
        }
    } else if n.starts_with("\\\\") {
        return n;
    } else if n.starts_with('\\') {
        format!("{}{}", &cwd[..2], n)
    } else {
        format!("{}\\{}", cwd.trim_end_matches('\\'), n)
    };
    let (drive, rest) = joined.split_at(2);
    let mut parts: Vec<&str> = Vec::new();
    for comp in rest.split('\\') {
        match comp {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            c => parts.push(c),
        }
    }
    let mut out = format!("{}\\{}", drive, parts.join("\\"));
    if n.ends_with('\\') && !out.ends_with('\\') {
        out.push('\\');
    }
    out
}

extern "win64" fn get_full_path_name_a(
    name: *const c_char,
    len: u32,
    buf: *mut c_char,
    file_part: *mut *mut c_char,
) -> u32 {
    let full = full_path_name(&unsafe { ansi_ptr_to_string(name) });
    let n = unsafe { copy_out_ansi(&full, buf, len) };
    if n < len && !file_part.is_null() {
        let idx = full.rfind('\\').map(|i| i + 1).unwrap_or(0);
        unsafe {
            *file_part = if idx < full.len() {
                buf.add(idx)
            } else {
                core::ptr::null_mut()
            }
        };
    }
    n
}

extern "win64" fn get_full_path_name_w(
    name: *const u16,
    len: u32,
    buf: *mut u16,
    file_part: *mut *mut u16,
) -> u32 {
    let full = full_path_name(&unsafe { wide_ptr_to_string(name) });
    let n = unsafe { copy_out_wide(&full, buf, len) };
    if n < len && !file_part.is_null() {
        let units: Vec<u16> = full.encode_utf16().collect();
        let idx = units
            .iter()
            .rposition(|c| *c == b'\\' as u16)
            .map(|i| i + 1)
            .unwrap_or(0);
        unsafe {
            *file_part = if idx < units.len() {
                buf.add(idx)
            } else {
                core::ptr::null_mut()
            }
        };
    }
    n
}

extern "win64" fn copy_path_a(src: *const c_char, dst: *mut c_char, len: u32) -> u32 {
    unsafe { copy_out_ansi(&ansi_ptr_to_string(src), dst, len) }
}

extern "win64" fn copy_path_w(src: *const u16, dst: *mut u16, len: u32) -> u32 {
    unsafe { copy_out_wide(&wide_ptr_to_string(src), dst, len) }
}

fn temp_dir_win() -> String {
    let t = std::env::var("TMPDIR").unwrap_or_else(|_| "/tmp".into());
    let mut s = unix_to_win(Path::new(&t));
    if !s.ends_with('\\') {
        s.push('\\');
    }
    s
}

extern "win64" fn get_temp_path_a(len: u32, buf: *mut c_char) -> u32 {
    unsafe { copy_out_ansi(&temp_dir_win(), buf, len) }
}

extern "win64" fn get_temp_path_w(len: u32, buf: *mut u16) -> u32 {
    unsafe { copy_out_wide(&temp_dir_win(), buf, len) }
}

fn temp_file_name(dir: String, prefix: String, unique: u32) -> (String, u32) {
    let pre: String = prefix.chars().take(3).collect();
    let dir = dir.trim_end_matches('\\').to_string();
    if unique != 0 {
        return (format!("{}\\{}{:X}.tmp", dir, pre, unique & 0xFFFF), unique);
    }
    let mut n = (std::process::id() ^ kernel_tick()) & 0xFFFF;
    loop {
        n = (n + 1) & 0xFFFF;
        if n == 0 {
            continue;
        }
        let name = format!("{}\\{}{:X}.tmp", dir, pre, n);
        let unix = win_to_unix(&name);
        if OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&unix)
            .is_ok()
        {
            return (name, n);
        }
    }
}

fn kernel_tick() -> u32 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0)
}

extern "win64" fn get_temp_file_name_a(
    dir: *const c_char,
    prefix: *const c_char,
    unique: u32,
    out: *mut c_char,
) -> u32 {
    let (name, n) = temp_file_name(
        unsafe { ansi_ptr_to_string(dir) },
        unsafe { ansi_ptr_to_string(prefix) },
        unique,
    );
    unsafe { copy_out_ansi(&name, out, 260) };
    n
}

extern "win64" fn get_temp_file_name_w(
    dir: *const u16,
    prefix: *const u16,
    unique: u32,
    out: *mut u16,
) -> u32 {
    let (name, n) = temp_file_name(
        unsafe { wide_ptr_to_string(dir) },
        unsafe { wide_ptr_to_string(prefix) },
        unique,
    );
    unsafe { copy_out_wide(&name, out, 260) };
    n
}

// ---------------------------------------------------------------------------
// FindFirstFile / FindNextFile
// ---------------------------------------------------------------------------

fn wildcard_match(pat: &[char], name: &[char]) -> bool {
    match (pat.first(), name.first()) {
        (None, None) => true,
        (Some('*'), _) => {
            wildcard_match(&pat[1..], name) || (!name.is_empty() && wildcard_match(pat, &name[1..]))
        }
        (Some('?'), Some(_)) => wildcard_match(&pat[1..], &name[1..]),
        (Some(p), Some(n)) => p == n && wildcard_match(&pat[1..], &name[1..]),
        _ => false,
    }
}

fn find_entries(pattern: &str) -> Vec<(String, PathBuf)> {
    let p = pattern.replace('/', "\\");
    let (dir, file_pat) = match p.rfind('\\') {
        Some(i) => (&p[..i + 1], &p[i + 1..]),
        None => ("", p.as_str()),
    };
    let dir_unix = if dir.is_empty() {
        std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
    } else {
        win_to_unix(dir)
    };
    let pat = if file_pat == "*.*" {
        "*".to_string()
    } else {
        file_pat.to_lowercase()
    };
    let pat_chars: Vec<char> = pat.chars().collect();
    let mut out = Vec::new();
    for special in [".", ".."] {
        if wildcard_match(&pat_chars, &special.chars().collect::<Vec<_>>()) {
            out.push((special.to_string(), dir_unix.join(special)));
        }
    }
    if let Ok(rd) = fs::read_dir(&dir_unix) {
        let mut names: Vec<(String, PathBuf)> = rd
            .flatten()
            .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
            .filter(|(n, _)| {
                wildcard_match(&pat_chars, &n.to_lowercase().chars().collect::<Vec<_>>())
            })
            .collect();
        names.sort_by_key(|a| a.0.to_lowercase());
        out.extend(names);
    }
    out
}

unsafe fn fill_find_data(p: *mut u8, name: &str, path: &Path, wide: bool) {
    let size = if wide { 592 } else { 320 };
    core::ptr::write_bytes(p, 0, size);
    if let Ok(m) = fs::metadata(path) {
        let (c, a, w) = times_of(&m);
        let mut attrs = attributes_of(path, &m);
        if name == "." || name == ".." {
            attrs = FILE_ATTRIBUTE_DIRECTORY;
        }
        put(
            p as *mut u32,
            if attrs == 0 {
                FILE_ATTRIBUTE_NORMAL
            } else {
                attrs
            },
        );
        put(p.add(4) as *mut u64, c);
        put(p.add(12) as *mut u64, a);
        put(p.add(20) as *mut u64, w);
        if !m.is_dir() {
            put(p.add(28) as *mut u32, (m.len() >> 32) as u32);
            put(p.add(32) as *mut u32, m.len() as u32);
        }
    }
    if wide {
        copy_out_wide(name, p.add(44) as *mut u16, 260);
    } else {
        copy_out_ansi(name, p.add(44) as *mut c_char, 260);
    }
}

fn find_first(pattern: String, data: *mut u8, wide: bool) -> usize {
    let entries = find_entries(&pattern);
    if entries.is_empty() {
        return fail(ERROR_FILE_NOT_FOUND, INVALID_HANDLE_VALUE);
    }
    unsafe { fill_find_data(data, &entries[0].0, &entries[0].1, wide) };
    handles::insert(Obj::Find(FindState { entries, pos: 1 }))
}

fn find_next(h: usize, data: *mut u8, wide: bool) -> i32 {
    let next = handles::with(h, |o| match o {
        Obj::Find(st) => {
            let e = st.entries.get(st.pos).cloned();
            st.pos += 1;
            Some(e)
        }
        _ => None,
    })
    .flatten();
    match next {
        Some(Some((name, path))) => {
            unsafe { fill_find_data(data, &name, &path, wide) };
            1
        }
        Some(None) => fail(ERROR_NO_MORE_FILES, 0),
        None => fail(ERROR_INVALID_HANDLE, 0),
    }
}

extern "win64" fn find_first_file_a(pattern: *const c_char, data: *mut u8) -> usize {
    find_first(unsafe { ansi_ptr_to_string(pattern) }, data, false)
}

extern "win64" fn find_first_file_w(pattern: *const u16, data: *mut u8) -> usize {
    find_first(unsafe { wide_ptr_to_string(pattern) }, data, true)
}

extern "win64" fn find_first_file_ex_a(
    pattern: *const c_char,
    _lvl: u32,
    data: *mut u8,
    _op: u32,
    _f: *mut c_void,
    _fl: u32,
) -> usize {
    find_first_file_a(pattern, data)
}

extern "win64" fn find_first_file_ex_w(
    pattern: *const u16,
    _lvl: u32,
    data: *mut u8,
    _op: u32,
    _f: *mut c_void,
    _fl: u32,
) -> usize {
    find_first_file_w(pattern, data)
}

extern "win64" fn find_next_file_a(h: usize, data: *mut u8) -> i32 {
    find_next(h, data, false)
}

extern "win64" fn find_next_file_w(h: usize, data: *mut u8) -> i32 {
    find_next(h, data, true)
}

extern "win64" fn find_close(h: usize) -> i32 {
    match handles::remove(h) {
        Some(_) => 1,
        None => fail(ERROR_INVALID_HANDLE, 0),
    }
}

// ---------------------------------------------------------------------------
// Drives & volumes
// ---------------------------------------------------------------------------

fn drive_letter_of(root: &str) -> Option<char> {
    let c = root.chars().next()?;
    if root.len() >= 2 && root.as_bytes()[1] == b':' {
        Some(c.to_ascii_uppercase())
    } else {
        None
    }
}

fn drive_type(root: Option<String>) -> u32 {
    let letter = root
        .as_deref()
        .and_then(drive_letter_of)
        .unwrap_or_else(|| winpath::current_dir_win().chars().next().unwrap_or('Z'));
    if winpath::drive_root(letter).is_some() {
        3 // DRIVE_FIXED
    } else {
        1 // DRIVE_NO_ROOT_DIR
    }
}

extern "win64" fn get_drive_type_a(root: *const c_char) -> u32 {
    drive_type(opt_a(root))
}

extern "win64" fn get_drive_type_w(root: *const u16) -> u32 {
    drive_type(opt_w(root))
}

fn mapped_drives() -> Vec<char> {
    ('A'..='Z')
        .filter(|c| winpath::drive_root(*c).is_some())
        .collect()
}

extern "win64" fn get_logical_drives() -> u32 {
    mapped_drives()
        .iter()
        .fold(0, |m, c| m | 1 << (*c as u32 - 'A' as u32))
}

fn drive_strings() -> String {
    mapped_drives()
        .iter()
        .map(|c| format!("{}:\\\0", c))
        .collect()
}

extern "win64" fn get_logical_drive_strings_a(len: u32, buf: *mut c_char) -> u32 {
    let s = drive_strings();
    if buf.is_null() || s.len() as u32 + 1 > len {
        return s.len() as u32 + 1;
    }
    unsafe {
        core::ptr::copy_nonoverlapping(s.as_ptr() as *const c_char, buf, s.len());
        *buf.add(s.len()) = 0;
    }
    s.len() as u32
}

extern "win64" fn get_logical_drive_strings_w(len: u32, buf: *mut u16) -> u32 {
    let w: Vec<u16> = drive_strings().encode_utf16().collect();
    if buf.is_null() || w.len() as u32 + 1 > len {
        return w.len() as u32 + 1;
    }
    unsafe {
        core::ptr::copy_nonoverlapping(w.as_ptr(), buf, w.len());
        *buf.add(w.len()) = 0;
    }
    w.len() as u32
}

fn disk_space(root: Option<String>) -> (u64, u64, u64) {
    let unix = root
        .map(|r| win_to_unix(&r))
        .unwrap_or_else(|| PathBuf::from("."));
    let c = std::ffi::CString::new(unix.to_string_lossy().as_bytes()).unwrap_or_default();
    let mut st: sys::Statvfs = unsafe { core::mem::zeroed() };
    if unsafe { sys::statvfs(c.as_ptr(), &mut st) } != 0 {
        return (1 << 36, 1 << 37, 1 << 36);
    }
    let bs = st.f_frsize.max(1);
    (st.f_bavail * bs, st.f_blocks * bs, st.f_bfree * bs)
}

fn disk_free(
    root: Option<String>,
    spc: *mut u32,
    bps: *mut u32,
    free: *mut u32,
    total: *mut u32,
) -> i32 {
    let (avail, tot, _) = disk_space(root);
    let cluster = 4096u64;
    unsafe {
        put(spc, 8);
        put(bps, 512);
        put(free, (avail / cluster).min(u32::MAX as u64) as u32);
        put(total, (tot / cluster).min(u32::MAX as u64) as u32);
    }
    1
}

extern "win64" fn get_disk_free_space_a(
    root: *const c_char,
    spc: *mut u32,
    bps: *mut u32,
    f: *mut u32,
    t: *mut u32,
) -> i32 {
    disk_free(opt_a(root), spc, bps, f, t)
}

extern "win64" fn get_disk_free_space_w(
    root: *const u16,
    spc: *mut u32,
    bps: *mut u32,
    f: *mut u32,
    t: *mut u32,
) -> i32 {
    disk_free(opt_w(root), spc, bps, f, t)
}

fn disk_free_ex(root: Option<String>, avail: *mut u64, total: *mut u64, free: *mut u64) -> i32 {
    let (a, t, f) = disk_space(root);
    unsafe {
        put(avail, a);
        put(total, t);
        put(free, f);
    }
    1
}

extern "win64" fn get_disk_free_space_ex_a(
    root: *const c_char,
    a: *mut u64,
    t: *mut u64,
    f: *mut u64,
) -> i32 {
    disk_free_ex(opt_a(root), a, t, f)
}

extern "win64" fn get_disk_free_space_ex_w(
    root: *const u16,
    a: *mut u64,
    t: *mut u64,
    f: *mut u64,
) -> i32 {
    disk_free_ex(opt_w(root), a, t, f)
}

extern "win64" fn get_volume_information_w(
    _root: *const u16,
    name: *mut u16,
    name_len: u32,
    serial: *mut u32,
    max_comp: *mut u32,
    flags: *mut u32,
    fs_name: *mut u16,
    fs_len: u32,
) -> i32 {
    unsafe {
        if !name.is_null() {
            copy_out_wide("SEAL", name, name_len);
        }
        put(serial, 0x5EA1_0001);
        put(max_comp, 255);
        put(flags, 0x3);
        if !fs_name.is_null() {
            copy_out_wide("NTFS", fs_name, fs_len);
        }
    }
    1
}

extern "win64" fn get_volume_information_a(
    _root: *const c_char,
    name: *mut c_char,
    name_len: u32,
    serial: *mut u32,
    max_comp: *mut u32,
    flags: *mut u32,
    fs_name: *mut c_char,
    fs_len: u32,
) -> i32 {
    unsafe {
        if !name.is_null() {
            copy_out_ansi("SEAL", name, name_len);
        }
        put(serial, 0x5EA1_0001);
        put(max_comp, 255);
        put(flags, 0x3);
        if !fs_name.is_null() {
            copy_out_ansi("NTFS", fs_name, fs_len);
        }
    }
    1
}

extern "win64" fn lock_file(_h: usize, _a: u32, _b: u32, _c: u32, _d: u32) -> i32 {
    1
}

extern "win64" fn lock_file_ex(
    _h: usize,
    _f: u32,
    _r: u32,
    _l: u32,
    _hi: u32,
    _ov: *mut c_void,
) -> i32 {
    1
}

// ---------------------------------------------------------------------------
// File mappings (CreateFileMapping / MapViewOfFile)
// ---------------------------------------------------------------------------

/// Mapped views: base address -> length (for UnmapViewOfFile / FlushViewOfFile).
fn views() -> &'static Mutex<HashMap<usize, usize>> {
    static V: OnceLock<Mutex<HashMap<usize, usize>>> = OnceLock::new();
    V.get_or_init(|| Mutex::new(HashMap::new()))
}

/// A named file mapping: backing file, size in bytes, page protection.
type NamedMapping = (Arc<File>, u64, u32);

fn named_mappings() -> &'static Mutex<HashMap<String, NamedMapping>> {
    static M: OnceLock<Mutex<HashMap<String, NamedMapping>>> = OnceLock::new();
    M.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Anonymous shared memory (pagefile-backed mappings) via memfd_create.
fn memfd(size: u64) -> Option<File> {
    let name = c"peloader-section";
    let fd = unsafe { sys::syscall(319, name.as_ptr(), 1 as std::os::raw::c_long) } as i32; // MFD_CLOEXEC
    if fd < 0 {
        return None;
    }
    let f = unsafe { File::from_raw_fd(fd) };
    f.set_len(size).ok()?;
    Some(f)
}

fn create_file_mapping(
    file: usize,
    protect: u32,
    size_high: u32,
    size_low: u32,
    name: Option<String>,
) -> usize {
    let size = ((size_high as u64) << 32) | size_low as u64;
    if let Some(n) = name.as_ref().filter(|n| !n.is_empty()) {
        if let Some((f, s, p)) = named_mappings().lock().unwrap().get(n).cloned() {
            nt::set_last_error(ERROR_ALREADY_EXISTS);
            return handles::insert(Obj::Mapping(Some(f), s, p));
        }
    }
    let (backing, len) = if file == INVALID_HANDLE_VALUE || file == 0 {
        if size == 0 {
            return fail(ERROR_INVALID_PARAMETER, 0);
        }
        match memfd(size) {
            Some(f) => (Arc::new(f), size),
            None => return fail(crate::kernel32::ERROR_NOT_ENOUGH_MEMORY, 0),
        }
    } else {
        let f = match io_target(file) {
            Some(Target::File(f)) => f,
            _ => return fail(ERROR_INVALID_HANDLE, 0),
        };
        let cur = f.metadata().map(|m| m.len()).unwrap_or(0);
        let writable = matches!(protect & 0xFF, 0x04 | 0x40);
        if size > cur && writable {
            let _ = f.set_len(size);
        }
        let len = if size == 0 {
            cur
        } else {
            size.max(if writable { size } else { cur })
        };
        if len == 0 {
            return fail(1006, 0); // ERROR_FILE_INVALID: empty file
        }
        (f, len)
    };
    if let Some(n) = name.filter(|n| !n.is_empty()) {
        named_mappings()
            .lock()
            .unwrap()
            .insert(n, (backing.clone(), len, protect));
    }
    nt::set_last_error(0);
    handles::insert(Obj::Mapping(Some(backing), len, protect))
}

extern "win64" fn create_file_mapping_a(
    file: usize,
    _sa: *mut c_void,
    protect: u32,
    hi: u32,
    lo: u32,
    name: *const c_char,
) -> usize {
    create_file_mapping(file, protect, hi, lo, opt_a(name))
}

extern "win64" fn create_file_mapping_w(
    file: usize,
    _sa: *mut c_void,
    protect: u32,
    hi: u32,
    lo: u32,
    name: *const u16,
) -> usize {
    create_file_mapping(file, protect, hi, lo, opt_w(name))
}

fn open_file_mapping(name: Option<String>) -> usize {
    let found = name.and_then(|n| named_mappings().lock().unwrap().get(&n).cloned());
    match found {
        Some((f, s, p)) => handles::insert(Obj::Mapping(Some(f), s, p)),
        None => fail(ERROR_FILE_NOT_FOUND, 0),
    }
}

extern "win64" fn open_file_mapping_a(_access: u32, _inherit: i32, name: *const c_char) -> usize {
    open_file_mapping(opt_a(name))
}

extern "win64" fn open_file_mapping_w(_access: u32, _inherit: i32, name: *const u16) -> usize {
    open_file_mapping(opt_w(name))
}

const FILE_MAP_COPY: u32 = 0x1;
const FILE_MAP_WRITE: u32 = 0x2;
const FILE_MAP_EXECUTE: u32 = 0x20;

fn map_view(
    mapping: usize,
    access: u32,
    off_hi: u32,
    off_lo: u32,
    size: usize,
    want: usize,
) -> *mut c_void {
    let info = handles::with(mapping, |o| match o {
        Obj::Mapping(Some(f), len, prot) => Some((f.clone(), *len, *prot)),
        _ => None,
    })
    .flatten();
    let Some((file, len, _prot)) = info else {
        return fail(ERROR_INVALID_HANDLE, core::ptr::null_mut());
    };
    let offset = ((off_hi as u64) << 32) | off_lo as u64;
    if offset >= len {
        return fail(ERROR_INVALID_PARAMETER, core::ptr::null_mut());
    }
    let view_len = if size == 0 {
        (len - offset) as usize
    } else {
        size
    };
    let mut prot = sys::PROT_READ;
    if access & (FILE_MAP_WRITE | FILE_MAP_COPY) != 0 {
        prot |= sys::PROT_WRITE;
    }
    if access & FILE_MAP_EXECUTE != 0 {
        prot |= sys::PROT_EXEC;
    }
    let flags = if access & FILE_MAP_COPY != 0 {
        sys::MAP_PRIVATE
    } else {
        0x01
    }; // MAP_SHARED
    let p = unsafe {
        sys::mmap(
            want as *mut c_void,
            view_len,
            prot,
            flags,
            file.as_raw_fd(),
            offset as isize,
        )
    };
    if p == sys::map_failed() {
        return fail(ERROR_ACCESS_DENIED_CODE, core::ptr::null_mut());
    }
    views().lock().unwrap().insert(p as usize, view_len);
    p
}

const ERROR_ACCESS_DENIED_CODE: u32 = 5;

extern "win64" fn map_view_of_file(
    mapping: usize,
    access: u32,
    hi: u32,
    lo: u32,
    size: usize,
) -> *mut c_void {
    map_view(mapping, access, hi, lo, size, 0)
}

extern "win64" fn map_view_of_file_ex(
    mapping: usize,
    access: u32,
    hi: u32,
    lo: u32,
    size: usize,
    base: usize,
) -> *mut c_void {
    map_view(mapping, access, hi, lo, size, base)
}

extern "win64" fn unmap_view_of_file(base: *const c_void) -> i32 {
    match views().lock().unwrap().remove(&(base as usize)) {
        Some(len) => (unsafe { sys::munmap(base as *mut c_void, len) } == 0) as i32,
        None => fail(ERROR_INVALID_PARAMETER, 0),
    }
}

extern "win64" fn flush_view_of_file(base: *const c_void, len: usize) -> i32 {
    let l = if len == 0 {
        views()
            .lock()
            .unwrap()
            .get(&(base as usize))
            .copied()
            .unwrap_or(0)
    } else {
        len
    };
    (unsafe { sys::msync(base as *mut c_void, l, 4) } == 0) as i32 // MS_SYNC
}

// ---------------------------------------------------------------------------
// Pipes
// ---------------------------------------------------------------------------

extern "win64" fn create_pipe(
    read: *mut usize,
    write: *mut usize,
    _sa: *mut c_void,
    _size: u32,
) -> i32 {
    let mut fds: [c_int; 2] = [0; 2];
    if unsafe { sys::pipe(fds.as_mut_ptr()) } != 0 {
        return fail(crate::kernel32::ERROR_NOT_ENOUGH_MEMORY, 0);
    }
    let r = unsafe { File::from_raw_fd(fds[0]) };
    let w = unsafe { File::from_raw_fd(fds[1]) };
    unsafe {
        put(read, handles::insert(Obj::File(Arc::new(r))));
        put(write, handles::insert(Obj::File(Arc::new(w))));
    }
    1
}

extern "win64" fn peek_named_pipe(
    h: usize,
    _buf: *mut u8,
    _size: u32,
    read: *mut u32,
    avail: *mut u32,
    left: *mut u32,
) -> i32 {
    let fd = match io_target(h) {
        Some(Target::Fd(fd)) => fd,
        Some(Target::File(f)) => f.as_raw_fd(),
        _ => return fail(ERROR_INVALID_HANDLE, 0),
    };
    let mut n: c_int = 0;
    unsafe {
        sys::ioctl(fd, 0x541B, &mut n as *mut c_int); // FIONREAD
        put(read, 0);
        put(avail, n.max(0) as u32);
        put(left, 0);
    }
    1
}

// ---------------------------------------------------------------------------
// Console
// ---------------------------------------------------------------------------

extern "win64" fn get_console_mode(h: usize, mode: *mut u32) -> i32 {
    match is_console(h) {
        Some(0) => {
            unsafe { put(mode, 0x1F7) };
            1
        }
        Some(_) => {
            unsafe { put(mode, 0x7) }; // processed output | wrap | virtual terminal
            1
        }
        None => fail(ERROR_INVALID_HANDLE, 0),
    }
}

extern "win64" fn set_console_mode(h: usize, _mode: u32) -> i32 {
    if is_console(h).is_some() {
        1
    } else {
        fail(ERROR_INVALID_HANDLE, 0)
    }
}

extern "win64" fn verify_console_io_handle(h: usize) -> i32 {
    is_console(h).is_some() as i32
}

extern "win64" fn write_console_a(
    h: usize,
    buf: *const u8,
    len: u32,
    written: *mut u32,
    _r: *mut c_void,
) -> i32 {
    write_file(h, buf, len, written, core::ptr::null_mut())
}

extern "win64" fn write_console_w(
    h: usize,
    buf: *const u16,
    len: u32,
    written: *mut u32,
    _r: *mut c_void,
) -> i32 {
    if buf.is_null() {
        return fail(ERROR_INVALID_PARAMETER, 0);
    }
    let s = String::from_utf16_lossy(unsafe { core::slice::from_raw_parts(buf, len as usize) });
    match write_handle(h, s.as_bytes()) {
        Ok(_) => {
            unsafe { put(written, len) };
            1
        }
        Err(e) => fail(e, 0),
    }
}

/// Reads one cooked console line, translating "\n" to "\r\n" like the Windows console.
fn read_console_line(h: usize, max: usize) -> Result<Vec<u8>, u32> {
    let mut line = Vec::new();
    let mut byte = [0u8; 1];
    while line.len() + 2 <= max.max(2) {
        match read_handle(h, &mut byte)? {
            0 => break,
            _ => {
                if byte[0] == b'\n' {
                    line.extend_from_slice(b"\r\n");
                    break;
                }
                line.push(byte[0]);
            }
        }
    }
    Ok(line)
}

extern "win64" fn read_console_a(
    h: usize,
    buf: *mut u8,
    len: u32,
    read: *mut u32,
    _ctl: *mut c_void,
) -> i32 {
    match read_console_line(h, len as usize) {
        Ok(line) => {
            let n = line.len().min(len as usize);
            unsafe {
                core::ptr::copy_nonoverlapping(line.as_ptr(), buf, n);
                put(read, n as u32);
            }
            1
        }
        Err(e) => fail(e, 0),
    }
}

extern "win64" fn read_console_w(
    h: usize,
    buf: *mut u16,
    len: u32,
    read: *mut u32,
    _ctl: *mut c_void,
) -> i32 {
    match read_console_line(h, len as usize) {
        Ok(line) => {
            let w: Vec<u16> = String::from_utf8_lossy(&line).encode_utf16().collect();
            let n = w.len().min(len as usize);
            unsafe {
                core::ptr::copy_nonoverlapping(w.as_ptr(), buf, n);
                put(read, n as u32);
            }
            1
        }
        Err(e) => fail(e, 0),
    }
}

extern "win64" fn get_number_of_console_input_events(_h: usize, n: *mut u32) -> i32 {
    unsafe { put(n, 0) };
    1
}

extern "win64" fn peek_console_input(_h: usize, _buf: *mut u8, _len: u32, read: *mut u32) -> i32 {
    unsafe { put(read, 0) };
    1
}

extern "win64" fn read_console_input(h: usize, buf: *mut u8, len: u32, read: *mut u32) -> i32 {
    if buf.is_null() || len == 0 {
        return fail(ERROR_INVALID_PARAMETER, 0);
    }
    let mut b = [0u8; 1];
    let n = read_handle(h, &mut b).unwrap_or(0);
    unsafe {
        core::ptr::write_bytes(buf, 0, 20);
        if n == 1 {
            put(buf as *mut u16, 1); // KEY_EVENT
            put(buf.add(4) as *mut i32, 1); // bKeyDown
            put(buf.add(8) as *mut u16, 1); // wRepeatCount
            let ch = if b[0] == b'\n' { b'\r' } else { b[0] };
            put(buf.add(10) as *mut u16, ch.to_ascii_uppercase() as u16);
            put(buf.add(14) as *mut u16, ch as u16);
        }
        put(read, n as u32);
    }
    1
}

fn console_size() -> (u16, u16) {
    let mut ws = sys::WinSize::default();
    unsafe {
        if sys::ioctl(1, sys::TIOCGWINSZ, &mut ws as *mut sys::WinSize) == 0 && ws.ws_col > 0 {
            return (ws.ws_col, ws.ws_row);
        }
    }
    (80, 25)
}

extern "win64" fn get_console_screen_buffer_info(h: usize, info: *mut u8) -> i32 {
    if is_console(h).is_none() {
        return fail(ERROR_INVALID_HANDLE, 0);
    }
    let (cols, rows) = console_size();
    unsafe {
        core::ptr::write_bytes(info, 0, 22);
        put(info as *mut u16, cols);
        put(info.add(2) as *mut u16, rows);
        put(info.add(8) as *mut u16, 7);
        put(info.add(14) as *mut u16, cols - 1);
        put(info.add(16) as *mut u16, rows - 1);
        put(info.add(18) as *mut u16, cols);
        put(info.add(20) as *mut u16, rows);
    }
    1
}

fn console_escape(h: usize, seq: &str) {
    if is_console(h).is_some() {
        let _ = write_handle(h, seq.as_bytes());
    }
}

extern "win64" fn set_console_text_attribute(h: usize, attr: u16) -> i32 {
    let rgb = |b: u16| -> u16 {
        (if b & 4 != 0 { 1 } else { 0 })
            | (if b & 2 != 0 { 2 } else { 0 })
            | (if b & 1 != 0 { 4 } else { 0 })
    };
    let fg = rgb(attr & 7) + if attr & 8 != 0 { 90 } else { 30 };
    let bg = rgb((attr >> 4) & 7) + if attr & 0x80 != 0 { 100 } else { 40 };
    console_escape(h, &format!("\x1b[0;{};{}m", fg, bg));
    1
}

extern "win64" fn set_console_cursor_position(h: usize, coord: u32) -> i32 {
    let x = coord & 0xFFFF;
    let y = coord >> 16;
    console_escape(h, &format!("\x1b[{};{}H", y + 1, x + 1));
    1
}

extern "win64" fn fill_console_output_character(
    h: usize,
    ch: u16,
    len: u32,
    coord: u32,
    written: *mut u32,
) -> i32 {
    let (cols, rows) = console_size();
    if ch == b' ' as u16 && coord == 0 && len >= cols as u32 * rows as u32 {
        console_escape(h, "\x1b[2J\x1b[H");
    }
    unsafe { put(written, len) };
    1
}

extern "win64" fn fill_console_output_attribute(
    _h: usize,
    _attr: u16,
    len: u32,
    _coord: u32,
    written: *mut u32,
) -> i32 {
    unsafe { put(written, len) };
    1
}

extern "win64" fn set_console_title_a(title: *const c_char) -> i32 {
    console_escape(
        handles::std_handle(1),
        &format!("\x1b]0;{}\x07", unsafe { ansi_ptr_to_string(title) }),
    );
    1
}

extern "win64" fn set_console_title_w(title: *const u16) -> i32 {
    console_escape(
        handles::std_handle(1),
        &format!("\x1b]0;{}\x07", unsafe { wide_ptr_to_string(title) }),
    );
    1
}

extern "win64" fn get_console_title_a(buf: *mut c_char, len: u32) -> u32 {
    unsafe { copy_out_ansi("peloader", buf, len) }
}

extern "win64" fn get_console_title_w(buf: *mut u16, len: u32) -> u32 {
    unsafe { copy_out_wide("peloader", buf, len) }
}

extern "win64" fn get_console_cursor_info(_h: usize, info: *mut u8) -> i32 {
    unsafe {
        put(info as *mut u32, 25);
        put(info.add(4) as *mut i32, 1);
    }
    1
}

extern "win64" fn set_console_cursor_info(h: usize, info: *const u8) -> i32 {
    let visible = unsafe { core::ptr::read_unaligned(info.add(4) as *const i32) } != 0;
    console_escape(h, if visible { "\x1b[?25h" } else { "\x1b[?25l" });
    1
}

extern "win64" fn get_console_cp() -> u32 {
    65001
}

extern "win64" fn ok_bool() -> i32 {
    1
}

// ---------------------------------------------------------------------------
// Child processes
// ---------------------------------------------------------------------------

fn is_pe_file(p: &Path) -> bool {
    let mut f = match File::open(p) {
        Ok(f) => f,
        Err(_) => return false,
    };
    let mut mz = [0u8; 2];
    f.read_exact(&mut mz).is_ok() && &mz == b"MZ"
}

fn resolve_program(program: &str) -> Option<PathBuf> {
    let has_dir = program.contains(['\\', '/', ':']);
    let mut candidates: Vec<String> = vec![program.to_string()];
    if Path::new(program).extension().is_none() {
        candidates.push(format!("{}.exe", program));
    }
    for c in &candidates {
        let p = win_to_unix(c);
        if p.is_file() {
            return Some(p);
        }
        if !has_dir {
            let mut dirs: Vec<PathBuf> = Vec::new();
            if let Some(d) = loader::main_exe_dir() {
                dirs.push(d);
            }
            dirs.push(std::env::current_dir().unwrap_or_default());
            dirs.push(winpath::system32_dir());
            if let Some(path) = std::env::var_os("PATH") {
                dirs.extend(std::env::split_paths(&path));
            }
            for d in dirs {
                let p = d.join(c);
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    }
    None
}

fn stdio_for(h: usize) -> Stdio {
    match io_target(h) {
        Some(Target::File(f)) => f.try_clone().map(Stdio::from).unwrap_or(Stdio::inherit()),
        Some(Target::Null) => Stdio::null(),
        _ => Stdio::inherit(),
    }
}

unsafe fn parse_env_block(env: *const c_void, unicode: bool) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if unicode {
        let mut p = env as *const u16;
        loop {
            let s = wide_ptr_to_string(p);
            if s.is_empty() {
                break;
            }
            p = p.add(s.encode_utf16().count() + 1);
            if let Some((k, v)) = s.split_once('=') {
                if !k.is_empty() {
                    out.push((k.to_string(), v.to_string()));
                }
            }
        }
    } else {
        let mut p = env as *const c_char;
        loop {
            let s = ansi_ptr_to_string(p);
            if s.is_empty() {
                break;
            }
            p = p.add(s.len() + 1);
            if let Some((k, v)) = s.split_once('=') {
                if !k.is_empty() {
                    out.push((k.to_string(), v.to_string()));
                }
            }
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn create_process(
    app: Option<String>,
    cmdline: Option<String>,
    flags: u32,
    env: *const c_void,
    cwd: Option<String>,
    si: *const u8,
    pi: *mut u8,
) -> i32 {
    let line = cmdline
        .clone()
        .filter(|c| !c.trim().is_empty())
        .or_else(|| app.clone())
        .unwrap_or_default();
    let args = split_command_line(&line);
    let program = app
        .clone()
        .unwrap_or_else(|| args.first().cloned().unwrap_or_default());
    if program.is_empty() {
        return fail(ERROR_FILE_NOT_FOUND, 0);
    }
    let base = program
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(&program)
        .to_ascii_lowercase();
    let mut cmd = if (base == "cmd" || base == "cmd.exe")
        && args.len() >= 2
        && args[1].eq_ignore_ascii_case("/c")
    {
        // cmd.exe /c ... runs through the Linux shell.
        let mut c = Command::new("/bin/sh");
        c.arg("-c").arg(args[2..].join(" "));
        c
    } else {
        let Some(exe) = resolve_program(&program) else {
            trace(|| format!("CreateProcess: {:?} not found", program));
            return fail(ERROR_FILE_NOT_FOUND, 0);
        };
        let mut c = if is_pe_file(&exe) {
            let mut c =
                Command::new(std::env::current_exe().unwrap_or_else(|_| PathBuf::from("peloader")));
            c.arg("--").arg(&exe);
            c
        } else {
            Command::new(&exe)
        };
        c.args(args.iter().skip(1));
        c
    };
    if let Some(dir) = cwd {
        cmd.current_dir(win_to_unix(&dir));
    }
    if !env.is_null() {
        cmd.env_clear();
        cmd.envs(unsafe { parse_env_block(env, flags & 0x400 != 0) });
    }
    if !si.is_null() {
        let si_flags = unsafe { core::ptr::read_unaligned(si.add(60) as *const u32) };
        if si_flags & 0x100 != 0 {
            let get =
                |off: usize| unsafe { core::ptr::read_unaligned(si.add(off) as *const usize) };
            cmd.stdin(stdio_for(get(80)));
            cmd.stdout(stdio_for(get(88)));
            cmd.stderr(stdio_for(get(96)));
        }
    }
    trace(|| format!("CreateProcess({:?})", line));
    match cmd.spawn() {
        Ok(child) => {
            let pid = child.id();
            let sig = Signal::new(false, true);
            let child = Arc::new(Mutex::new(Some(child)));
            let hp = handles::insert(Obj::Process(sig.clone(), child.clone(), pid));
            let ht = handles::insert(Obj::Process(sig, child, pid));
            unsafe {
                put(pi as *mut usize, hp);
                put(pi.add(8) as *mut usize, ht);
                put(pi.add(16) as *mut u32, pid);
                put(pi.add(20) as *mut u32, pid);
            }
            1
        }
        Err(e) => fail(io_error_code(&e), 0),
    }
}

extern "win64" fn create_process_a(
    app: *const c_char,
    cmd: *mut c_char,
    _pa: *mut c_void,
    _ta: *mut c_void,
    _inherit: i32,
    flags: u32,
    env: *const c_void,
    cwd: *const c_char,
    si: *const u8,
    pi: *mut u8,
) -> i32 {
    create_process(opt_a(app), opt_a(cmd), flags, env, opt_a(cwd), si, pi)
}

extern "win64" fn create_process_w(
    app: *const u16,
    cmd: *mut u16,
    _pa: *mut c_void,
    _ta: *mut c_void,
    _inherit: i32,
    flags: u32,
    env: *const c_void,
    cwd: *const u16,
    si: *const u8,
    pi: *mut u8,
) -> i32 {
    create_process(opt_w(app), opt_w(cmd), flags, env, opt_w(cwd), si, pi)
}

/// Builds the command line the program sees (GetCommandLine) from peloader's argv.
pub fn build_command_line(exe_win: &str, args: &[String]) -> String {
    let mut parts = vec![quote_arg(exe_win)];
    parts.extend(args.iter().map(|a| quote_arg(a)));
    parts.join(" ")
}

pub fn resolve(name: &str) -> Option<usize> {
    Some(match name {
        "GetStdHandle" => a!(get_std_handle),
        "SetStdHandle" | "SetStdHandleEx" => a!(set_std_handle),
        "WriteFile" => a!(write_file),
        "ReadFile" => a!(read_file),
        "CloseHandle" => a!(close_handle),
        "DuplicateHandle" => a!(duplicate_handle),
        "GetFileType" => a!(get_file_type),
        "CreateFileA" => a!(create_file_a),
        "CreateFileW" => a!(create_file_w),
        "CreateFile2" => a!(create_file2),
        "SetFilePointer" => a!(set_file_pointer),
        "SetFilePointerEx" => a!(set_file_pointer_ex),
        "GetFileSize" => a!(get_file_size),
        "GetFileSizeEx" => a!(get_file_size_ex),
        "SetEndOfFile" => a!(set_end_of_file),
        "FlushFileBuffers" => a!(flush_file_buffers),
        "GetFileInformationByHandle" => a!(get_file_information_by_handle),
        "GetFileInformationByHandleEx" => a!(get_file_information_by_handle_ex),
        "SetFileInformationByHandle" => a!(set_file_information_by_handle),
        "GetFileTime" => a!(get_file_time),
        "SetFileTime" => a!(set_file_time),
        "GetFileAttributesA" => a!(get_file_attributes_a),
        "GetFileAttributesW" => a!(get_file_attributes_w),
        "GetFileAttributesExA" => a!(get_file_attributes_ex_a),
        "GetFileAttributesExW" => a!(get_file_attributes_ex_w),
        "SetFileAttributesA" => a!(set_file_attributes_a),
        "SetFileAttributesW" => a!(set_file_attributes_w),
        "DeleteFileA" => a!(delete_file_a),
        "DeleteFileW" => a!(delete_file_w),
        "CopyFileA" => a!(copy_file_a),
        "CopyFileW" => a!(copy_file_w),
        "CopyFileExW" => a!(copy_file_ex_w),
        "MoveFileA" => a!(move_file_a),
        "MoveFileW" => a!(move_file_w),
        "MoveFileExA" => a!(move_file_ex_a),
        "MoveFileExW" => a!(move_file_ex_w),
        "CreateDirectoryA" => a!(create_directory_a),
        "CreateDirectoryW" => a!(create_directory_w),
        "RemoveDirectoryA" => a!(remove_directory_a),
        "RemoveDirectoryW" => a!(remove_directory_w),
        "GetCurrentDirectoryA" => a!(get_current_directory_a),
        "GetCurrentDirectoryW" => a!(get_current_directory_w),
        "SetCurrentDirectoryA" => a!(set_current_directory_a),
        "SetCurrentDirectoryW" => a!(set_current_directory_w),
        "GetFullPathNameA" => a!(get_full_path_name_a),
        "GetFullPathNameW" => a!(get_full_path_name_w),
        "GetLongPathNameA" | "GetShortPathNameA" => a!(copy_path_a),
        "GetLongPathNameW" | "GetShortPathNameW" => a!(copy_path_w),
        "GetTempPathA" | "GetTempPath2A" => a!(get_temp_path_a),
        "GetTempPathW" | "GetTempPath2W" => a!(get_temp_path_w),
        "GetTempFileNameA" => a!(get_temp_file_name_a),
        "GetTempFileNameW" => a!(get_temp_file_name_w),
        "FindFirstFileA" => a!(find_first_file_a),
        "FindFirstFileW" => a!(find_first_file_w),
        "FindFirstFileExA" => a!(find_first_file_ex_a),
        "FindFirstFileExW" => a!(find_first_file_ex_w),
        "FindNextFileA" => a!(find_next_file_a),
        "FindNextFileW" => a!(find_next_file_w),
        "FindClose" => a!(find_close),
        "GetDriveTypeA" => a!(get_drive_type_a),
        "GetDriveTypeW" => a!(get_drive_type_w),
        "GetLogicalDrives" => a!(get_logical_drives),
        "GetLogicalDriveStringsA" => a!(get_logical_drive_strings_a),
        "GetLogicalDriveStringsW" => a!(get_logical_drive_strings_w),
        "GetDiskFreeSpaceA" => a!(get_disk_free_space_a),
        "GetDiskFreeSpaceW" => a!(get_disk_free_space_w),
        "GetDiskFreeSpaceExA" => a!(get_disk_free_space_ex_a),
        "GetDiskFreeSpaceExW" => a!(get_disk_free_space_ex_w),
        "GetVolumeInformationA" => a!(get_volume_information_a),
        "GetVolumeInformationW" => a!(get_volume_information_w),
        "LockFile" | "UnlockFile" => a!(lock_file),
        "LockFileEx" | "UnlockFileEx" => a!(lock_file_ex),
        "CreateFileMappingA" => a!(create_file_mapping_a),
        "CreateFileMappingW" => a!(create_file_mapping_w),
        "OpenFileMappingA" => a!(open_file_mapping_a),
        "OpenFileMappingW" => a!(open_file_mapping_w),
        "MapViewOfFile" => a!(map_view_of_file),
        "MapViewOfFileEx" => a!(map_view_of_file_ex),
        "UnmapViewOfFile" => a!(unmap_view_of_file),
        "FlushViewOfFile" => a!(flush_view_of_file),
        "CreatePipe" => a!(create_pipe),
        "PeekNamedPipe" => a!(peek_named_pipe),
        "GetConsoleMode" => a!(get_console_mode),
        "SetConsoleMode" => a!(set_console_mode),
        "VerifyConsoleIoHandle" => a!(verify_console_io_handle),
        "WriteConsoleA" => a!(write_console_a),
        "WriteConsoleW" => a!(write_console_w),
        "ReadConsoleA" => a!(read_console_a),
        "ReadConsoleW" => a!(read_console_w),
        "GetNumberOfConsoleInputEvents" => a!(get_number_of_console_input_events),
        "PeekConsoleInputA" | "PeekConsoleInputW" => a!(peek_console_input),
        "ReadConsoleInputA" | "ReadConsoleInputW" => a!(read_console_input),
        "GetConsoleScreenBufferInfo" => a!(get_console_screen_buffer_info),
        "SetConsoleTextAttribute" => a!(set_console_text_attribute),
        "SetConsoleCursorPosition" => a!(set_console_cursor_position),
        "FillConsoleOutputCharacterA" | "FillConsoleOutputCharacterW" => {
            a!(fill_console_output_character)
        }
        "FillConsoleOutputAttribute" => a!(fill_console_output_attribute),
        "SetConsoleTitleA" => a!(set_console_title_a),
        "SetConsoleTitleW" => a!(set_console_title_w),
        "GetConsoleTitleA" => a!(get_console_title_a),
        "GetConsoleTitleW" => a!(get_console_title_w),
        "GetConsoleCursorInfo" => a!(get_console_cursor_info),
        "SetConsoleCursorInfo" => a!(set_console_cursor_info),
        "GetConsoleCP" | "GetConsoleOutputCP" => a!(get_console_cp),
        "SetConsoleCP"
        | "SetConsoleOutputCP"
        | "AllocConsole"
        | "FreeConsole"
        | "AttachConsole"
        | "FlushConsoleInputBuffer"
        | "SetConsoleScreenBufferSize"
        | "SetConsoleWindowInfo" => a!(ok_bool),
        "CreateProcessA" => a!(create_process_a),
        "CreateProcessW" => a!(create_process_w),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wildcards() {
        let m = |p: &str, n: &str| {
            wildcard_match(
                &p.chars().collect::<Vec<_>>(),
                &n.chars().collect::<Vec<_>>(),
            )
        };
        assert!(m("*.txt", "a.txt"));
        assert!(!m("*.txt", "a.txt.bak"));
        assert!(m("a?c", "abc"));
        assert!(m("*", ""));
    }

    #[test]
    fn full_paths() {
        assert_eq!(full_path_name("C:\\a\\.\\b\\..\\c.txt"), "C:\\a\\c.txt");
        assert_eq!(full_path_name("Z:\\tmp\\"), "Z:\\tmp\\");
    }
}
