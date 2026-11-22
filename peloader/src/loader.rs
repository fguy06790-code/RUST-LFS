//! Maps PE32+ executables and external DLLs (e.g. LiberNT/Win32 DLLs) into Linux
//! virtual memory, applies base relocations, parses Export Directories + forwarders,
//! resolves recursive IAT imports, sets page permissions, runs DllMain, and jumps to entry.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::os::raw::{c_int, c_void};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use crate::pe::{
    PeFile, IMAGE_DIRECTORY_ENTRY_BASERELOC, IMAGE_DIRECTORY_ENTRY_EXPORT,
    IMAGE_DIRECTORY_ENTRY_IMPORT, IMAGE_REL_BASED_ABSOLUTE, IMAGE_REL_BASED_DIR64,
    IMAGE_REL_BASED_HIGHLOW, IMAGE_SCN_MEM_EXECUTE, IMAGE_SCN_MEM_READ, IMAGE_SCN_MEM_WRITE,
};
use crate::sys;
use crate::win32;

const PAGE_SIZE: usize = 4096;
const DLL_PROCESS_ATTACH: u32 = 1;

static DLL_DIRS: OnceLock<Mutex<Vec<PathBuf>>> = OnceLock::new();
static PREFER_NATIVE: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
static MODULES: OnceLock<Mutex<ModuleRegistry>> = OnceLock::new();

#[derive(Default)]
struct ModuleRegistry {
    by_name: HashMap<String, LoadedModuleRecord>,
    by_base: HashMap<usize, String>,
}

#[derive(Clone)]
struct LoadedModuleRecord {
    base: usize,
    exports_by_name: HashMap<String, ExportTarget>,
    exports_by_ordinal: HashMap<u16, ExportTarget>,
}

#[derive(Clone)]
enum ExportTarget {
    Address(usize),
    Forwarder(String, String), // (dll_name, func_name)
}

fn align_up(val: usize, align: usize) -> usize {
    (val + align - 1) & !(align - 1)
}

fn normalize_dll_key(name: &str) -> String {
    let lower = name.to_ascii_lowercase();
    let base = lower
        .rsplit(|c| c == '/' || c == '\\')
        .next()
        .unwrap_or(&lower);
    if base.ends_with(".dll") {
        base.to_string()
    } else {
        format!("{}.dll", base)
    }
}

fn dll_dirs() -> &'static Mutex<Vec<PathBuf>> {
    DLL_DIRS.get_or_init(|| {
        let mut dirs = Vec::new();
        if let Ok(env_paths) = std::env::var("PELOADER_DLL_PATH") {
            for p in env_paths.split(':') {
                if !p.is_empty() {
                    dirs.push(PathBuf::from(p));
                }
            }
        }
        dirs.push(PathBuf::from("/usr/lib/peloader/sys32"));
        dirs.push(PathBuf::from("/usr/local/lib/peloader/sys32"));
        dirs.push(PathBuf::from("."));
        Mutex::new(dirs)
    })
}

fn prefer_native_set() -> &'static Mutex<HashSet<String>> {
    PREFER_NATIVE.get_or_init(|| Mutex::new(HashSet::new()))
}

fn modules() -> &'static Mutex<ModuleRegistry> {
    MODULES.get_or_init(|| Mutex::new(ModuleRegistry::default()))
}

pub fn add_dll_search_dir(dir: PathBuf) {
    if let Ok(mut list) = dll_dirs().lock() {
        list.insert(0, dir);
    }
}

pub fn add_prefer_native(dll_name: &str) {
    if let Ok(mut set) = prefer_native_set().lock() {
        set.insert(normalize_dll_key(dll_name));
    }
}

fn is_prefer_native(dll_name: &str) -> bool {
    let key = normalize_dll_key(dll_name);
    prefer_native_set()
        .lock()
        .map(|s| s.contains(&key))
        .unwrap_or(false)
}

fn find_dll_on_disk(dll_name: &str) -> Option<PathBuf> {
    let direct = Path::new(dll_name);
    if direct.is_file() {
        return Some(direct.to_path_buf());
    }
    let key = normalize_dll_key(dll_name);
    let dirs = dll_dirs().lock().ok()?.clone();
    for dir in dirs {
        let exact = dir.join(&key);
        if exact.is_file() {
            return Some(exact);
        }
        // Case-insensitive directory scan for Windows DLL names on Linux ext4
        if let Ok(rd) = fs::read_dir(&dir) {
            for entry in rd.flatten() {
                let fname = entry.file_name().to_string_lossy().to_ascii_lowercase();
                if fname == key && entry.path().is_file() {
                    return Some(entry.path());
                }
            }
        }
    }
    None
}

pub fn find_loaded_module_base(dll_name: &str) -> Option<usize> {
    let key = normalize_dll_key(dll_name);
    modules()
        .lock()
        .ok()
        .and_then(|reg| reg.by_name.get(&key).map(|m| m.base))
}

fn resolve_export_target(target: ExportTarget, trace: bool) -> Result<usize, String> {
    match target {
        ExportTarget::Address(addr) => Ok(addr),
        ExportTarget::Forwarder(dll, func) => resolve_symbol(&dll, &func, trace),
    }
}

pub fn get_export_by_name(module_base: usize, func_name: &str) -> Option<usize> {
    let target = {
        let reg = modules().lock().ok()?;
        let key = reg.by_base.get(&module_base)?;
        let rec = reg.by_name.get(key)?;
        rec.exports_by_name.get(func_name).cloned()?
    };
    resolve_export_target(target, false).ok()
}

pub fn get_export_by_ordinal(module_base: usize, ordinal: u16) -> Option<usize> {
    let target = {
        let reg = modules().lock().ok()?;
        let key = reg.by_base.get(&module_base)?;
        let rec = reg.by_name.get(key)?;
        rec.exports_by_ordinal.get(&ordinal).cloned()?
    };
    resolve_export_target(target, false).ok()
}

pub fn load_dll_by_name(dll_name: &str, trace: bool) -> Result<usize, String> {
    let key = normalize_dll_key(dll_name);
    if let Some(base) = find_loaded_module_base(&key) {
        return Ok(base);
    }

    let path = find_dll_on_disk(dll_name).ok_or_else(|| {
        format!(
            "DLL '{}' not found (checked --dll-dir, $PELOADER_DLL_PATH, and /usr/lib/peloader/sys32)",
            dll_name
        )
    })?;

    if trace {
        eprintln!("[peloader] loading external DLL '{}' from {}", key, path.display());
    }

    let raw = fs::read(&path)
        .map_err(|e| format!("failed reading DLL '{}': {}", path.display(), e))?;
    let pe = PeFile::parse(&raw)
        .map_err(|e| format!("invalid PE32+ DLL '{}': {}", path.display(), e))?;

    // Map headers + sections + relocations first, then register exports BEFORE resolving
    // this DLL's own imports so circular DLL dependencies (e.g. LiberNT/ReactOS DLLs) never deadlock!
    let image = LoadedImage::map_and_relocate(&pe, &raw, trace)?;
    let (exports_by_name, exports_by_ordinal) = image.parse_exports(&pe, trace)?;
    let base = image.base as usize;
    let entry_rva = image.entry_rva;
    let is_dll = pe.is_dll();

    if let Ok(mut reg) = modules().lock() {
        reg.by_name.insert(
            key.clone(),
            LoadedModuleRecord {
                base,
                exports_by_name,
                exports_by_ordinal,
            },
        );
        reg.by_base.insert(base, key.clone());
    }

    if let Err(e) = image.resolve_imports(&pe, trace).and_then(|_| image.apply_protections(&pe)) {
        if let Ok(mut reg) = modules().lock() {
            reg.by_name.remove(&key);
            reg.by_base.remove(&base);
        }
        return Err(e);
    }

    // Intentionally keep mmap alive for process lifetime (IAT / GetProcAddress pointers)
    core::mem::forget(image);

    if is_dll && entry_rva != 0 {
        let entry_addr = base + entry_rva as usize;
        if trace {
            eprintln!(
                "[peloader] calling DllMain for '{}' at 0x{:016x} (DLL_PROCESS_ATTACH)",
                key, entry_addr
            );
        }
        let dll_main: extern "win64" fn(usize, u32, usize) -> i32 =
            unsafe { core::mem::transmute(entry_addr as *const ()) };
        let ok = dll_main(base, DLL_PROCESS_ATTACH, 0);
        if ok == 0 {
            return Err(format!("DllMain for '{}' returned FALSE", key));
        }
    }

    Ok(base)
}

fn resolve_symbol(dll_name: &str, func_name: &str, trace: bool) -> Result<usize, String> {
    let prefer_native = is_prefer_native(dll_name);

    if !prefer_native {
        if let Some(res) = win32::resolve_builtin(dll_name, func_name) {
            return res;
        }
    }

    // Try loading real PE32+ DLL from search path (e.g. LiberNT DLLs in /usr/lib/peloader/sys32)
    match load_dll_by_name(dll_name, trace) {
        Ok(base) => {
            if let Some(addr) = get_export_by_name(base, func_name) {
                return Ok(addr);
            }
            if prefer_native {
                if let Some(Ok(addr)) = win32::resolve_builtin(dll_name, func_name) {
                    return Ok(addr);
                }
            }
            Err(format!(
                "function '{}' not exported by loaded DLL '{}'",
                func_name, dll_name
            ))
        }
        Err(disk_err) => {
            if prefer_native {
                if let Some(res) = win32::resolve_builtin(dll_name, func_name) {
                    return res;
                }
            }
            Err(format!(
                "cannot resolve {}!{}: {}",
                dll_name, func_name, disk_err
            ))
        }
    }
}

fn resolve_ordinal(dll_name: &str, ordinal: u16, trace: bool) -> Result<usize, String> {
    let base = load_dll_by_name(dll_name, trace)?;
    get_export_by_ordinal(base, ordinal)
        .ok_or_else(|| format!("ordinal #{} not exported by '{}'", ordinal, dll_name))
}

pub struct LoadedImage {
    base: *mut u8,
    size: usize,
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
    pub fn load(pe: &PeFile, raw: &[u8], trace: bool) -> Result<Self, String> {
        let image = Self::map_and_relocate(pe, raw, trace)?;
        image.resolve_imports(pe, trace)?;
        image.apply_protections(pe)?;
        Ok(image)
    }

    fn map_and_relocate(pe: &PeFile, raw: &[u8], trace: bool) -> Result<Self, String> {
        if pe.size_of_image == 0 {
            return Err("PE image has SizeOfImage == 0".into());
        }
        let image_size = align_up(pe.size_of_image as usize, PAGE_SIZE);

        let mapped = unsafe {
            sys::mmap(
                pe.image_base as *mut c_void,
                image_size,
                sys::PROT_READ | sys::PROT_WRITE,
                sys::MAP_PRIVATE | sys::MAP_ANONYMOUS,
                -1,
                0,
            )
        };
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
            if raw_size == 0 {
                continue;
            }
            let copy_len = raw_size.min(image.size - va);
            if raw_off.checked_add(copy_len).map_or(true, |end| end > raw.len()) {
                return Err(format!(
                    "section '{}' raw data [0x{:x}..0x{:x}] exceeds file length 0x{:x}",
                    sec.name,
                    raw_off,
                    raw_off.saturating_add(copy_len),
                    raw.len()
                ));
            }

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
        if rva.checked_add(2).map_or(true, |end| end > self.size) {
            return Err(format!("RVA 0x{:x} out of bounds for u16", rva));
        }
        unsafe { Ok(core::ptr::read_unaligned(self.base.add(rva) as *const u16)) }
    }

    fn read_u32(&self, rva: usize) -> Result<u32, String> {
        if rva.checked_add(4).map_or(true, |end| end > self.size) {
            return Err(format!("RVA 0x{:x} out of bounds for u32", rva));
        }
        unsafe { Ok(core::ptr::read_unaligned(self.base.add(rva) as *const u32)) }
    }

    fn read_u64(&self, rva: usize) -> Result<u64, String> {
        if rva.checked_add(8).map_or(true, |end| end > self.size) {
            return Err(format!("RVA 0x{:x} out of bounds for u64", rva));
        }
        unsafe { Ok(core::ptr::read_unaligned(self.base.add(rva) as *const u64)) }
    }

    fn write_u32(&self, rva: usize, val: u32) -> Result<(), String> {
        if rva.checked_add(4).map_or(true, |end| end > self.size) {
            return Err(format!("RVA 0x{:x} out of bounds for u32 write", rva));
        }
        unsafe {
            core::ptr::write_unaligned(self.base.add(rva) as *mut u32, val);
        }
        Ok(())
    }

    fn write_u64(&self, rva: usize, val: u64) -> Result<(), String> {
        if rva.checked_add(8).map_or(true, |end| end > self.size) {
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

    fn parse_exports(
        &self,
        pe: &PeFile,
        trace: bool,
    ) -> Result<(HashMap<String, ExportTarget>, HashMap<u16, ExportTarget>), String> {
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
                let ord = (ord_base as usize + idx) as u16;
                by_ord.insert(ord, make_target(fn_rva)?);
            }
        }

        for i in 0..num_names {
            let name_rva = self.read_u32(addr_names + i * 4)? as usize;
            let ord_idx = self.read_u16(addr_ords + i * 2)? as usize;
            if ord_idx < num_funcs {
                let fn_rva = self.read_u32(addr_funcs + ord_idx * 4)? as usize;
                if fn_rva != 0 {
                    let name = self.read_cstr(name_rva)?;
                    by_name.insert(name, make_target(fn_rva)?);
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
                let rel_off = (entry & 0x0FFF) as usize;
                let target_rva = page_rva + rel_off;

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
                    other => {
                        return Err(format!("unsupported base relocation type: {}", other));
                    }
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
                let (label, addr) = if entry & (1u64 << 63) != 0 {
                    let ordinal = (entry & 0xFFFF) as u16;
                    let a = resolve_ordinal(&dll_name, ordinal, trace)?;
                    (format!("#{}", ordinal), a)
                } else {
                    let hint_name_rva = (entry & 0x7FFF_FFFF) as usize;
                    let func_name = self.read_cstr(hint_name_rva + 2)?;
                    let a = resolve_symbol(&dll_name, &func_name, trace)?;
                    (func_name, a)
                };
                self.write_u64(iat_rva, addr as u64)?;

                if trace {
                    eprintln!(
                        "[peloader] IAT[0x{:06x}] {}!{} -> 0x{:016x}",
                        iat_rva, dll_name, label, addr
                    );
                }

                ilt_rva += 8;
                iat_rva += 8;
            }

            desc_rva += 20;
        }
        Ok(())
    }

    fn apply_protections(&self, pe: &PeFile) -> Result<(), String> {
        let num_pages = self.size / PAGE_SIZE;
        let mut page_prots: Vec<c_int> = vec![sys::PROT_NONE; num_pages];

        let hdr_pages = align_up(pe.size_of_headers as usize, PAGE_SIZE) / PAGE_SIZE;
        for p in 0..hdr_pages.min(num_pages) {
            page_prots[p] |= sys::PROT_READ;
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
                prot |= sys::PROT_EXEC;
            }

            let start = sec.virtual_address as usize;
            let span = (sec.virtual_size as usize).max(sec.size_of_raw_data as usize);
            if span == 0 {
                continue;
            }
            let first_page = start / PAGE_SIZE;
            let last_page = align_up(start + span, PAGE_SIZE) / PAGE_SIZE;
            for p in first_page..last_page.min(num_pages) {
                page_prots[p] |= prot;
            }
        }

        // Coalesce contiguous runs of identical page protections into single mprotect syscalls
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

        let entry: extern "win64" fn() -> u32 =
            unsafe { core::mem::transmute(entry_addr as *const ()) };
        Ok(entry())
    }
}
