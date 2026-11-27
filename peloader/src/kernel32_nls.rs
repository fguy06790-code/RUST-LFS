//! kernel32 code pages, character types, locales and date/time formatting.
//!
//! peloader reports UTF-8 (65001) as the ANSI and OEM code page, which Windows 10
//! supports and which keeps Linux text intact. The locale is en-US.

use std::os::raw::{c_char, c_void};

use crate::kernel32::{
    fail, filetime_now, filetime_to_systemtime, local_offset_secs, ERROR_INSUFFICIENT_BUFFER,
    ERROR_INVALID_PARAMETER, FILETIME_UNIX_EPOCH,
};
use crate::winpath::{ansi_ptr_to_string, copy_out_ansi, copy_out_wide, wide_ptr_to_string};

macro_rules! a {
    ($f:expr) => {
        $f as *const () as usize
    };
}

const CP_UTF8: u32 = 65001;
const LOCALE_EN_US: u32 = 0x409;
const ERROR_NO_UNICODE_TRANSLATION: u32 = 1113;
const MB_ERR_INVALID_CHARS: u32 = 0x8;

unsafe fn put<T>(p: *mut T, v: T) {
    if !p.is_null() {
        core::ptr::write_unaligned(p, v);
    }
}

fn effective_cp(cp: u32) -> u32 {
    match cp {
        0..=3 => CP_UTF8, // CP_ACP, CP_OEMCP, CP_MACCP, CP_THREAD_ACP
        other => other,
    }
}

/// Windows-1252 characters for bytes 0x80..0x9F (others are identical to Latin-1).
const CP1252_HIGH: [u16; 32] = [
    0x20AC, 0x0081, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039,
    0x0152, 0x008D, 0x017D, 0x008F, 0x0090, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014,
    0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0x009D, 0x017E, 0x0178,
];

fn decode(cp: u32, bytes: &[u8], strict: bool) -> Result<Vec<u16>, u32> {
    match effective_cp(cp) {
        CP_UTF8 => {
            if strict && std::str::from_utf8(bytes).is_err() {
                return Err(ERROR_NO_UNICODE_TRANSLATION);
            }
            Ok(String::from_utf8_lossy(bytes).encode_utf16().collect())
        }
        1252 => Ok(bytes
            .iter()
            .map(|b| {
                if (0x80..0xA0).contains(b) {
                    CP1252_HIGH[(*b - 0x80) as usize]
                } else {
                    *b as u16
                }
            })
            .collect()),
        _ => Ok(bytes.iter().map(|b| *b as u16).collect()),
    }
}

fn encode(cp: u32, units: &[u16], default: u8) -> (Vec<u8>, bool) {
    match effective_cp(cp) {
        CP_UTF8 => (String::from_utf16_lossy(units).into_bytes(), false),
        1252 => {
            let mut used = false;
            let out = units
                .iter()
                .map(|u| {
                    if *u < 0x80 || (0xA0..0x100).contains(u) {
                        *u as u8
                    } else if let Some(i) = CP1252_HIGH.iter().position(|c| c == u) {
                        0x80 + i as u8
                    } else {
                        used = true;
                        default
                    }
                })
                .collect();
            (out, used)
        }
        _ => {
            let mut used = false;
            let out = units
                .iter()
                .map(|u| {
                    if *u < 0x100 {
                        *u as u8
                    } else {
                        used = true;
                        default
                    }
                })
                .collect();
            (out, used)
        }
    }
}

extern "win64" fn multi_byte_to_wide_char(
    cp: u32,
    flags: u32,
    src: *const u8,
    src_len: i32,
    dst: *mut u16,
    dst_len: i32,
) -> i32 {
    if src.is_null() || dst_len < 0 || src_len == 0 {
        return fail(ERROR_INVALID_PARAMETER, 0);
    }
    let bytes = unsafe {
        if src_len < 0 {
            let n = std::ffi::CStr::from_ptr(src as *const c_char)
                .to_bytes_with_nul()
                .len();
            core::slice::from_raw_parts(src, n)
        } else {
            core::slice::from_raw_parts(src, src_len as usize)
        }
    };
    let units = match decode(cp, bytes, flags & MB_ERR_INVALID_CHARS != 0) {
        Ok(u) => u,
        Err(e) => return fail(e, 0),
    };
    if dst_len == 0 {
        return units.len() as i32;
    }
    if units.len() > dst_len as usize || dst.is_null() {
        return fail(ERROR_INSUFFICIENT_BUFFER, 0);
    }
    unsafe { core::ptr::copy_nonoverlapping(units.as_ptr(), dst, units.len()) };
    units.len() as i32
}

extern "win64" fn wide_char_to_multi_byte(
    cp: u32,
    _flags: u32,
    src: *const u16,
    src_len: i32,
    dst: *mut u8,
    dst_len: i32,
    default_char: *const c_char,
    used_default: *mut i32,
) -> i32 {
    if src.is_null() || dst_len < 0 || src_len == 0 {
        return fail(ERROR_INVALID_PARAMETER, 0);
    }
    let units = unsafe {
        if src_len < 0 {
            let mut n = 0;
            while *src.add(n) != 0 {
                n += 1;
            }
            core::slice::from_raw_parts(src, n + 1)
        } else {
            core::slice::from_raw_parts(src, src_len as usize)
        }
    };
    let def = if default_char.is_null() {
        b'?'
    } else {
        unsafe { *default_char as u8 }
    };
    let (bytes, used) = encode(cp, units, def);
    unsafe { put(used_default, used as i32) };
    if dst_len == 0 {
        return bytes.len() as i32;
    }
    if bytes.len() > dst_len as usize || dst.is_null() {
        return fail(ERROR_INSUFFICIENT_BUFFER, 0);
    }
    unsafe { core::ptr::copy_nonoverlapping(bytes.as_ptr(), dst, bytes.len()) };
    bytes.len() as i32
}

extern "win64" fn get_acp() -> u32 {
    CP_UTF8
}

fn valid_cp(cp: u32) -> bool {
    matches!(
        effective_cp(cp),
        CP_UTF8 | 1252 | 28591 | 20127 | 437 | 850 | 1200 | 1201 | 65000
    )
}

extern "win64" fn is_valid_code_page(cp: u32) -> i32 {
    valid_cp(cp) as i32
}

unsafe fn fill_cpinfo(cp: u32, info: *mut u8) -> bool {
    if info.is_null() || !valid_cp(cp) {
        return false;
    }
    core::ptr::write_bytes(info, 0, 20);
    put(
        info as *mut u32,
        if effective_cp(cp) == CP_UTF8 { 4 } else { 1 },
    );
    put(info.add(4), b'?');
    true
}

extern "win64" fn get_cp_info(cp: u32, info: *mut u8) -> i32 {
    if unsafe { fill_cpinfo(cp, info) } {
        1
    } else {
        fail(ERROR_INVALID_PARAMETER, 0)
    }
}

extern "win64" fn get_cp_info_ex_w(cp: u32, _flags: u32, info: *mut u8) -> i32 {
    if !unsafe { fill_cpinfo(cp, info) } {
        return fail(ERROR_INVALID_PARAMETER, 0);
    }
    let name = if effective_cp(cp) == CP_UTF8 {
        "65001 (UTF-8)"
    } else {
        "1252 (ANSI - Latin I)"
    };
    unsafe {
        put(info.add(18) as *mut u16, b'?' as u16);
        put(info.add(20) as *mut u32, effective_cp(cp));
        copy_out_wide(name, info.add(24) as *mut u16, 260);
    }
    1
}

extern "win64" fn get_cp_info_ex_a(cp: u32, _flags: u32, info: *mut u8) -> i32 {
    if !unsafe { fill_cpinfo(cp, info) } {
        return fail(ERROR_INVALID_PARAMETER, 0);
    }
    unsafe {
        put(info.add(18) as *mut u16, b'?' as u16);
        put(info.add(20) as *mut u32, effective_cp(cp));
        copy_out_ansi("65001 (UTF-8)", info.add(24) as *mut c_char, 260);
    }
    1
}

extern "win64" fn is_dbcs_lead_byte(_b: u8) -> i32 {
    0
}

extern "win64" fn is_dbcs_lead_byte_ex(_cp: u32, _b: u8) -> i32 {
    0
}

// --- Character types --------------------------------------------------------------

fn ctype1(c: u16) -> u16 {
    let ch = char::from_u32(c as u32).unwrap_or('\u{FFFD}');
    let mut t = 0x200; // C1_DEFINED
    if ch.is_uppercase() {
        t |= 0x1;
    }
    if ch.is_lowercase() {
        t |= 0x2;
    }
    if ch.is_ascii_digit() {
        t |= 0x4;
    }
    if ch.is_whitespace() {
        t |= 0x8;
    }
    if ch.is_ascii_punctuation()
        || (!ch.is_alphanumeric() && !ch.is_whitespace() && !ch.is_control() && c > 0x7F)
    {
        t |= 0x10;
    }
    if ch.is_control() {
        t |= 0x20;
    }
    if ch == ' ' || ch == '\t' {
        t |= 0x40;
    }
    if ch.is_ascii_hexdigit() {
        t |= 0x80;
    }
    if ch.is_alphabetic() {
        t |= 0x100;
    }
    t
}

fn ctype_for(info_type: u32, c: u16) -> u16 {
    match info_type {
        1 => ctype1(c),
        2 => {
            // CT_CTYPE2: bidi category (left-to-right for letters, European number for digits...)
            let ch = char::from_u32(c as u32).unwrap_or(' ');
            if ch.is_alphabetic() {
                1
            } else if ch.is_ascii_digit() {
                3
            } else if ch.is_whitespace() {
                10
            } else {
                11
            }
        }
        4 => {
            // CT_CTYPE3
            let ch = char::from_u32(c as u32).unwrap_or(' ');
            let mut t = 0;
            if ch.is_alphabetic() {
                t |= 0x8000;
            }
            if c < 0x80 {
                t |= 0x0040; // C3_HALFWIDTH
            }
            t
        }
        _ => 0,
    }
}

unsafe fn string_type_w(info_type: u32, src: *const u16, len: i32, out: *mut u16) -> i32 {
    if src.is_null() || out.is_null() {
        return fail(ERROR_INVALID_PARAMETER, 0);
    }
    let n = if len < 0 {
        let mut n = 0;
        while *src.add(n) != 0 {
            n += 1;
        }
        n + 1
    } else {
        len as usize
    };
    for i in 0..n {
        *out.add(i) = ctype_for(info_type, *src.add(i));
    }
    1
}

extern "win64" fn get_string_type_w(
    info_type: u32,
    src: *const u16,
    len: i32,
    out: *mut u16,
) -> i32 {
    unsafe { string_type_w(info_type, src, len, out) }
}

extern "win64" fn get_string_type_ex_w(
    _lcid: u32,
    info_type: u32,
    src: *const u16,
    len: i32,
    out: *mut u16,
) -> i32 {
    unsafe { string_type_w(info_type, src, len, out) }
}

extern "win64" fn get_string_type_a(
    _lcid: u32,
    info_type: u32,
    src: *const u8,
    len: i32,
    out: *mut u16,
) -> i32 {
    if src.is_null() || out.is_null() {
        return fail(ERROR_INVALID_PARAMETER, 0);
    }
    let n = if len < 0 {
        unsafe {
            std::ffi::CStr::from_ptr(src as *const c_char)
                .to_bytes()
                .len()
                + 1
        }
    } else {
        len as usize
    };
    for i in 0..n {
        unsafe { *out.add(i) = ctype_for(info_type, *src.add(i) as u16) };
    }
    1
}

// --- Case mapping & comparison ---------------------------------------------------

const LCMAP_LOWERCASE: u32 = 0x100;
const LCMAP_UPPERCASE: u32 = 0x200;
const LCMAP_SORTKEY: u32 = 0x400;
const LCMAP_BYTEREV: u32 = 0x800;
const NORM_IGNORECASE: u32 = 0x1;
const LINGUISTIC_IGNORECASE: u32 = 0x10;

unsafe fn slice_w<'a>(p: *const u16, len: i32) -> &'a [u16] {
    if p.is_null() {
        return &[];
    }
    if len < 0 {
        let mut n = 0;
        while *p.add(n) != 0 {
            n += 1;
        }
        core::slice::from_raw_parts(p, n)
    } else {
        core::slice::from_raw_parts(p, len as usize)
    }
}

fn map_units(flags: u32, src: &[u16]) -> Vec<u16> {
    let s = String::from_utf16_lossy(src);
    let mapped = if flags & LCMAP_LOWERCASE != 0 {
        s.to_lowercase()
    } else if flags & LCMAP_UPPERCASE != 0 {
        s.to_uppercase()
    } else {
        s
    };
    let mut units: Vec<u16> = mapped.encode_utf16().collect();
    if units.len() != src.len() && flags & (LCMAP_LOWERCASE | LCMAP_UPPERCASE) != 0 {
        // Keep 1:1 lengths like Windows' simple case mapping.
        units = src
            .iter()
            .map(|u| {
                let c = char::from_u32(*u as u32).unwrap_or('?');
                let m: Vec<char> = if flags & LCMAP_LOWERCASE != 0 {
                    c.to_lowercase().collect()
                } else {
                    c.to_uppercase().collect()
                };
                if m.len() == 1 && (m[0] as u32) < 0x10000 {
                    m[0] as u16
                } else {
                    *u
                }
            })
            .collect();
    }
    if flags & LCMAP_BYTEREV != 0 {
        units = units.iter().map(|u| u.swap_bytes()).collect();
    }
    units
}

unsafe fn lc_map_w(flags: u32, src: *const u16, src_len: i32, dst: *mut u16, dst_len: i32) -> i32 {
    let input = slice_w(src, src_len);
    let with_nul = src_len < 0;
    if flags & LCMAP_SORTKEY != 0 {
        let lower = map_units(LCMAP_LOWERCASE, input);
        let mut key: Vec<u8> = lower.iter().flat_map(|u| u.to_be_bytes()).collect();
        key.extend_from_slice(&[1, 1, 1, 1, 0]);
        if dst_len == 0 {
            return key.len() as i32;
        }
        if key.len() > dst_len as usize {
            return fail(ERROR_INSUFFICIENT_BUFFER, 0);
        }
        core::ptr::copy_nonoverlapping(key.as_ptr(), dst as *mut u8, key.len());
        return key.len() as i32;
    }
    let mut out = map_units(flags, input);
    if with_nul {
        out.push(0);
    }
    if dst_len == 0 {
        return out.len() as i32;
    }
    if out.len() > dst_len as usize || dst.is_null() {
        return fail(ERROR_INSUFFICIENT_BUFFER, 0);
    }
    core::ptr::copy_nonoverlapping(out.as_ptr(), dst, out.len());
    out.len() as i32
}

extern "win64" fn lc_map_string_w(
    _lcid: u32,
    flags: u32,
    src: *const u16,
    src_len: i32,
    dst: *mut u16,
    dst_len: i32,
) -> i32 {
    unsafe { lc_map_w(flags, src, src_len, dst, dst_len) }
}

extern "win64" fn lc_map_string_ex(
    _name: *const u16,
    flags: u32,
    src: *const u16,
    src_len: i32,
    dst: *mut u16,
    dst_len: i32,
    _v: *mut c_void,
    _r: *mut c_void,
    _p: usize,
) -> i32 {
    unsafe { lc_map_w(flags, src, src_len, dst, dst_len) }
}

extern "win64" fn lc_map_string_a(
    _lcid: u32,
    flags: u32,
    src: *const u8,
    src_len: i32,
    dst: *mut u8,
    dst_len: i32,
) -> i32 {
    let bytes = unsafe {
        if src_len < 0 {
            std::ffi::CStr::from_ptr(src as *const c_char).to_bytes_with_nul()
        } else {
            core::slice::from_raw_parts(src, src_len as usize)
        }
    };
    let s = String::from_utf8_lossy(bytes);
    let out: Vec<u8> = if flags & LCMAP_SORTKEY != 0 {
        let mut k = s.to_lowercase().into_bytes();
        k.push(0);
        k
    } else if flags & LCMAP_LOWERCASE != 0 {
        s.to_lowercase().into_bytes()
    } else if flags & LCMAP_UPPERCASE != 0 {
        s.to_uppercase().into_bytes()
    } else {
        s.into_owned().into_bytes()
    };
    if dst_len == 0 {
        return out.len() as i32;
    }
    if out.len() > dst_len as usize || dst.is_null() {
        return fail(ERROR_INSUFFICIENT_BUFFER, 0);
    }
    unsafe { core::ptr::copy_nonoverlapping(out.as_ptr(), dst, out.len()) };
    out.len() as i32
}

fn compare(flags: u32, a: &str, b: &str) -> i32 {
    use std::cmp::Ordering::*;
    let ignore = flags & (NORM_IGNORECASE | LINGUISTIC_IGNORECASE) != 0;
    let primary = a.to_lowercase().cmp(&b.to_lowercase());
    let ord = if primary != Equal || ignore {
        primary
    } else {
        // Same letters: lower case sorts before upper case (Windows linguistic order).
        b.cmp(a)
    };
    match ord {
        Less => 1,
        Equal => 2,
        Greater => 3,
    }
}

extern "win64" fn compare_string_w(
    _lcid: u32,
    flags: u32,
    s1: *const u16,
    l1: i32,
    s2: *const u16,
    l2: i32,
) -> i32 {
    let (a, b) = unsafe {
        (
            String::from_utf16_lossy(slice_w(s1, l1)),
            String::from_utf16_lossy(slice_w(s2, l2)),
        )
    };
    compare(flags, &a, &b)
}

extern "win64" fn compare_string_ex(
    _name: *const u16,
    flags: u32,
    s1: *const u16,
    l1: i32,
    s2: *const u16,
    l2: i32,
    _v: *mut c_void,
    _r: *mut c_void,
    _p: usize,
) -> i32 {
    compare_string_w(0, flags, s1, l1, s2, l2)
}

extern "win64" fn compare_string_a(
    _lcid: u32,
    flags: u32,
    s1: *const u8,
    l1: i32,
    s2: *const u8,
    l2: i32,
) -> i32 {
    let get = |p: *const u8, l: i32| unsafe {
        if l < 0 {
            ansi_ptr_to_string(p as *const c_char)
        } else {
            String::from_utf8_lossy(core::slice::from_raw_parts(p, l as usize)).into_owned()
        }
    };
    compare(flags, &get(s1, l1), &get(s2, l2))
}

extern "win64" fn compare_string_ordinal(
    s1: *const u16,
    l1: i32,
    s2: *const u16,
    l2: i32,
    ignore_case: i32,
) -> i32 {
    let (a, b) = unsafe { (slice_w(s1, l1), slice_w(s2, l2)) };
    let ord = if ignore_case != 0 {
        map_units(LCMAP_UPPERCASE, a).cmp(&map_units(LCMAP_UPPERCASE, b))
    } else {
        a.cmp(b)
    };
    match ord {
        std::cmp::Ordering::Less => 1,
        std::cmp::Ordering::Equal => 2,
        std::cmp::Ordering::Greater => 3,
    }
}

// --- Locale information --------------------------------------------------------------

const DAYS: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];
const MONTHS: [&str; 12] = [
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

fn locale_value(lctype: u32) -> Option<String> {
    let t = lctype & 0x0FFF_FFFF & !0x0010_0000;
    Some(
        match t {
            0x01 | 0x09 => "0409",
            0x02 => "English (United States)",
            0x03 => "ENU",
            0x04 | 0x1001 => "English",
            0x05 | 0x0A => "1",
            0x06 | 0x08 | 0x1002 => "United States",
            0x07 => "USA",
            0x0B | 0x1004 => "65001",
            0x1011 => "10000",
            0x0C => ",",
            0x0D => "1",
            0x0E | 0x16 => ".",
            0x0F | 0x17 => ",",
            0x10 | 0x18 => "3;0",
            0x11 | 0x19 | 0x1A => "2",
            0x12 => "1",
            0x13 => "0123456789",
            0x14 => "$",
            0x15 => "USD",
            0x1B | 0x1C => "0",
            0x1D => "/",
            0x1E => ":",
            0x1F => "M/d/yyyy",
            0x20 => "dddd, MMMM d, yyyy",
            0x21 | 0x22 | 0x23 | 0x25 | 0x26 | 0x27 => "0",
            0x24 => "1",
            0x28 => "AM",
            0x29 => "PM",
            0x2A..=0x30 => return Some(DAYS[(t - 0x2A) as usize].to_string()),
            0x31..=0x37 => return Some(DAYS[(t - 0x31) as usize][..3].to_string()),
            0x38..=0x43 => return Some(MONTHS[(t - 0x38) as usize].to_string()),
            0x44..=0x4F => return Some(MONTHS[(t - 0x44) as usize][..3].to_string()),
            0x50 => "",
            0x51 => "-",
            0x52 => "3",
            0x53 => "0",
            0x54 | 0x56 => "1",
            0x55 | 0x57 => "0",
            0x59 | 0x6D => "en",
            0x5A => "US",
            0x5C | 0x7B => "en-US",
            0x67 => "eng",
            0x68 => "USA",
            0x70 => "0",
            0x79 => "h:mm tt",
            0x1003 => "h:mm:ss tt",
            0x1007 | 0x1008 => "US Dollar",
            0x100C => "6",
            0x100D => "0",
            _ => return None,
        }
        .to_string(),
    )
}

const LOCALE_RETURN_NUMBER: u32 = 0x2000_0000;

unsafe fn locale_info_w(lctype: u32, buf: *mut u16, len: i32) -> i32 {
    let Some(v) = locale_value(lctype) else {
        return fail(ERROR_INVALID_PARAMETER, 0);
    };
    if lctype & LOCALE_RETURN_NUMBER != 0 {
        if len < 2 && len != 0 {
            return fail(ERROR_INSUFFICIENT_BUFFER, 0);
        }
        if len != 0 {
            put(buf as *mut u32, v.parse::<u32>().unwrap_or(0));
        }
        return 2;
    }
    let need = v.encode_utf16().count() as i32 + 1;
    if len == 0 {
        return need;
    }
    if need > len || buf.is_null() {
        return fail(ERROR_INSUFFICIENT_BUFFER, 0);
    }
    copy_out_wide(&v, buf, len as u32);
    need
}

extern "win64" fn get_locale_info_w(_lcid: u32, lctype: u32, buf: *mut u16, len: i32) -> i32 {
    unsafe { locale_info_w(lctype, buf, len) }
}

extern "win64" fn get_locale_info_ex(
    _name: *const u16,
    lctype: u32,
    buf: *mut u16,
    len: i32,
) -> i32 {
    unsafe { locale_info_w(lctype, buf, len) }
}

extern "win64" fn get_locale_info_a(_lcid: u32, lctype: u32, buf: *mut c_char, len: i32) -> i32 {
    let Some(v) = locale_value(lctype) else {
        return fail(ERROR_INVALID_PARAMETER, 0);
    };
    let need = v.len() as i32 + 1;
    if len == 0 {
        return need;
    }
    if need > len || buf.is_null() {
        return fail(ERROR_INSUFFICIENT_BUFFER, 0);
    }
    unsafe { copy_out_ansi(&v, buf, len as u32) };
    need
}

extern "win64" fn get_user_default_lcid() -> u32 {
    LOCALE_EN_US
}

extern "win64" fn get_user_default_lang_id() -> u16 {
    LOCALE_EN_US as u16
}

extern "win64" fn get_user_default_locale_name(buf: *mut u16, len: i32) -> i32 {
    if len < 6 || buf.is_null() {
        return fail(ERROR_INSUFFICIENT_BUFFER, 0);
    }
    unsafe { copy_out_wide("en-US", buf, len as u32) };
    6
}

extern "win64" fn locale_name_to_lcid(_name: *const u16, _flags: u32) -> u32 {
    LOCALE_EN_US
}

extern "win64" fn lcid_to_locale_name(_lcid: u32, buf: *mut u16, len: i32, _flags: u32) -> i32 {
    if len == 0 {
        return 6;
    }
    get_user_default_locale_name(buf, len)
}

extern "win64" fn is_valid_locale(_lcid: u32, _flags: u32) -> i32 {
    1
}

extern "win64" fn is_valid_locale_name(_name: *const u16) -> i32 {
    1
}

extern "win64" fn resolve_locale_name(_name: *const u16, buf: *mut u16, len: i32) -> i32 {
    get_user_default_locale_name(buf, len)
}

extern "win64" fn enum_system_locales_a(proc_: usize, _flags: u32) -> i32 {
    if proc_ != 0 {
        let f: extern "win64" fn(*const c_char) -> i32 = unsafe { core::mem::transmute(proc_) };
        f(c"00000409".as_ptr());
    }
    1
}

extern "win64" fn enum_system_locales_w(proc_: usize, _flags: u32) -> i32 {
    if proc_ != 0 {
        let name: Vec<u16> = "00000409\0".encode_utf16().collect();
        let f: extern "win64" fn(*const u16) -> i32 = unsafe { core::mem::transmute(proc_) };
        f(name.as_ptr());
    }
    1
}

extern "win64" fn enum_system_locales_ex(
    proc_: usize,
    flags: u32,
    lparam: usize,
    _res: *mut c_void,
) -> i32 {
    if proc_ != 0 {
        let name: Vec<u16> = "en-US\0".encode_utf16().collect();
        let f: extern "win64" fn(*const u16, u32, usize) -> i32 =
            unsafe { core::mem::transmute(proc_) };
        f(name.as_ptr(), flags, lparam);
    }
    1
}

// --- Date / time formatting ---------------------------------------------------------

fn local_systemtime_now() -> [u16; 8] {
    let ft = filetime_now();
    let unix = (ft as i64 - FILETIME_UNIX_EPOCH as i64) / 10_000_000;
    filetime_to_systemtime((ft as i64 + local_offset_secs(unix) * 10_000_000) as u64)
}

/// Expands a Windows date/time picture ("M/d/yyyy", "h:mm:ss tt", quoted text...).
fn format_picture(pic: &str, st: &[u16; 8], date: bool) -> String {
    let chars: Vec<char> = pic.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\'' {
            i += 1;
            while i < chars.len() && chars[i] != '\'' {
                out.push(chars[i]);
                i += 1;
            }
            i += 1;
            continue;
        }
        let mut n = 1;
        while i + n < chars.len() && chars[i + n] == c {
            n += 1;
        }
        let dow = if st[2] == 0 { 6 } else { st[2] as usize - 1 };
        match (c, date) {
            ('d', true) => match n {
                1 => out.push_str(&st[3].to_string()),
                2 => out.push_str(&format!("{:02}", st[3])),
                3 => out.push_str(&DAYS[dow][..3]),
                _ => out.push_str(DAYS[dow]),
            },
            ('M', true) => match n {
                1 => out.push_str(&st[1].to_string()),
                2 => out.push_str(&format!("{:02}", st[1])),
                3 => out.push_str(&MONTHS[(st[1].max(1) - 1) as usize][..3]),
                _ => out.push_str(MONTHS[(st[1].max(1) - 1) as usize]),
            },
            ('y', true) => match n {
                1 => out.push_str(&(st[0] % 100).to_string()),
                2 => out.push_str(&format!("{:02}", st[0] % 100)),
                _ => out.push_str(&st[0].to_string()),
            },
            ('g', true) => out.push_str("A.D."),
            ('h', false) => {
                let h = if st[4].is_multiple_of(12) {
                    12
                } else {
                    st[4] % 12
                };
                out.push_str(&if n == 1 {
                    h.to_string()
                } else {
                    format!("{:02}", h)
                });
            }
            ('H', false) => out.push_str(&if n == 1 {
                st[4].to_string()
            } else {
                format!("{:02}", st[4])
            }),
            ('m', false) => out.push_str(&if n == 1 {
                st[5].to_string()
            } else {
                format!("{:02}", st[5])
            }),
            ('s', false) => out.push_str(&if n == 1 {
                st[6].to_string()
            } else {
                format!("{:02}", st[6])
            }),
            ('t', false) => {
                let s = if st[4] < 12 { "AM" } else { "PM" };
                out.push_str(if n == 1 { &s[..1] } else { s });
            }
            _ => {
                for _ in 0..n {
                    out.push(c);
                }
            }
        }
        i += n;
    }
    out
}

unsafe fn date_time_format(st: *const u16, fmt: Option<String>, flags: u32, date: bool) -> String {
    let t = if st.is_null() {
        local_systemtime_now()
    } else {
        let mut t = [0u16; 8];
        core::ptr::copy_nonoverlapping(st, t.as_mut_ptr(), 8);
        t
    };
    let pic = fmt.unwrap_or_else(|| {
        if date {
            if flags & 2 != 0 {
                "dddd, MMMM d, yyyy"
            } else {
                "M/d/yyyy"
            }
            .to_string()
        } else if flags & 2 != 0 {
            "h:mm tt".to_string()
        } else {
            "h:mm:ss tt".to_string()
        }
    });
    format_picture(&pic, &t, date)
}

fn out_w(s: &str, buf: *mut u16, len: i32) -> i32 {
    let need = s.encode_utf16().count() as i32 + 1;
    if len == 0 {
        return need;
    }
    if need > len || buf.is_null() {
        return fail(ERROR_INSUFFICIENT_BUFFER, 0);
    }
    unsafe { copy_out_wide(s, buf, len as u32) };
    need
}

fn out_a(s: &str, buf: *mut c_char, len: i32) -> i32 {
    let need = s.len() as i32 + 1;
    if len == 0 {
        return need;
    }
    if need > len || buf.is_null() {
        return fail(ERROR_INSUFFICIENT_BUFFER, 0);
    }
    unsafe { copy_out_ansi(s, buf, len as u32) };
    need
}

fn opt_w(p: *const u16) -> Option<String> {
    if p.is_null() {
        None
    } else {
        Some(unsafe { wide_ptr_to_string(p) })
    }
}

fn opt_a(p: *const c_char) -> Option<String> {
    if p.is_null() {
        None
    } else {
        Some(unsafe { ansi_ptr_to_string(p) })
    }
}

extern "win64" fn get_date_format_w(
    _lcid: u32,
    flags: u32,
    st: *const u16,
    fmt: *const u16,
    buf: *mut u16,
    len: i32,
) -> i32 {
    out_w(
        &unsafe { date_time_format(st, opt_w(fmt), flags, true) },
        buf,
        len,
    )
}

extern "win64" fn get_date_format_a(
    _lcid: u32,
    flags: u32,
    st: *const u16,
    fmt: *const c_char,
    buf: *mut c_char,
    len: i32,
) -> i32 {
    out_a(
        &unsafe { date_time_format(st, opt_a(fmt), flags, true) },
        buf,
        len,
    )
}

extern "win64" fn get_date_format_ex(
    _name: *const u16,
    flags: u32,
    st: *const u16,
    fmt: *const u16,
    buf: *mut u16,
    len: i32,
    _cal: *const u16,
) -> i32 {
    get_date_format_w(0, flags, st, fmt, buf, len)
}

extern "win64" fn get_time_format_w(
    _lcid: u32,
    flags: u32,
    st: *const u16,
    fmt: *const u16,
    buf: *mut u16,
    len: i32,
) -> i32 {
    out_w(
        &unsafe { date_time_format(st, opt_w(fmt), flags, false) },
        buf,
        len,
    )
}

extern "win64" fn get_time_format_a(
    _lcid: u32,
    flags: u32,
    st: *const u16,
    fmt: *const c_char,
    buf: *mut c_char,
    len: i32,
) -> i32 {
    out_a(
        &unsafe { date_time_format(st, opt_a(fmt), flags, false) },
        buf,
        len,
    )
}

extern "win64" fn get_time_format_ex(
    _name: *const u16,
    flags: u32,
    st: *const u16,
    fmt: *const u16,
    buf: *mut u16,
    len: i32,
) -> i32 {
    get_time_format_w(0, flags, st, fmt, buf, len)
}

pub fn resolve(name: &str) -> Option<usize> {
    Some(match name {
        "MultiByteToWideChar" => a!(multi_byte_to_wide_char),
        "WideCharToMultiByte" => a!(wide_char_to_multi_byte),
        "GetACP" | "GetOEMCP" => a!(get_acp),
        "IsValidCodePage" => a!(is_valid_code_page),
        "GetCPInfo" => a!(get_cp_info),
        "GetCPInfoExW" => a!(get_cp_info_ex_w),
        "GetCPInfoExA" => a!(get_cp_info_ex_a),
        "IsDBCSLeadByte" => a!(is_dbcs_lead_byte),
        "IsDBCSLeadByteEx" => a!(is_dbcs_lead_byte_ex),
        "GetStringTypeW" => a!(get_string_type_w),
        "GetStringTypeExW" => a!(get_string_type_ex_w),
        "GetStringTypeA" | "GetStringTypeExA" => a!(get_string_type_a),
        "LCMapStringW" => a!(lc_map_string_w),
        "LCMapStringEx" => a!(lc_map_string_ex),
        "LCMapStringA" => a!(lc_map_string_a),
        "CompareStringW" => a!(compare_string_w),
        "CompareStringEx" => a!(compare_string_ex),
        "CompareStringA" => a!(compare_string_a),
        "CompareStringOrdinal" => a!(compare_string_ordinal),
        "GetLocaleInfoW" => a!(get_locale_info_w),
        "GetLocaleInfoEx" => a!(get_locale_info_ex),
        "GetLocaleInfoA" => a!(get_locale_info_a),
        "GetUserDefaultLCID" | "GetSystemDefaultLCID" => a!(get_user_default_lcid),
        "GetUserDefaultLangID"
        | "GetSystemDefaultLangID"
        | "GetUserDefaultUILanguage"
        | "GetSystemDefaultUILanguage"
        | "GetThreadUILanguage" => a!(get_user_default_lang_id),
        "GetUserDefaultLocaleName" | "GetSystemDefaultLocaleName" => {
            a!(get_user_default_locale_name)
        }
        "LocaleNameToLCID" => a!(locale_name_to_lcid),
        "LCIDToLocaleName" => a!(lcid_to_locale_name),
        "IsValidLocale" => a!(is_valid_locale),
        "IsValidLocaleName" => a!(is_valid_locale_name),
        "ResolveLocaleName" => a!(resolve_locale_name),
        "EnumSystemLocalesA" => a!(enum_system_locales_a),
        "EnumSystemLocalesW" => a!(enum_system_locales_w),
        "EnumSystemLocalesEx" => a!(enum_system_locales_ex),
        "GetDateFormatW" => a!(get_date_format_w),
        "GetDateFormatA" => a!(get_date_format_a),
        "GetDateFormatEx" => a!(get_date_format_ex),
        "GetTimeFormatW" => a!(get_time_format_w),
        "GetTimeFormatA" => a!(get_time_format_a),
        "GetTimeFormatEx" => a!(get_time_format_ex),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn date_pictures() {
        // 2026-11-26 is a Thursday (wDayOfWeek = 4)
        let st = [2026u16, 11, 4, 26, 15, 7, 9, 0];
        assert_eq!(format_picture("M/d/yyyy", &st, true), "11/26/2026");
        assert_eq!(
            format_picture("dddd, MMMM d, yyyy", &st, true),
            "Thursday, November 26, 2026"
        );
        assert_eq!(format_picture("h:mm:ss tt", &st, false), "3:07:09 PM");
    }

    #[test]
    fn cp1252_round_trip() {
        let units = decode(1252, &[0x80, b'A', 0xE9], false).unwrap();
        assert_eq!(units, vec![0x20AC, 0x41, 0xE9]);
        assert_eq!(encode(1252, &units, b'?').0, vec![0x80, b'A', 0xE9]);
    }
}
