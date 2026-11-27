//! PE32+ (x86-64 Windows Portable Executable) parser.

pub const IMAGE_DOS_SIGNATURE: u16 = 0x5A4D; // "MZ"
pub const IMAGE_NT_SIGNATURE: u32 = 0x0000_4550; // "PE\0\0"
pub const IMAGE_FILE_MACHINE_AMD64: u16 = 0x8664;
pub const IMAGE_NT_OPTIONAL_HDR64_MAGIC: u16 = 0x020B;

pub const IMAGE_SUBSYSTEM_WINDOWS_GUI: u16 = 2;
pub const IMAGE_SUBSYSTEM_WINDOWS_CUI: u16 = 3;

pub const IMAGE_DIRECTORY_ENTRY_EXPORT: usize = 0;
pub const IMAGE_DIRECTORY_ENTRY_IMPORT: usize = 1;
pub const IMAGE_DIRECTORY_ENTRY_EXCEPTION: usize = 3;
pub const IMAGE_DIRECTORY_ENTRY_BASERELOC: usize = 5;
pub const IMAGE_DIRECTORY_ENTRY_TLS: usize = 9;

pub const IMAGE_FILE_DLL: u16 = 0x2000;

pub const IMAGE_SCN_MEM_EXECUTE: u32 = 0x2000_0000;
pub const IMAGE_SCN_MEM_READ: u32 = 0x4000_0000;
pub const IMAGE_SCN_MEM_WRITE: u32 = 0x8000_0000;

pub const IMAGE_REL_BASED_ABSOLUTE: u16 = 0;
pub const IMAGE_REL_BASED_HIGHLOW: u16 = 3;
pub const IMAGE_REL_BASED_DIR64: u16 = 10;

#[derive(Debug, Clone, Copy, Default)]
pub struct DataDirectory {
    pub virtual_address: u32,
    pub size: u32,
}

#[derive(Debug, Clone)]
pub struct SectionHeader {
    pub name: String,
    pub virtual_size: u32,
    pub virtual_address: u32,
    pub size_of_raw_data: u32,
    pub pointer_to_raw_data: u32,
    pub characteristics: u32,
}

#[derive(Debug, Clone)]
pub struct PeFile {
    pub machine: u16,
    pub characteristics: u16,
    pub address_of_entry_point: u32,
    pub image_base: u64,
    pub section_alignment: u32,
    pub file_alignment: u32,
    pub size_of_image: u32,
    pub size_of_headers: u32,
    pub subsystem: u16,
    pub dll_characteristics: u16,
    pub data_directories: Vec<DataDirectory>,
    pub sections: Vec<SectionHeader>,
}

fn read_u16(data: &[u8], off: usize) -> Result<u16, String> {
    let end = off.checked_add(2).ok_or("offset overflow")?;
    let bytes: [u8; 2] = data
        .get(off..end)
        .ok_or_else(|| format!("unexpected EOF reading u16 at 0x{:x}", off))?
        .try_into()
        .map_err(|_| "slice conversion failed")?;
    Ok(u16::from_le_bytes(bytes))
}

fn read_u32(data: &[u8], off: usize) -> Result<u32, String> {
    let end = off.checked_add(4).ok_or("offset overflow")?;
    let bytes: [u8; 4] = data
        .get(off..end)
        .ok_or_else(|| format!("unexpected EOF reading u32 at 0x{:x}", off))?
        .try_into()
        .map_err(|_| "slice conversion failed")?;
    Ok(u32::from_le_bytes(bytes))
}

fn read_u64(data: &[u8], off: usize) -> Result<u64, String> {
    let end = off.checked_add(8).ok_or("offset overflow")?;
    let bytes: [u8; 8] = data
        .get(off..end)
        .ok_or_else(|| format!("unexpected EOF reading u64 at 0x{:x}", off))?
        .try_into()
        .map_err(|_| "slice conversion failed")?;
    Ok(u64::from_le_bytes(bytes))
}

impl PeFile {
    pub fn parse(data: &[u8]) -> Result<Self, String> {
        if data.len() < 64 {
            return Err("file too small to contain DOS header".into());
        }

        let dos_magic = read_u16(data, 0)?;
        if dos_magic != IMAGE_DOS_SIGNATURE {
            return Err(format!(
                "invalid DOS signature: 0x{:04x} (expected 0x5A4D 'MZ')",
                dos_magic
            ));
        }

        let pe_off = read_u32(data, 0x3C)? as usize;
        let pe_sig = read_u32(data, pe_off)?;
        if pe_sig != IMAGE_NT_SIGNATURE {
            return Err(format!(
                "invalid PE signature at 0x{:x}: 0x{:08x}",
                pe_off, pe_sig
            ));
        }

        // COFF File Header (20 bytes)
        let coff_off = pe_off + 4;
        let machine = read_u16(data, coff_off)?;
        if machine != IMAGE_FILE_MACHINE_AMD64 {
            return Err(format!(
                "unsupported PE machine architecture: 0x{:04x} (only x86-64 / 0x8664 is supported)",
                machine
            ));
        }
        let number_of_sections = read_u16(data, coff_off + 2)? as usize;
        let size_of_optional_header = read_u16(data, coff_off + 16)? as usize;
        let characteristics = read_u16(data, coff_off + 18)?;

        // Optional Header (PE32+)
        let opt_off = coff_off + 20;
        if size_of_optional_header < 112 {
            return Err(format!(
                "optional header too small: {} bytes",
                size_of_optional_header
            ));
        }

        let opt_magic = read_u16(data, opt_off)?;
        if opt_magic != IMAGE_NT_OPTIONAL_HDR64_MAGIC {
            return Err(format!(
                "unsupported optional header magic: 0x{:04x} (expected PE32+ 0x020B)",
                opt_magic
            ));
        }

        let address_of_entry_point = read_u32(data, opt_off + 16)?;
        let image_base = read_u64(data, opt_off + 24)?;
        let section_alignment = read_u32(data, opt_off + 32)?;
        let file_alignment = read_u32(data, opt_off + 36)?;
        let size_of_image = read_u32(data, opt_off + 56)?;
        let size_of_headers = read_u32(data, opt_off + 60)?;
        let subsystem = read_u16(data, opt_off + 68)?;
        let dll_characteristics = read_u16(data, opt_off + 70)?;
        let number_of_rva_and_sizes = read_u32(data, opt_off + 108)? as usize;

        let dir_count = number_of_rva_and_sizes.min(16);
        let mut data_directories = Vec::with_capacity(dir_count);
        for i in 0..dir_count {
            let dir_off = opt_off + 112 + i * 8;
            if dir_off + 8 > opt_off + size_of_optional_header {
                break;
            }
            data_directories.push(DataDirectory {
                virtual_address: read_u32(data, dir_off)?,
                size: read_u32(data, dir_off + 4)?,
            });
        }

        // Section Headers (40 bytes each)
        let sec_table_off = opt_off + size_of_optional_header;
        let mut sections = Vec::with_capacity(number_of_sections);
        for i in 0..number_of_sections {
            let off = sec_table_off + i * 40;
            let raw_name = data
                .get(off..off + 8)
                .ok_or_else(|| format!("unexpected EOF reading section header {}", i))?;
            let end = raw_name.iter().position(|&b| b == 0).unwrap_or(8);
            let name = String::from_utf8_lossy(&raw_name[..end]).into_owned();

            sections.push(SectionHeader {
                name,
                virtual_size: read_u32(data, off + 8)?,
                virtual_address: read_u32(data, off + 12)?,
                size_of_raw_data: read_u32(data, off + 16)?,
                pointer_to_raw_data: read_u32(data, off + 20)?,
                characteristics: read_u32(data, off + 36)?,
            });
        }

        Ok(Self {
            machine,
            characteristics,
            address_of_entry_point,
            image_base,
            section_alignment,
            file_alignment,
            size_of_image,
            size_of_headers,
            subsystem,
            dll_characteristics,
            data_directories,
            sections,
        })
    }

    pub fn data_dir(&self, index: usize) -> Option<DataDirectory> {
        self.data_directories
            .get(index)
            .copied()
            .filter(|d| d.virtual_address != 0 && d.size != 0)
    }

    pub fn is_gui(&self) -> bool {
        self.subsystem == IMAGE_SUBSYSTEM_WINDOWS_GUI
    }

    pub fn is_dll(&self) -> bool {
        self.characteristics & IMAGE_FILE_DLL != 0
    }

    pub fn subsystem_name(&self) -> &'static str {
        match self.subsystem {
            IMAGE_SUBSYSTEM_WINDOWS_GUI => "WINDOWS_GUI (2)",
            IMAGE_SUBSYSTEM_WINDOWS_CUI => "WINDOWS_CUI (3)",
            _ => "OTHER",
        }
    }

    pub fn dump_info(&self) {
        println!("PE32+ Header Summary:");
        println!("  Machine:            0x{:04x} (AMD64)", self.machine);
        println!("  Subsystem:          {}", self.subsystem_name());
        println!("  Preferred Base:     0x{:016x}", self.image_base);
        println!(
            "  Entry Point RVA:    0x{:08x}",
            self.address_of_entry_point
        );
        println!(
            "  Image Size:         0x{:08x} ({} bytes)",
            self.size_of_image, self.size_of_image
        );
        println!("  Headers Size:       0x{:08x}", self.size_of_headers);
        println!("  Section Alignment:  0x{:x}", self.section_alignment);
        println!("  File Alignment:     0x{:x}", self.file_alignment);
        println!("  DLL Characteristics:0x{:04x}", self.dll_characteristics);
        println!("  Sections ({}):", self.sections.len());
        for s in &self.sections {
            let r = if s.characteristics & IMAGE_SCN_MEM_READ != 0 {
                'R'
            } else {
                '-'
            };
            let w = if s.characteristics & IMAGE_SCN_MEM_WRITE != 0 {
                'W'
            } else {
                '-'
            };
            let x = if s.characteristics & IMAGE_SCN_MEM_EXECUTE != 0 {
                'X'
            } else {
                '-'
            };
            println!(
                "    {:8} VA=0x{:08x} VSize=0x{:08x} RawOff=0x{:08x} RawSize=0x{:08x} {}{}{}",
                s.name,
                s.virtual_address,
                s.virtual_size,
                s.pointer_to_raw_data,
                s.size_of_raw_data,
                r,
                w,
                x
            );
        }
    }
}
