//! Minimal UEFI 2.10 x86-64 protocol & table bindings in pure `#![no_std]` Rust.
#![allow(dead_code)]

use core::ffi::c_void;

pub type EfiHandle = *mut c_void;
pub type EfiEvent = *mut c_void;
pub type EfiStatus = usize;

pub const EFI_SUCCESS: EfiStatus = 0;
pub const EFI_NOT_READY: EfiStatus = (1usize << 63) | 6;

pub const EFI_FILE_MODE_READ: u64 = 0x0000_0000_0000_0001;
pub const EFI_LOADER_DATA: u32 = 2;

pub const EFI_RESET_COLD: u32 = 0;
pub const EFI_RESET_SHUTDOWN: u32 = 2;

// UEFI console color attributes: foreground | (background << 4)
pub const ATTR_WHITE_ON_BLUE: usize = 0x0F | (0x01 << 4);
pub const ATTR_CYAN_ON_BLACK: usize = 0x0B;
pub const ATTR_YELLOW_ON_BLACK: usize = 0x0E;
pub const ATTR_WHITE_ON_BLACK: usize = 0x0F;
pub const ATTR_GRAY_ON_BLACK: usize = 0x07;
pub const ATTR_BLACK_ON_CYAN: usize = 0x00 | (0x03 << 4);

// Key scan codes
pub const SCAN_UP: u16 = 0x01;
pub const SCAN_DOWN: u16 = 0x02;
pub const SCAN_ESC: u16 = 0x17;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct EfiGuid {
    pub data1: u32,
    pub data2: u16,
    pub data3: u16,
    pub data4: [u8; 8],
}

pub const EFI_LOADED_IMAGE_PROTOCOL_GUID: EfiGuid = EfiGuid {
    data1: 0x5B1B_31A1,
    data2: 0x9562,
    data3: 0x11d2,
    data4: [0x8E, 0x3F, 0x00, 0xA0, 0xC9, 0x69, 0x72, 0x3B],
};

pub const EFI_SIMPLE_FILE_SYSTEM_PROTOCOL_GUID: EfiGuid = EfiGuid {
    data1: 0x964e_5b22,
    data2: 0x6459,
    data3: 0x11d2,
    data4: [0x8e, 0x39, 0x00, 0xa0, 0xc9, 0x69, 0x72, 0x3b],
};

pub const EFI_FILE_INFO_GUID: EfiGuid = EfiGuid {
    data1: 0x0957_6e92,
    data2: 0x6d3f,
    data3: 0x11d2,
    data4: [0x8e, 0x39, 0x00, 0xa0, 0xc9, 0x69, 0x72, 0x3b],
};

pub const EFI_GRAPHICS_OUTPUT_PROTOCOL_GUID: EfiGuid = EfiGuid {
    data1: 0x9042_a9de,
    data2: 0x23dc,
    data3: 0x4a38,
    data4: [0x96, 0xfb, 0x7a, 0xde, 0xd0, 0x80, 0x51, 0x6a],
};

#[repr(C)]
pub struct EfiTableHeader {
    pub signature: u64,
    pub revision: u32,
    pub header_size: u32,
    pub crc32: u32,
    pub reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct EfiInputKey {
    pub scan_code: u16,
    pub unicode_char: u16,
}

#[repr(C)]
pub struct EfiSimpleTextInputProtocol {
    pub reset: extern "efiapi" fn(*mut Self, bool) -> EfiStatus,
    pub read_key_stroke: extern "efiapi" fn(*mut Self, *mut EfiInputKey) -> EfiStatus,
    pub wait_for_key: EfiEvent,
}

#[repr(C)]
pub struct EfiSimpleTextOutputProtocol {
    pub reset: extern "efiapi" fn(*mut Self, bool) -> EfiStatus,
    pub output_string: extern "efiapi" fn(*mut Self, *const u16) -> EfiStatus,
    pub test_string: *const c_void,
    pub query_mode: *const c_void,
    pub set_mode: *const c_void,
    pub set_attribute: extern "efiapi" fn(*mut Self, usize) -> EfiStatus,
    pub clear_screen: extern "efiapi" fn(*mut Self) -> EfiStatus,
    pub set_cursor_position: extern "efiapi" fn(*mut Self, usize, usize) -> EfiStatus,
    pub enable_cursor: extern "efiapi" fn(*mut Self, bool) -> EfiStatus,
}

#[repr(C)]
pub struct EfiRuntimeServices {
    pub hdr: EfiTableHeader,
    pub get_time: *const c_void,
    pub set_time: *const c_void,
    pub get_wakeup_time: *const c_void,
    pub set_wakeup_time: *const c_void,
    pub set_virtual_address_map: *const c_void,
    pub convert_pointer: *const c_void,
    pub get_variable: *const c_void,
    pub get_next_variable_name: *const c_void,
    pub set_variable: *const c_void,
    pub get_next_high_mono_count: *const c_void,
    pub reset_system: extern "efiapi" fn(u32, EfiStatus, usize, *const c_void) -> !,
}

#[repr(C)]
pub struct EfiBootServices {
    pub hdr: EfiTableHeader,
    // Task Priority Services
    pub raise_tpl: *const c_void,
    pub restore_tpl: *const c_void,
    // Memory Services
    pub allocate_pages: *const c_void,
    pub free_pages: *const c_void,
    pub get_memory_map: *const c_void,
    pub allocate_pool: extern "efiapi" fn(u32, usize, *mut *mut u8) -> EfiStatus,
    pub free_pool: extern "efiapi" fn(*mut u8) -> EfiStatus,
    // Event & Timer Services
    pub create_event: *const c_void,
    pub set_timer: *const c_void,
    pub wait_for_event: extern "efiapi" fn(usize, *mut EfiEvent, *mut usize) -> EfiStatus,
    pub signal_event: *const c_void,
    pub close_event: *const c_void,
    pub check_event: *const c_void,
    // Protocol Handler Services
    pub install_protocol_interface: *const c_void,
    pub reinstall_protocol_interface: *const c_void,
    pub uninstall_protocol_interface: *const c_void,
    pub handle_protocol:
        extern "efiapi" fn(EfiHandle, *const EfiGuid, *mut *mut c_void) -> EfiStatus,
    pub reserved: *const c_void,
    pub register_protocol_notify: *const c_void,
    pub locate_handle: *const c_void,
    pub locate_device_path: *const c_void,
    pub install_configuration_table: *const c_void,
    // Image Services
    pub load_image: extern "efiapi" fn(
        bool,
        EfiHandle,
        *const c_void,
        *const u8,
        usize,
        *mut EfiHandle,
    ) -> EfiStatus,
    pub start_image:
        extern "efiapi" fn(EfiHandle, *mut usize, *mut *mut u16) -> EfiStatus,
    pub exit: *const c_void,
    pub unload_image: extern "efiapi" fn(EfiHandle) -> EfiStatus,
    pub exit_boot_services: *const c_void,
    // Misc Services
    pub get_next_monotonic_count: *const c_void,
    pub stall: extern "efiapi" fn(usize) -> EfiStatus,
    pub set_watchdog_timer:
        extern "efiapi" fn(usize, u64, usize, *const u16) -> EfiStatus,
    // DriverSupport Services
    pub connect_controller: *const c_void,
    pub disconnect_controller: *const c_void,
    // Open/Close Protocol Services
    pub open_protocol: *const c_void,
    pub close_protocol: *const c_void,
    pub open_protocol_information: *const c_void,
    // Library Services
    pub protocols_per_handle: *const c_void,
    pub locate_handle_buffer: *const c_void,
    pub locate_protocol:
        extern "efiapi" fn(*const EfiGuid, *mut c_void, *mut *mut c_void) -> EfiStatus,
}

#[repr(C)]
pub struct EfiSystemTable {
    pub hdr: EfiTableHeader,
    pub firmware_vendor: *const u16,
    pub firmware_revision: u32,
    pub console_in_handle: EfiHandle,
    pub con_in: *mut EfiSimpleTextInputProtocol,
    pub console_out_handle: EfiHandle,
    pub con_out: *mut EfiSimpleTextOutputProtocol,
    pub standard_error_handle: EfiHandle,
    pub std_err: *mut EfiSimpleTextOutputProtocol,
    pub runtime_services: *mut EfiRuntimeServices,
    pub boot_services: *mut EfiBootServices,
}

#[repr(C)]
pub struct EfiLoadedImageProtocol {
    pub revision: u32,
    pub parent_handle: EfiHandle,
    pub system_table: *mut EfiSystemTable,
    pub device_handle: EfiHandle,
    pub file_path: *mut c_void,
    pub reserved: *mut c_void,
    pub load_options_size: u32,
    pub load_options: *mut c_void,
    pub image_base: *mut c_void,
    pub image_size: u64,
}

#[repr(C)]
pub struct EfiSimpleFileSystemProtocol {
    pub revision: u64,
    pub open_volume: extern "efiapi" fn(*mut Self, *mut *mut EfiFileProtocol) -> EfiStatus,
}

#[repr(C)]
pub struct EfiFileProtocol {
    pub revision: u64,
    pub open: extern "efiapi" fn(
        *mut Self,
        *mut *mut EfiFileProtocol,
        *const u16,
        u64,
        u64,
    ) -> EfiStatus,
    pub close: extern "efiapi" fn(*mut Self) -> EfiStatus,
    pub delete: *const c_void,
    pub read: extern "efiapi" fn(*mut Self, *mut usize, *mut u8) -> EfiStatus,
    pub write: *const c_void,
    pub get_position: *const c_void,
    pub set_position: *const c_void,
    pub get_info:
        extern "efiapi" fn(*mut Self, *const EfiGuid, *mut usize, *mut u8) -> EfiStatus,
}

#[repr(C)]
pub struct EfiGraphicsOutputModeInformation {
    pub version: u32,
    pub horizontal_resolution: u32,
    pub vertical_resolution: u32,
    pub pixel_format: u32, // 0 = RGBX8, 1 = BGRX8
    pub pixel_information: [u32; 4],
    pub pixels_per_scan_line: u32,
}

#[repr(C)]
pub struct EfiGraphicsOutputProtocolMode {
    pub max_mode: u32,
    pub mode: u32,
    pub info: *mut EfiGraphicsOutputModeInformation,
    pub size_of_info: usize,
    pub frame_buffer_base: u64,
    pub frame_buffer_size: usize,
}

#[repr(C)]
pub struct EfiGraphicsOutputProtocol {
    pub query_mode: *const c_void,
    pub set_mode: *const c_void,
    pub blt: *const c_void,
    pub mode: *mut EfiGraphicsOutputProtocolMode,
}

pub fn print_ascii(con_out: *mut EfiSimpleTextOutputProtocol, s: &str) {
    let mut buf = [0u16; 128];
    let mut n = 0usize;
    for b in s.bytes() {
        if b == b'\n' {
            if n + 2 >= buf.len() {
                buf[n] = 0;
                unsafe { ((*con_out).output_string)(con_out, buf.as_ptr()) };
                n = 0;
            }
            buf[n] = b'\r' as u16;
            n += 1;
            buf[n] = b'\n' as u16;
            n += 1;
        } else {
            if n + 1 >= buf.len() {
                buf[n] = 0;
                unsafe { ((*con_out).output_string)(con_out, buf.as_ptr()) };
                n = 0;
            }
            buf[n] = b as u16;
            n += 1;
        }
    }
    if n > 0 {
        buf[n] = 0;
        unsafe { ((*con_out).output_string)(con_out, buf.as_ptr()) };
    }
}

pub fn ascii_to_utf16(src: &str, dst: &mut [u16]) -> usize {
    let mut i = 0;
    for b in src.bytes() {
        if i + 1 >= dst.len() {
            break;
        }
        dst[i] = b as u16;
        i += 1;
    }
    dst[i] = 0;
    i
}
