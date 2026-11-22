//! Maps a parsed PE32+ image into Linux virtual memory, applies base relocations,
//! resolves the Import Address Table (IAT), sets page permissions, and runs the entry point.

use std::os::raw::{c_int, c_void};

use crate::pe::{
    PeFile, IMAGE_DIRECTORY_ENTRY_BASERELOC, IMAGE_DIRECTORY_ENTRY_IMPORT,
    IMAGE_REL_BASED_ABSOLUTE, IMAGE_REL_BASED_DIR64, IMAGE_REL_BASED_HIGHLOW,
    IMAGE_SCN_MEM_EXECUTE, IMAGE_SCN_MEM_READ, IMAGE_SCN_MEM_WRITE,
};
use crate::sys;
use crate::win32;

const PAGE_SIZE: usize = 4096;

fn align_up(val: usize, align: usize) -> usize {
    (val + align - 1) & !(align - 1)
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

        // 1. Copy PE headers
        let hdr_len = (pe.size_of_headers as usize).min(raw.len()).min(image.size);
        unsafe {
            core::ptr::copy_nonoverlapping(raw.as_ptr(), image.base, hdr_len);
        }

        // 2. Copy sections into their virtual addresses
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

        // 3. Apply base relocations if loaded at a different address than preferred ImageBase
        image.apply_relocations(pe, trace)?;

        // 4. Resolve Import Address Table (IAT)
        image.resolve_imports(pe, trace)?;

        // 5. Apply per-page memory protections (R/W/X)
        image.apply_protections(pe)?;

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
                if entry & (1u64 << 63) != 0 {
                    let ordinal = entry & 0xFFFF;
                    return Err(format!(
                        "import by ordinal is not supported ({}!#{})",
                        dll_name, ordinal
                    ));
                }
                let hint_name_rva = (entry & 0x7FFF_FFFF) as usize;
                let func_name = self.read_cstr(hint_name_rva + 2)?;
                let addr = win32::resolve_import(&dll_name, &func_name)?;
                self.write_u64(iat_rva, addr as u64)?;

                if trace {
                    eprintln!(
                        "[peloader] IAT[0x{:06x}] {}!{} -> 0x{:016x}",
                        iat_rva, dll_name, func_name, addr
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

        // Headers are read-only
        let hdr_pages = align_up(pe.size_of_headers as usize, PAGE_SIZE) / PAGE_SIZE;
        for p in 0..hdr_pages.min(num_pages) {
            page_prots[p] |= sys::PROT_READ;
        }

        // Union permissions for all sections covering each page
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

        for (p, &prot) in page_prots.iter().enumerate() {
            let rc = unsafe {
                sys::mprotect(
                    self.base.add(p * PAGE_SIZE) as *mut c_void,
                    PAGE_SIZE,
                    prot,
                )
            };
            if rc != 0 {
                return Err(format!(
                    "mprotect failed for page {} (prot=0x{:x})",
                    p, prot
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

        let entry: extern "win64" fn() -> u32 = unsafe { core::mem::transmute(entry_addr) };
        Ok(entry())
    }
}
