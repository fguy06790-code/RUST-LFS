//! PE resources (.rsrc) of loaded modules: FindResource / LoadResource / LockResource /
//! SizeofResource and string tables for LoadString.

use std::os::raw::c_char;

use crate::winpath::{ansi_ptr_to_string, wide_ptr_to_string};
use crate::{kernel32, loader};

macro_rules! a {
    ($f:expr) => {
        $f as *const () as usize
    };
}

const RT_STRING: usize = 6;
const ERROR_RESOURCE_NOT_FOUND: u32 = 1814;

fn rd16(p: usize) -> u16 {
    unsafe { core::ptr::read_unaligned(p as *const u16) }
}

fn rd32(p: usize) -> u32 {
    unsafe { core::ptr::read_unaligned(p as *const u32) }
}

/// Start of the module's resource directory in memory.
fn resource_root(module: usize) -> Option<usize> {
    let base = if module == 0 {
        loader::get_module_handle(None)
    } else {
        module
    };
    if base == 0 || rd16(base) != 0x5A4D {
        return None;
    }
    let pe = base + rd32(base + 0x3C) as usize;
    let opt = pe + 24;
    if rd16(opt) != 0x020B || rd32(opt + 108) < 3 {
        return None;
    }
    let rva = rd32(opt + 112 + 2 * 8) as usize;
    if rva == 0 {
        return None;
    }
    Some(base + rva)
}

/// A resource name: numeric ID or (upper-cased) string.
#[derive(PartialEq, Eq)]
enum ResName {
    Id(u16),
    Name(String),
}

fn name_from_ptr(p: usize, wide: bool) -> ResName {
    if p >> 16 == 0 {
        return ResName::Id(p as u16);
    }
    let s = unsafe {
        if wide {
            wide_ptr_to_string(p as *const u16)
        } else {
            ansi_ptr_to_string(p as *const c_char)
        }
    };
    match s.strip_prefix('#').and_then(|n| n.parse::<u16>().ok()) {
        Some(id) => ResName::Id(id),
        None => ResName::Name(s.to_uppercase()),
    }
}

/// Finds the entry matching `want` in a resource directory (`None` = first entry).
/// Returns the raw OffsetToData field.
fn find_entry(root: usize, dir: usize, want: Option<&ResName>) -> Option<u32> {
    let named = rd16(dir + 12) as usize;
    let ids = rd16(dir + 14) as usize;
    for i in 0..named + ids {
        let e = dir + 16 + i * 8;
        let name = rd32(e);
        let off = rd32(e + 4);
        let matches = match want {
            None => true,
            Some(ResName::Id(id)) => name & 0x8000_0000 == 0 && (name & 0xFFFF) as u16 == *id,
            Some(ResName::Name(n)) => {
                if name & 0x8000_0000 == 0 {
                    false
                } else {
                    let s = root + (name & 0x7FFF_FFFF) as usize;
                    let len = rd16(s) as usize;
                    let units = unsafe { core::slice::from_raw_parts((s + 2) as *const u16, len) };
                    String::from_utf16_lossy(units).to_uppercase() == *n
                }
            }
        };
        if matches {
            return Some(off);
        }
    }
    None
}

/// Address of the IMAGE_RESOURCE_DATA_ENTRY (the HRSRC).
fn find_resource(
    module: usize,
    rtype: &ResName,
    name: &ResName,
    lang: Option<u16>,
) -> Option<usize> {
    let root = resource_root(module)?;
    let t = find_entry(root, root, Some(rtype))?;
    if t & 0x8000_0000 == 0 {
        return None;
    }
    let n = find_entry(root, root + (t & 0x7FFF_FFFF) as usize, Some(name))?;
    if n & 0x8000_0000 == 0 {
        return None;
    }
    let lang_dir = root + (n & 0x7FFF_FFFF) as usize;
    let l = lang
        .filter(|l| *l != 0)
        .and_then(|l| find_entry(root, lang_dir, Some(&ResName::Id(l))))
        .or_else(|| find_entry(root, lang_dir, None))?;
    if l & 0x8000_0000 != 0 {
        return None;
    }
    Some(root + l as usize)
}

fn module_base(module: usize) -> usize {
    if module == 0 {
        loader::get_module_handle(None)
    } else {
        module
    }
}

pub fn load_string(module: usize, id: u32) -> Option<String> {
    let block = ResName::Id(((id >> 4) + 1) as u16);
    let entry = find_resource(module, &ResName::Id(RT_STRING as u16), &block, None)?;
    let mut p = module_base(module) + rd32(entry) as usize;
    for _ in 0..(id & 15) {
        p += 2 + rd16(p) as usize * 2;
    }
    let len = rd16(p) as usize;
    if len == 0 {
        return None;
    }
    let units = unsafe { core::slice::from_raw_parts((p + 2) as *const u16, len) };
    Some(String::from_utf16_lossy(units))
}

extern "win64" fn find_resource_a(module: usize, name: usize, rtype: usize) -> usize {
    find_resource(
        module,
        &name_from_ptr(rtype, false),
        &name_from_ptr(name, false),
        None,
    )
    .unwrap_or_else(|| kernel32::fail(ERROR_RESOURCE_NOT_FOUND, 0))
}

extern "win64" fn find_resource_w(module: usize, name: usize, rtype: usize) -> usize {
    find_resource(
        module,
        &name_from_ptr(rtype, true),
        &name_from_ptr(name, true),
        None,
    )
    .unwrap_or_else(|| kernel32::fail(ERROR_RESOURCE_NOT_FOUND, 0))
}

extern "win64" fn find_resource_ex_a(module: usize, rtype: usize, name: usize, lang: u16) -> usize {
    find_resource(
        module,
        &name_from_ptr(rtype, false),
        &name_from_ptr(name, false),
        Some(lang),
    )
    .unwrap_or_else(|| kernel32::fail(ERROR_RESOURCE_NOT_FOUND, 0))
}

extern "win64" fn find_resource_ex_w(module: usize, rtype: usize, name: usize, lang: u16) -> usize {
    find_resource(
        module,
        &name_from_ptr(rtype, true),
        &name_from_ptr(name, true),
        Some(lang),
    )
    .unwrap_or_else(|| kernel32::fail(ERROR_RESOURCE_NOT_FOUND, 0))
}

extern "win64" fn load_resource(module: usize, hres: usize) -> usize {
    if hres == 0 {
        return 0;
    }
    module_base(module) + rd32(hres) as usize
}

extern "win64" fn lock_resource(hglobal: usize) -> usize {
    hglobal
}

extern "win64" fn sizeof_resource(_module: usize, hres: usize) -> u32 {
    if hres == 0 {
        0
    } else {
        rd32(hres + 4)
    }
}

extern "win64" fn free_resource(_h: usize) -> i32 {
    0
}

pub fn resolve(name: &str) -> Option<usize> {
    Some(match name {
        "FindResourceA" => a!(find_resource_a),
        "FindResourceW" => a!(find_resource_w),
        "FindResourceExA" => a!(find_resource_ex_a),
        "FindResourceExW" => a!(find_resource_ex_w),
        "LoadResource" => a!(load_resource),
        "LockResource" => a!(lock_resource),
        "SizeofResource" => a!(sizeof_resource),
        "FreeResource" => a!(free_resource),
        _ => return None,
    })
}
