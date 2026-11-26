//! Windows <-> Linux strings and paths.
//!
//! Drive letters follow Wine's convention: `Z:` is the Linux root and `C:` is a
//! per-user Windows directory (default `~/.local/share/peloader/drive_c`, override
//! with `PELOADER_DRIVE_C`), which holds `C:\windows\system32` for imported DLLs.
//! Any other drive can be mapped with `PELOADER_DRIVE_<LETTER>=/some/dir`.
#![allow(dead_code)]

use std::ffi::CStr;
use std::os::raw::c_char;
use std::path::{Path, PathBuf};

/// Reads a NUL-terminated UTF-16 string.
pub unsafe fn wide_ptr_to_string(p: *const u16) -> String {
    if p.is_null() {
        return String::new();
    }
    let mut len = 0usize;
    while *p.add(len) != 0 {
        len += 1;
    }
    String::from_utf16_lossy(core::slice::from_raw_parts(p, len))
}

/// Reads `len` UTF-16 units (or up to NUL when `len` is negative).
pub unsafe fn wide_ptr_len_to_string(p: *const u16, len: i32) -> String {
    if p.is_null() {
        return String::new();
    }
    if len < 0 {
        return wide_ptr_to_string(p);
    }
    String::from_utf16_lossy(core::slice::from_raw_parts(p, len as usize))
}

/// Reads a NUL-terminated narrow string (peloader's ANSI code page is UTF-8).
pub unsafe fn ansi_ptr_to_string(p: *const c_char) -> String {
    if p.is_null() {
        return String::new();
    }
    CStr::from_ptr(p).to_string_lossy().into_owned()
}

pub fn to_wide_nul(s: &str) -> Vec<u16> {
    let mut v: Vec<u16> = s.encode_utf16().collect();
    v.push(0);
    v
}

/// Copies `s` into a caller buffer of `cap` units (Windows "returns length, or
/// required size including NUL when too small" convention).
pub unsafe fn copy_out_wide(s: &str, buf: *mut u16, cap: u32) -> u32 {
    let w: Vec<u16> = s.encode_utf16().collect();
    if buf.is_null() || (w.len() as u32) >= cap {
        return w.len() as u32 + 1;
    }
    core::ptr::copy_nonoverlapping(w.as_ptr(), buf, w.len());
    *buf.add(w.len()) = 0;
    w.len() as u32
}

pub unsafe fn copy_out_ansi(s: &str, buf: *mut c_char, cap: u32) -> u32 {
    let b = s.as_bytes();
    if buf.is_null() || (b.len() as u32) >= cap {
        return b.len() as u32 + 1;
    }
    core::ptr::copy_nonoverlapping(b.as_ptr() as *const c_char, buf, b.len());
    *buf.add(b.len()) = 0;
    b.len() as u32
}

fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp"))
}

/// Linux directory backing drive letter `letter` (upper case), if mapped.
pub fn drive_root(letter: char) -> Option<PathBuf> {
    let letter = letter.to_ascii_uppercase();
    if let Some(v) = std::env::var_os(format!("PELOADER_DRIVE_{}", letter)) {
        return Some(PathBuf::from(v));
    }
    match letter {
        'Z' => Some(PathBuf::from("/")),
        'C' => Some(home().join(".local/share/peloader/drive_c")),
        _ => None,
    }
}

/// `C:\windows\system32` on Linux (created on first use).
pub fn system32_dir() -> PathBuf {
    let p = drive_root('C')
        .unwrap_or_else(|| PathBuf::from("/tmp"))
        .join("windows/system32");
    let _ = std::fs::create_dir_all(&p);
    p
}

/// Resolves `path` case-insensitively component by component (Windows file names
/// are case-insensitive; Linux ones are not). Returns the input when nothing matches.
fn resolve_case(path: PathBuf) -> PathBuf {
    if path.exists() {
        return path;
    }
    let mut out = PathBuf::new();
    for comp in path.components() {
        let next = out.join(comp.as_os_str());
        if next.exists() || out.as_os_str().is_empty() {
            out = next;
            continue;
        }
        let want = comp.as_os_str().to_string_lossy().to_lowercase();
        let found = std::fs::read_dir(&out).ok().and_then(|rd| {
            rd.flatten()
                .find(|e| e.file_name().to_string_lossy().to_lowercase() == want)
                .map(|e| e.path())
        });
        out = found.unwrap_or(next);
    }
    out
}

/// Maps a Windows path (`C:\x`, `\\?\C:\x`, `x\y`, `/x/y`) to a Linux path.
pub fn win_to_unix(path: &str) -> PathBuf {
    let mut p = path.trim_end_matches('\0').to_string();
    for prefix in ["\\\\?\\", "\\??\\", "\\\\.\\"] {
        if let Some(rest) = p.strip_prefix(prefix) {
            p = rest.to_string();
        }
    }
    let upper = p.to_ascii_uppercase();
    if upper == "NUL" || upper == "CON" || upper == "CONOUT$" || upper == "CONIN$" {
        return PathBuf::from("/dev/null");
    }
    let bytes = p.as_bytes();
    let unix = if bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() {
        let root = drive_root(bytes[0] as char).unwrap_or_else(|| PathBuf::from("/"));
        let rest = p[2..].replace('\\', "/");
        root.join(rest.trim_start_matches('/'))
    } else {
        PathBuf::from(p.replace('\\', "/"))
    };
    resolve_case(unix)
}

/// Maps a Linux path to the Windows path a program should see.
pub fn unix_to_win(path: &Path) -> String {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(path)
    };
    if let Some(c) = drive_root('C') {
        if let Ok(rest) = abs.strip_prefix(&c) {
            let r = rest.to_string_lossy().replace('/', "\\");
            return format!("C:\\{}", r);
        }
    }
    format!("Z:{}", abs.to_string_lossy().replace('/', "\\"))
}

/// Windows view of the current directory, always ending without a trailing slash
/// (except for a drive root).
pub fn current_dir_win() -> String {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/"));
    let s = unix_to_win(&cwd);
    if s.len() > 3 {
        s.trim_end_matches('\\').to_string()
    } else {
        s
    }
}

/// Splits a Windows command line the way CommandLineToArgvW / the CRT do.
pub fn split_command_line(cmd: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut have_arg = false;
    let chars: Vec<char> = cmd.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\\' {
            let mut n = 0;
            while i < chars.len() && chars[i] == '\\' {
                n += 1;
                i += 1;
            }
            if i < chars.len() && chars[i] == '"' {
                cur.extend(std::iter::repeat('\\').take(n / 2));
                if n % 2 == 1 {
                    cur.push('"');
                    i += 1;
                }
            } else {
                cur.extend(std::iter::repeat('\\').take(n));
            }
            have_arg = true;
            continue;
        }
        if c == '"' {
            in_quotes = !in_quotes;
            have_arg = true;
        } else if (c == ' ' || c == '\t') && !in_quotes {
            if have_arg {
                args.push(core::mem::take(&mut cur));
                have_arg = false;
            }
        } else {
            cur.push(c);
            have_arg = true;
        }
        i += 1;
    }
    if have_arg {
        args.push(cur);
    }
    args
}

/// Quotes one argument for a Windows command line.
pub fn quote_arg(arg: &str) -> String {
    if !arg.is_empty() && !arg.contains([' ', '\t', '"']) {
        return arg.to_string();
    }
    let mut out = String::from("\"");
    let mut backslashes = 0;
    for c in arg.chars() {
        if c == '\\' {
            backslashes += 1;
        } else if c == '"' {
            out.extend(std::iter::repeat('\\').take(backslashes * 2 + 1));
            out.push('"');
            backslashes = 0;
        } else {
            out.extend(std::iter::repeat('\\').take(backslashes));
            out.push(c);
            backslashes = 0;
        }
    }
    out.extend(std::iter::repeat('\\').take(backslashes * 2));
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_line_round_trip() {
        let args = ["prog.exe", "a b", "c\"d", "e\\", ""];
        let line: Vec<String> = args.iter().map(|a| quote_arg(a)).collect();
        assert_eq!(split_command_line(&line.join(" ")), args);
    }

    #[test]
    fn drive_z_is_root() {
        assert_eq!(win_to_unix("Z:\\tmp"), PathBuf::from("/tmp"));
        assert_eq!(unix_to_win(Path::new("/tmp")), "Z:\\tmp");
    }
}
