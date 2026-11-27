//! shlwapi.dll (string and path helpers) and version.dll (file version resources).
//!
//! On Windows 10/11 both are thin layers over kernelbase, which peloader provides
//! itself, so they are always built in.

use std::os::raw::c_char;
use std::path::PathBuf;

use crate::winpath::{ansi_ptr_to_string, wide_ptr_to_string, win_to_unix};
use crate::{nt, winpath};

macro_rules! a {
    ($f:expr) => {
        $f as *const () as usize
    };
}

const MAX_PATH: usize = 260;
const ERROR_FILE_NOT_FOUND: u32 = 2;
const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
const ERROR_RESOURCE_TYPE_NOT_FOUND: u32 = 1813;

// --- wide-string helpers ----------------------------------------------------------

unsafe fn wlen(p: *const u16) -> usize {
    let mut n = 0;
    while *p.add(n) != 0 {
        n += 1;
    }
    n
}

unsafe fn wslice<'a>(p: *const u16) -> &'a [u16] {
    core::slice::from_raw_parts(p, wlen(p))
}

unsafe fn write_w(dst: *mut u16, s: &str, cap: usize) -> bool {
    let w: Vec<u16> = s.encode_utf16().collect();
    if w.len() >= cap {
        return false;
    }
    core::ptr::copy_nonoverlapping(w.as_ptr(), dst, w.len());
    *dst.add(w.len()) = 0;
    true
}

unsafe fn write_a(dst: *mut c_char, s: &str, cap: usize) -> bool {
    let b = s.as_bytes();
    if b.len() >= cap {
        return false;
    }
    core::ptr::copy_nonoverlapping(b.as_ptr() as *const c_char, dst, b.len());
    *dst.add(b.len()) = 0;
    true
}

fn is_sep(c: u16) -> bool {
    c == b'\\' as u16 || c == b'/' as u16
}

// --- StrTrim ----------------------------------------------------------------------------

extern "win64" fn str_trim_w(s: *mut u16, trim: *const u16) -> i32 {
    if s.is_null() || trim.is_null() {
        return 0;
    }
    unsafe {
        let set = wslice(trim).to_vec();
        let v = wslice(s).to_vec();
        let start = v.iter().position(|c| !set.contains(c)).unwrap_or(v.len());
        let end = v
            .iter()
            .rposition(|c| !set.contains(c))
            .map_or(start, |e| e + 1);
        if start == 0 && end == v.len() {
            return 0;
        }
        let kept = &v[start..end.max(start)];
        core::ptr::copy(kept.as_ptr(), s, kept.len());
        *s.add(kept.len()) = 0;
        1
    }
}

extern "win64" fn str_trim_a(s: *mut c_char, trim: *const c_char) -> i32 {
    if s.is_null() || trim.is_null() {
        return 0;
    }
    unsafe {
        let set = std::ffi::CStr::from_ptr(trim).to_bytes().to_vec();
        let v = std::ffi::CStr::from_ptr(s).to_bytes().to_vec();
        let start = v.iter().position(|c| !set.contains(c)).unwrap_or(v.len());
        let end = v
            .iter()
            .rposition(|c| !set.contains(c))
            .map_or(start, |e| e + 1);
        if start == 0 && end == v.len() {
            return 0;
        }
        let kept = &v[start..end.max(start)];
        core::ptr::copy(kept.as_ptr() as *const c_char, s, kept.len());
        *s.add(kept.len()) = 0;
        1
    }
}

// --- Str* -------------------------------------------------------------------------------

fn lower(c: u16) -> u16 {
    char::from_u32(c as u32).map_or(c, |ch| {
        let l = ch.to_lowercase().next().unwrap_or(ch) as u32;
        if l <= 0xFFFF {
            l as u16
        } else {
            c
        }
    })
}

unsafe fn find_w(hay: *const u16, needle: *const u16, ci: bool) -> *const u16 {
    if hay.is_null() || needle.is_null() {
        return core::ptr::null();
    }
    let h = wslice(hay);
    let n = wslice(needle);
    if n.is_empty() {
        return core::ptr::null();
    }
    let eq = |a: u16, b: u16| if ci { lower(a) == lower(b) } else { a == b };
    for i in 0..h.len().saturating_sub(n.len() - 1) {
        if n.iter().enumerate().all(|(k, c)| eq(h[i + k], *c)) {
            return hay.add(i);
        }
    }
    core::ptr::null()
}

extern "win64" fn str_str_w(h: *const u16, n: *const u16) -> *const u16 {
    unsafe { find_w(h, n, false) }
}

extern "win64" fn str_str_iw(h: *const u16, n: *const u16) -> *const u16 {
    unsafe { find_w(h, n, true) }
}

extern "win64" fn str_chr_w(s: *const u16, c: u16) -> *const u16 {
    if s.is_null() {
        return s;
    }
    unsafe {
        wslice(s)
            .iter()
            .position(|x| *x == c)
            .map_or(core::ptr::null(), |i| s.add(i))
    }
}

extern "win64" fn str_chr_iw(s: *const u16, c: u16) -> *const u16 {
    if s.is_null() {
        return s;
    }
    unsafe {
        wslice(s)
            .iter()
            .position(|x| lower(*x) == lower(c))
            .map_or(core::ptr::null(), |i| s.add(i))
    }
}

extern "win64" fn str_rchr_w(s: *const u16, end: *const u16, c: u16) -> *const u16 {
    if s.is_null() {
        return s;
    }
    unsafe {
        let v = wslice(s);
        let lim = if end.is_null() {
            v.len()
        } else {
            (end.offset_from(s) as usize).min(v.len())
        };
        v[..lim]
            .iter()
            .rposition(|x| *x == c)
            .map_or(core::ptr::null(), |i| s.add(i))
    }
}

fn cmp_units(a: &[u16], b: &[u16], ci: bool, n: Option<usize>) -> i32 {
    let lim = n.unwrap_or(usize::MAX);
    let mut i = 0;
    while i < lim {
        let x = a.get(i).copied().unwrap_or(0);
        let y = b.get(i).copied().unwrap_or(0);
        let (x, y) = if ci { (lower(x), lower(y)) } else { (x, y) };
        if x != y {
            return if x < y { -1 } else { 1 };
        }
        if x == 0 {
            return 0;
        }
        i += 1;
    }
    0
}

extern "win64" fn str_cmp_w(a: *const u16, b: *const u16) -> i32 {
    unsafe { cmp_units(wslice(a), wslice(b), false, None) }
}

extern "win64" fn str_cmp_iw(a: *const u16, b: *const u16) -> i32 {
    unsafe { cmp_units(wslice(a), wslice(b), true, None) }
}

extern "win64" fn str_cmp_nw(a: *const u16, b: *const u16, n: i32) -> i32 {
    unsafe { cmp_units(wslice(a), wslice(b), false, Some(n.max(0) as usize)) }
}

extern "win64" fn str_cmp_niw(a: *const u16, b: *const u16, n: i32) -> i32 {
    unsafe { cmp_units(wslice(a), wslice(b), true, Some(n.max(0) as usize)) }
}

/// Natural ("logical") ordering used by Explorer: digit runs compare by value.
extern "win64" fn str_cmp_logical_w(a: *const u16, b: *const u16) -> i32 {
    let (x, y) = unsafe { (wide_ptr_to_string(a), wide_ptr_to_string(b)) };
    let (mut i, mut j) = (x.chars().peekable(), y.chars().peekable());
    loop {
        match (i.peek().copied(), j.peek().copied()) {
            (None, None) => return 0,
            (None, _) => return -1,
            (_, None) => return 1,
            (Some(c), Some(d)) if c.is_ascii_digit() && d.is_ascii_digit() => {
                let mut n1 = String::new();
                while let Some(c) = i.peek().copied().filter(|c| c.is_ascii_digit()) {
                    n1.push(c);
                    i.next();
                }
                let mut n2 = String::new();
                while let Some(d) = j.peek().copied().filter(|d| d.is_ascii_digit()) {
                    n2.push(d);
                    j.next();
                }
                let (t1, t2) = (n1.trim_start_matches('0'), n2.trim_start_matches('0'));
                let ord = t1.len().cmp(&t2.len()).then(t1.cmp(t2));
                if ord != std::cmp::Ordering::Equal {
                    return ord as i32;
                }
            }
            (Some(c), Some(d)) => {
                let (lc, ld) = (
                    c.to_lowercase().next().unwrap_or(c),
                    d.to_lowercase().next().unwrap_or(d),
                );
                if lc != ld {
                    return if lc < ld { -1 } else { 1 };
                }
                i.next();
                j.next();
            }
        }
    }
}

extern "win64" fn str_to_int_w(s: *const u16) -> i32 {
    let t = unsafe { wide_ptr_to_string(s) };
    let t = t.trim_start();
    let (neg, digits) = match t.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, t.strip_prefix('+').unwrap_or(t)),
    };
    let n: i64 = digits
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .fold(0i64, |acc, c| {
            acc.wrapping_mul(10).wrapping_add(c as i64 - '0' as i64)
        });
    (if neg { -n } else { n }) as i32
}

extern "win64" fn str_dup_w(s: *const u16) -> *mut u16 {
    unsafe {
        let n = if s.is_null() { 0 } else { wlen(s) };
        let p = crate::kernel32::heap_alloc(0, 0, (n + 1) * 2) as *mut u16;
        if !p.is_null() {
            if n > 0 {
                core::ptr::copy_nonoverlapping(s, p, n);
            }
            *p.add(n) = 0;
        }
        p
    }
}

// --- Path* ---------------------------------------------------------------------------

unsafe fn file_name_start(p: *const u16) -> usize {
    let v = wslice(p);
    v.iter()
        .rposition(|c| is_sep(*c) || *c == b':' as u16)
        .map_or(0, |i| i + 1)
}

extern "win64" fn path_find_file_name_w(p: *const u16) -> *const u16 {
    if p.is_null() {
        return p;
    }
    unsafe { p.add(file_name_start(p)) }
}

extern "win64" fn path_find_extension_w(p: *const u16) -> *const u16 {
    if p.is_null() {
        return p;
    }
    unsafe {
        let start = file_name_start(p);
        let v = wslice(p);
        match v[start..].iter().rposition(|c| *c == b'.' as u16) {
            Some(i) if !v[start + i..].contains(&(b' ' as u16)) => p.add(start + i),
            _ => p.add(v.len()),
        }
    }
}

fn exists(path: &str) -> Option<std::fs::Metadata> {
    std::fs::metadata(win_to_unix(path)).ok()
}

extern "win64" fn path_file_exists_w(p: *const u16) -> i32 {
    if p.is_null() {
        return 0;
    }
    exists(&unsafe { wide_ptr_to_string(p) }).is_some() as i32
}

extern "win64" fn path_file_exists_a(p: *const c_char) -> i32 {
    if p.is_null() {
        return 0;
    }
    exists(&unsafe { ansi_ptr_to_string(p) }).is_some() as i32
}

extern "win64" fn path_is_directory_w(p: *const u16) -> i32 {
    if p.is_null() {
        return 0;
    }
    // Returns FILE_ATTRIBUTE_DIRECTORY (0x10) for directories.
    exists(&unsafe { wide_ptr_to_string(p) }).map_or(0, |m| if m.is_dir() { 0x10 } else { 0 })
}

fn is_relative(s: &str) -> bool {
    let b = s.as_bytes();
    !(b.first().is_some_and(|c| *c == b'\\' || *c == b'/') || (b.len() >= 2 && b[1] == b':'))
}

extern "win64" fn path_is_relative_w(p: *const u16) -> i32 {
    if p.is_null() {
        return 1;
    }
    is_relative(&unsafe { wide_ptr_to_string(p) }) as i32
}

extern "win64" fn path_remove_file_spec_w(p: *mut u16) -> i32 {
    if p.is_null() {
        return 0;
    }
    unsafe {
        let v = wslice(p).to_vec();
        let Some(i) = v.iter().rposition(|c| is_sep(*c)) else {
            if v.is_empty() {
                return 0;
            }
            // "C:file" -> "C:", "file" -> ""
            let keep = if v.len() >= 2 && v[1] == b':' as u16 {
                2
            } else {
                0
            };
            *p.add(keep) = 0;
            return 1;
        };
        // Keep the root backslash of "C:\file" and "\file".
        let keep = if i == 0 || (i == 2 && v.get(1) == Some(&(b':' as u16))) {
            i + 1
        } else {
            i
        };
        if keep >= v.len() {
            return 0;
        }
        *p.add(keep) = 0;
        1
    }
}

/// PathAppend rules: a leading backslash on `more` is dropped; a drive or UNC path replaces `dir`.
fn join(dir: &str, more: &str) -> String {
    let b = more.as_bytes();
    if more.is_empty() {
        return dir.to_string();
    }
    if dir.is_empty() || (b.len() >= 2 && b[1] == b':') || more.starts_with("\\\\") {
        return more.to_string();
    }
    if dir.ends_with('\\') || dir.ends_with('/') {
        format!("{}{}", dir, more.trim_start_matches(['\\', '/']))
    } else {
        format!("{}\\{}", dir, more.trim_start_matches(['\\', '/']))
    }
}

/// PathCombine rules: like PathAppend, except "\\x" means the root of `dir`'s drive.
fn combine(dir: &str, file: &str) -> String {
    let d = dir.as_bytes();
    if file.starts_with(['\\', '/']) && !file.starts_with("\\\\") {
        let root = if d.len() >= 2 && d[1] == b':' {
            &dir[..2]
        } else {
            ""
        };
        return format!("{}{}", root, file);
    }
    join(dir, file)
}

extern "win64" fn path_append_w(p: *mut u16, more: *const u16) -> i32 {
    if p.is_null() {
        return 0;
    }
    unsafe {
        let s = join(&wide_ptr_to_string(p), &wide_ptr_to_string(more));
        write_w(p, &s, MAX_PATH) as i32
    }
}

extern "win64" fn path_combine_w(out: *mut u16, dir: *const u16, file: *const u16) -> *mut u16 {
    if out.is_null() {
        return out;
    }
    unsafe {
        let s = combine(&wide_ptr_to_string(dir), &wide_ptr_to_string(file));
        if write_w(out, &s, MAX_PATH) {
            out
        } else {
            *out = 0;
            core::ptr::null_mut()
        }
    }
}

extern "win64" fn path_combine_a(
    out: *mut c_char,
    dir: *const c_char,
    file: *const c_char,
) -> *mut c_char {
    if out.is_null() {
        return out;
    }
    unsafe {
        let s = combine(&ansi_ptr_to_string(dir), &ansi_ptr_to_string(file));
        if write_a(out, &s, MAX_PATH) {
            out
        } else {
            *out = 0;
            core::ptr::null_mut()
        }
    }
}

extern "win64" fn path_add_backslash_w(p: *mut u16) -> *mut u16 {
    if p.is_null() {
        return p;
    }
    unsafe {
        let n = wlen(p);
        if n > 0 && is_sep(*p.add(n - 1)) {
            return p.add(n);
        }
        if n + 1 >= MAX_PATH {
            return core::ptr::null_mut();
        }
        *p.add(n) = b'\\' as u16;
        *p.add(n + 1) = 0;
        p.add(n + 1)
    }
}

extern "win64" fn path_remove_backslash_w(p: *mut u16) -> *mut u16 {
    if p.is_null() {
        return p;
    }
    unsafe {
        let n = wlen(p);
        let is_root = n == 3 && *p.add(1) == b':' as u16 || n == 1;
        if n > 0 && is_sep(*p.add(n - 1)) && !is_root {
            *p.add(n - 1) = 0;
            return p.add(n - 1);
        }
        p.add(n.saturating_sub(1))
    }
}

extern "win64" fn path_strip_path_w(p: *mut u16) {
    if p.is_null() {
        return;
    }
    unsafe {
        let start = file_name_start(p);
        let n = wlen(p);
        core::ptr::copy(p.add(start), p, n - start + 1);
    }
}

extern "win64" fn path_remove_extension_w(p: *mut u16) {
    if p.is_null() {
        return;
    }
    let ext = path_find_extension_w(p) as *mut u16;
    unsafe { *ext = 0 };
}

extern "win64" fn path_rename_extension_w(p: *mut u16, ext: *const u16) -> i32 {
    if p.is_null() || ext.is_null() {
        return 0;
    }
    unsafe {
        let dot = path_find_extension_w(p).offset_from(p) as usize;
        let e = wslice(ext);
        if dot + e.len() >= MAX_PATH {
            return 0;
        }
        core::ptr::copy_nonoverlapping(e.as_ptr(), p.add(dot), e.len());
        *p.add(dot + e.len()) = 0;
        1
    }
}

extern "win64" fn path_unquote_spaces_w(p: *mut u16) -> i32 {
    if p.is_null() {
        return 0;
    }
    unsafe {
        let n = wlen(p);
        if n >= 2 && *p == b'"' as u16 && *p.add(n - 1) == b'"' as u16 {
            core::ptr::copy(p.add(1), p, n - 2);
            *p.add(n - 2) = 0;
            return 1;
        }
        0
    }
}

extern "win64" fn path_quote_spaces_w(p: *mut u16) -> i32 {
    if p.is_null() {
        return 0;
    }
    unsafe {
        let n = wlen(p);
        if !wslice(p).contains(&(b' ' as u16)) || n + 3 > MAX_PATH {
            return 0;
        }
        core::ptr::copy(p, p.add(1), n);
        *p = b'"' as u16;
        *p.add(n + 1) = b'"' as u16;
        *p.add(n + 2) = 0;
        1
    }
}

extern "win64" fn path_get_args_w(p: *const u16) -> *const u16 {
    if p.is_null() {
        return p;
    }
    unsafe {
        let v = wslice(p);
        let mut quoted = false;
        for (i, c) in v.iter().enumerate() {
            if *c == b'"' as u16 {
                quoted = !quoted;
            } else if *c == b' ' as u16 && !quoted {
                return p.add(i + 1);
            }
        }
        p.add(v.len())
    }
}

fn wildcard(pat: &[char], s: &[char]) -> bool {
    match pat.first() {
        None => s.is_empty(),
        Some('*') => (0..=s.len()).any(|k| wildcard(&pat[1..], &s[k..])),
        Some('?') => !s.is_empty() && wildcard(&pat[1..], &s[1..]),
        Some(c) => {
            s.first()
                .is_some_and(|d| c.to_lowercase().eq(d.to_lowercase()))
                && wildcard(&pat[1..], &s[1..])
        }
    }
}

fn match_spec(name: &str, spec: &str) -> bool {
    let n: Vec<char> = name
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(name)
        .chars()
        .collect();
    spec.split(';').map(str::trim).any(|p| {
        let pc: Vec<char> = p.chars().collect();
        p == "*.*" || wildcard(&pc, &n)
    })
}

extern "win64" fn path_match_spec_w(name: *const u16, spec: *const u16) -> i32 {
    unsafe { match_spec(&wide_ptr_to_string(name), &wide_ptr_to_string(spec)) as i32 }
}

extern "win64" fn path_match_spec_a(name: *const c_char, spec: *const c_char) -> i32 {
    unsafe { match_spec(&ansi_ptr_to_string(name), &ansi_ptr_to_string(spec)) as i32 }
}

extern "win64" fn path_is_root_w(p: *const u16) -> i32 {
    let s = unsafe { wide_ptr_to_string(p) };
    let b = s.as_bytes();
    (s == "\\" || (b.len() == 3 && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/'))) as i32
}

extern "win64" fn path_is_unc_w(p: *const u16) -> i32 {
    unsafe { wide_ptr_to_string(p) }.starts_with("\\\\") as i32
}

extern "win64" fn path_canonicalize_w(out: *mut u16, src: *const u16) -> i32 {
    if out.is_null() || src.is_null() {
        return 0;
    }
    let s = unsafe { wide_ptr_to_string(src) };
    let (prefix, rest) = if s.len() >= 2 && s.as_bytes()[1] == b':' {
        s.split_at(2)
    } else {
        ("", s.as_str())
    };
    let rooted = rest.starts_with(['\\', '/']);
    let mut parts: Vec<&str> = Vec::new();
    for comp in rest.split(['\\', '/']) {
        match comp {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            c => parts.push(c),
        }
    }
    let mut r = String::from(prefix);
    if rooted {
        r.push('\\');
    }
    r.push_str(&parts.join("\\"));
    if r.is_empty() {
        r.push('\\');
    }
    unsafe { write_w(out, &r, MAX_PATH) as i32 }
}

// --- version.dll -----------------------------------------------------------------------------

fn rd16(b: &[u8], o: usize) -> Option<u16> {
    b.get(o..o + 2).map(|x| u16::from_le_bytes([x[0], x[1]]))
}

fn rd32(b: &[u8], o: usize) -> Option<u32> {
    b.get(o..o + 4)
        .map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]))
}

/// Extracts the RT_VERSION resource (type 16) from a PE file on disk (PE32 or PE32+).
fn version_resource(raw: &[u8]) -> Option<Vec<u8>> {
    if rd16(raw, 0)? != 0x5A4D {
        return None;
    }
    let pe = rd32(raw, 0x3C)? as usize;
    if rd32(raw, pe)? != 0x0000_4550 {
        return None;
    }
    let nsec = rd16(raw, pe + 6)? as usize;
    let opt_size = rd16(raw, pe + 20)? as usize;
    let opt = pe + 24;
    let dd = match rd16(raw, opt)? {
        0x20B => opt + 112,
        0x10B => opt + 96,
        _ => return None,
    };
    let rsrc_rva = rd32(raw, dd + 2 * 8)? as usize;
    if rsrc_rva == 0 {
        return None;
    }
    let secs = opt + opt_size;
    let rva_to_off = |rva: usize| -> Option<usize> {
        (0..nsec).find_map(|i| {
            let s = secs + i * 40;
            let vsize = rd32(raw, s + 8)? as usize;
            let va = rd32(raw, s + 12)? as usize;
            let rsize = rd32(raw, s + 16)? as usize;
            let ptr = rd32(raw, s + 20)? as usize;
            (rva >= va && rva < va + vsize.max(rsize)).then(|| rva - va + ptr)
        })
    };
    let root = rva_to_off(rsrc_rva)?;
    // Walks one directory level: the entry with `id`, or the first one.
    let entry = |dir: usize, id: Option<u32>| -> Option<u32> {
        let n = rd16(raw, dir + 12)? as usize + rd16(raw, dir + 14)? as usize;
        (0..n).find_map(|i| {
            let e = dir + 16 + i * 8;
            let name = rd32(raw, e)?;
            let off = rd32(raw, e + 4)?;
            match id {
                Some(want) if name & 0x8000_0000 != 0 || name != want => None,
                _ => Some(off),
            }
        })
    };
    let t = entry(root, Some(16))?;
    let n = entry(root + (t & 0x7FFF_FFFF) as usize, None)?;
    let l = entry(root + (n & 0x7FFF_FFFF) as usize, None)?;
    if t & 0x8000_0000 == 0 || n & 0x8000_0000 == 0 || l & 0x8000_0000 != 0 {
        return None;
    }
    let data = root + l as usize;
    let off = rva_to_off(rd32(raw, data)? as usize)?;
    let size = rd32(raw, data + 4)? as usize;
    raw.get(off..off + size).map(|s| s.to_vec())
}

fn align4(n: usize) -> usize {
    (n + 3) & !3
}

/// Builds one VS_VERSIONINFO-style node.
fn node(key: &str, text: bool, value: &[u8], children: &[Vec<u8>]) -> Vec<u8> {
    let mut v = vec![0u8; 6];
    for u in key.encode_utf16().chain([0]) {
        v.extend_from_slice(&u.to_le_bytes());
    }
    v.resize(align4(v.len()), 0);
    v.extend_from_slice(value);
    for c in children {
        v.resize(align4(v.len()), 0);
        v.extend_from_slice(c);
    }
    let vlen = if text { value.len() / 2 } else { value.len() };
    let len = v.len() as u16;
    v[0..2].copy_from_slice(&len.to_le_bytes());
    v[2..4].copy_from_slice(&(vlen as u16).to_le_bytes());
    v[4..6].copy_from_slice(&(text as u16).to_le_bytes());
    v
}

fn wide_bytes(s: &str) -> Vec<u8> {
    s.encode_utf16()
        .chain([0])
        .flat_map(|u| u.to_le_bytes())
        .collect()
}

/// Version block for DLLs peloader provides itself (kernel32.dll, ntdll.dll, ...), so
/// programs that read kernel32's version to detect Windows get a consistent answer.
fn builtin_version_block(file: &str) -> Vec<u8> {
    let (maj, min, build) = (nt::OS_MAJOR, nt::OS_MINOR, nt::OS_BUILD);
    let mut fixed = Vec::new();
    for x in [
        0xFEEF_04BDu32,
        0x0001_0000,
        (maj << 16) | min,
        build << 16,
        (maj << 16) | min,
        build << 16,
        0x3F,
        0,
        0x0004_0004, // VOS_NT_WINDOWS32
        2,           // VFT_DLL
        0,
        0,
        0,
    ] {
        fixed.extend_from_slice(&x.to_le_bytes());
    }
    let ver = format!("{}.{}.{}.1", maj, min, build);
    let strings: Vec<Vec<u8>> = [
        ("CompanyName", "peloader"),
        ("FileDescription", "peloader built-in Windows API"),
        ("FileVersion", ver.as_str()),
        ("InternalName", file),
        ("OriginalFilename", file),
        ("ProductName", "peloader"),
        ("ProductVersion", ver.as_str()),
    ]
    .iter()
    .map(|(k, v)| node(k, true, &wide_bytes(v), &[]))
    .collect();
    let table = node("040904B0", true, &[], &strings);
    let sfi = node("StringFileInfo", true, &[], &[table]);
    let mut tr = Vec::new();
    tr.extend_from_slice(&0x0409u16.to_le_bytes());
    tr.extend_from_slice(&0x04B0u16.to_le_bytes());
    let var = node("Translation", false, &tr, &[]);
    let vfi = node("VarFileInfo", true, &[], &[var]);
    node("VS_VERSION_INFO", false, &fixed, &[sfi, vfi])
}

/// Locates `name` the way LoadLibraryEx(AS_DATAFILE) would and returns its version block.
fn version_block_for(name: &str) -> Option<Vec<u8>> {
    let has_dir = name.contains(['\\', '/', ':']);
    let mut candidates: Vec<PathBuf> = Vec::new();
    if has_dir {
        candidates.push(win_to_unix(name));
    } else {
        if let Some(dir) = exe_dir() {
            candidates.push(dir.join(name));
        }
        candidates.push(winpath::system32_dir().join(name));
        candidates.push(PathBuf::from(name));
        if let Ok(p) = std::env::var("PATH") {
            candidates.extend(p.split(':').map(|d| PathBuf::from(d).join(name)));
        }
    }
    for c in &candidates {
        if let Ok(raw) = std::fs::read(c) {
            return version_resource(&raw);
        }
    }
    let base = name
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(name)
        .to_ascii_lowercase();
    let stem = base.strip_suffix(".dll").unwrap_or(&base);
    if crate::win32::dll_kind(stem) != crate::win32::DllKind::None {
        return Some(builtin_version_block(&base));
    }
    None
}

/// Folder of the running Windows program (as a Linux path).
fn exe_dir() -> Option<PathBuf> {
    let win = crate::loader::module_file_name(0)?;
    win_to_unix(&win).parent().map(|p| p.to_path_buf())
}

fn size_for(name: &str) -> u32 {
    match version_block_for(name) {
        Some(b) => (b.len() * 2 + 4) as u32,
        None => {
            let found = exists(name).is_some();
            nt::set_last_error(if found {
                ERROR_RESOURCE_TYPE_NOT_FOUND
            } else {
                ERROR_FILE_NOT_FOUND
            });
            0
        }
    }
}

fn info_for(name: &str, len: u32, data: *mut u8) -> i32 {
    let Some(b) = version_block_for(name) else {
        nt::set_last_error(ERROR_FILE_NOT_FOUND);
        return 0;
    };
    if data.is_null() {
        nt::set_last_error(ERROR_INSUFFICIENT_BUFFER);
        return 0;
    }
    let n = b.len().min(len as usize);
    unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), data, n) };
    1
}

extern "win64" fn get_file_version_info_size_w(name: *const u16, handle: *mut u32) -> u32 {
    if !handle.is_null() {
        unsafe { *handle = 0 };
    }
    size_for(&unsafe { wide_ptr_to_string(name) })
}

extern "win64" fn get_file_version_info_size_a(name: *const c_char, handle: *mut u32) -> u32 {
    if !handle.is_null() {
        unsafe { *handle = 0 };
    }
    size_for(&unsafe { ansi_ptr_to_string(name) })
}

extern "win64" fn get_file_version_info_size_ex_w(
    _flags: u32,
    name: *const u16,
    handle: *mut u32,
) -> u32 {
    get_file_version_info_size_w(name, handle)
}

extern "win64" fn get_file_version_info_size_ex_a(
    _flags: u32,
    name: *const c_char,
    handle: *mut u32,
) -> u32 {
    get_file_version_info_size_a(name, handle)
}

extern "win64" fn get_file_version_info_w(
    name: *const u16,
    _h: u32,
    len: u32,
    data: *mut u8,
) -> i32 {
    info_for(&unsafe { wide_ptr_to_string(name) }, len, data)
}

extern "win64" fn get_file_version_info_a(
    name: *const c_char,
    _h: u32,
    len: u32,
    data: *mut u8,
) -> i32 {
    info_for(&unsafe { ansi_ptr_to_string(name) }, len, data)
}

extern "win64" fn get_file_version_info_ex_w(
    _f: u32,
    name: *const u16,
    h: u32,
    len: u32,
    data: *mut u8,
) -> i32 {
    get_file_version_info_w(name, h, len, data)
}

extern "win64" fn get_file_version_info_ex_a(
    _f: u32,
    name: *const c_char,
    h: u32,
    len: u32,
    data: *mut u8,
) -> i32 {
    get_file_version_info_a(name, h, len, data)
}

/// Finds a node by a "\\A\\B" path. Returns (value address, value length field, is text).
unsafe fn query(block: *const u8, sub: &str) -> Option<(usize, u32, bool)> {
    let total = core::ptr::read_unaligned(block as *const u16) as usize;
    let b = core::slice::from_raw_parts(block, total);
    let parse = |o: usize| -> Option<(usize, u16, bool, String, usize, usize)> {
        let len = rd16(b, o)? as usize;
        let vlen = rd16(b, o + 2)?;
        let text = rd16(b, o + 4)? == 1;
        let mut k = o + 6;
        let mut key = Vec::new();
        while let Some(u) = rd16(b, k) {
            k += 2;
            if u == 0 {
                break;
            }
            key.push(u);
        }
        let value = align4(k);
        let vbytes = if text {
            vlen as usize * 2
        } else {
            vlen as usize
        };
        Some((
            len,
            vlen,
            text,
            String::from_utf16_lossy(&key),
            value,
            align4(value + vbytes),
        ))
    };
    let (mut len, mut vlen, mut text, _, mut value, mut kids) = parse(0)?;
    let mut start = 0usize;
    for comp in sub.split('\\').filter(|c| !c.is_empty()) {
        let end = start + len;
        let mut o = kids;
        let mut found = None;
        while o + 6 <= end {
            let n = parse(o)?;
            if n.0 == 0 {
                break;
            }
            if n.3.eq_ignore_ascii_case(comp) {
                found = Some((o, n));
                break;
            }
            o = align4(o + n.0);
        }
        let (o, n) = found?;
        start = o;
        (len, vlen, text, _, value, kids) = n;
    }
    Some((block as usize + value, vlen as u32, text))
}

extern "win64" fn ver_query_value_w(
    block: *const u8,
    sub: *const u16,
    out: *mut usize,
    len: *mut u32,
) -> i32 {
    if block.is_null() || out.is_null() {
        return 0;
    }
    let s = unsafe { wide_ptr_to_string(sub) };
    match unsafe { query(block, &s) } {
        Some((addr, vlen, _)) => {
            unsafe {
                *out = addr;
                if !len.is_null() {
                    *len = vlen;
                }
            }
            1
        }
        None => {
            nt::set_last_error(ERROR_RESOURCE_TYPE_NOT_FOUND);
            0
        }
    }
}

extern "win64" fn ver_query_value_a(
    block: *const u8,
    sub: *const c_char,
    out: *mut usize,
    len: *mut u32,
) -> i32 {
    if block.is_null() || out.is_null() {
        return 0;
    }
    let s = unsafe { ansi_ptr_to_string(sub) };
    match unsafe { query(block, &s) } {
        Some((addr, vlen, text)) => {
            let (a, l) = if text {
                // Text values are UTF-16 in the block; hand out a UTF-8 copy (the ANSI code page).
                let w = unsafe { core::slice::from_raw_parts(addr as *const u16, vlen as usize) };
                let end = w.iter().position(|c| *c == 0).unwrap_or(w.len());
                let mut bytes = String::from_utf16_lossy(&w[..end]).into_bytes();
                let n = bytes.len() as u32 + 1;
                bytes.push(0);
                (Box::leak(bytes.into_boxed_slice()).as_ptr() as usize, n)
            } else {
                (addr, vlen)
            };
            unsafe {
                *out = a;
                if !len.is_null() {
                    *len = l;
                }
            }
            1
        }
        None => {
            nt::set_last_error(ERROR_RESOURCE_TYPE_NOT_FOUND);
            0
        }
    }
}

pub fn resolve(name: &str) -> Option<usize> {
    Some(match name {
        "StrTrimW" => a!(str_trim_w),
        "StrTrimA" => a!(str_trim_a),
        "StrStrW" => a!(str_str_w),
        "StrStrIW" => a!(str_str_iw),
        "StrChrW" => a!(str_chr_w),
        "StrChrIW" => a!(str_chr_iw),
        "StrRChrW" => a!(str_rchr_w),
        "StrCmpW" => a!(str_cmp_w),
        "StrCmpIW" | "StrCmpICW" => a!(str_cmp_iw),
        "StrCmpNW" | "StrCmpNCW" => a!(str_cmp_nw),
        "StrCmpNIW" | "StrCmpNICW" => a!(str_cmp_niw),
        "StrCmpLogicalW" => a!(str_cmp_logical_w),
        "StrToIntW" => a!(str_to_int_w),
        "StrDupW" => a!(str_dup_w),
        "PathFindFileNameW" => a!(path_find_file_name_w),
        "PathFindExtensionW" => a!(path_find_extension_w),
        "PathFileExistsW" => a!(path_file_exists_w),
        "PathFileExistsA" => a!(path_file_exists_a),
        "PathIsDirectoryW" => a!(path_is_directory_w),
        "PathIsRelativeW" => a!(path_is_relative_w),
        "PathRemoveFileSpecW" => a!(path_remove_file_spec_w),
        "PathAppendW" => a!(path_append_w),
        "PathCombineW" => a!(path_combine_w),
        "PathCombineA" => a!(path_combine_a),
        "PathAddBackslashW" => a!(path_add_backslash_w),
        "PathRemoveBackslashW" => a!(path_remove_backslash_w),
        "PathStripPathW" => a!(path_strip_path_w),
        "PathRemoveExtensionW" => a!(path_remove_extension_w),
        "PathRenameExtensionW" => a!(path_rename_extension_w),
        "PathUnquoteSpacesW" => a!(path_unquote_spaces_w),
        "PathQuoteSpacesW" => a!(path_quote_spaces_w),
        "PathGetArgsW" => a!(path_get_args_w),
        "PathMatchSpecW" => a!(path_match_spec_w),
        "PathMatchSpecA" => a!(path_match_spec_a),
        "PathIsRootW" => a!(path_is_root_w),
        "PathIsUNCW" => a!(path_is_unc_w),
        "PathCanonicalizeW" => a!(path_canonicalize_w),
        "GetFileVersionInfoSizeW" => a!(get_file_version_info_size_w),
        "GetFileVersionInfoSizeA" => a!(get_file_version_info_size_a),
        "GetFileVersionInfoSizeExW" => a!(get_file_version_info_size_ex_w),
        "GetFileVersionInfoSizeExA" => a!(get_file_version_info_size_ex_a),
        "GetFileVersionInfoW" => a!(get_file_version_info_w),
        "GetFileVersionInfoA" => a!(get_file_version_info_a),
        "GetFileVersionInfoExW" => a!(get_file_version_info_ex_w),
        "GetFileVersionInfoExA" => a!(get_file_version_info_ex_a),
        "VerQueryValueW" => a!(ver_query_value_w),
        "VerQueryValueA" => a!(ver_query_value_a),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_block_queries() {
        let b = builtin_version_block("kernel32.dll");
        unsafe {
            let (addr, len, text) = query(b.as_ptr(), "\\").unwrap();
            assert_eq!(len, 52);
            assert!(!text);
            assert_eq!(core::ptr::read_unaligned(addr as *const u32), 0xFEEF_04BD);
            let (addr, _, text) =
                query(b.as_ptr(), "\\StringFileInfo\\040904b0\\OriginalFilename").unwrap();
            assert!(text);
            assert_eq!(wide_ptr_to_string(addr as *const u16), "kernel32.dll");
            let (_, len, _) = query(b.as_ptr(), "\\VarFileInfo\\Translation").unwrap();
            assert_eq!(len, 4);
            assert!(query(b.as_ptr(), "\\StringFileInfo\\040904b0\\Nope").is_none());
        }
    }

    #[test]
    fn spec_and_logical() {
        assert!(match_spec("C:\\dir\\File.TXT", "*.txt"));
        assert!(match_spec("a.exe", "*.com; *.exe"));
        assert!(!match_spec("a.exe", "*.dll"));
        assert_eq!(join("C:\\a", "b"), "C:\\a\\b");
        assert_eq!(join("C:\\a\\", "\\b"), "C:\\a\\b");
        assert_eq!(join("C:\\a", "D:\\b"), "D:\\b");
        assert_eq!(combine("C:\\a\\x", "\\b"), "C:\\b");
        assert_eq!(combine("C:\\a", "b"), "C:\\a\\b");
    }
}
