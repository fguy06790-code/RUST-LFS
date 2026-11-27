//! UEFI Simple File System helpers for reading config files & boot images from the ESP.

use core::ffi::c_void;
use core::ptr;

use crate::uefi::{
    ascii_to_utf16, EfiBootServices, EfiFileProtocol, EfiHandle, EfiSimpleFileSystemProtocol,
    EFI_FILE_INFO_GUID, EFI_FILE_MODE_READ, EFI_LOADER_DATA, EFI_SIMPLE_FILE_SYSTEM_PROTOCOL_GUID,
    EFI_SUCCESS,
};

pub fn open_root_volume(
    bs: *mut EfiBootServices,
    device_handle: EfiHandle,
) -> Option<*mut EfiFileProtocol> {
    let mut fs_ptr: *mut c_void = ptr::null_mut();
    let status = unsafe {
        ((*bs).handle_protocol)(
            device_handle,
            &EFI_SIMPLE_FILE_SYSTEM_PROTOCOL_GUID,
            &mut fs_ptr,
        )
    };
    if status != EFI_SUCCESS || fs_ptr.is_null() {
        return None;
    }
    let fs = fs_ptr as *mut EfiSimpleFileSystemProtocol;
    let mut root: *mut EfiFileProtocol = ptr::null_mut();
    let st = unsafe { ((*fs).open_volume)(fs, &mut root) };
    if st == EFI_SUCCESS && !root.is_null() {
        Some(root)
    } else {
        None
    }
}

pub fn file_exists(root: *mut EfiFileProtocol, path: &str) -> bool {
    let mut wpath = [0u16; 256];
    ascii_to_utf16(path, &mut wpath);
    let mut handle: *mut EfiFileProtocol = ptr::null_mut();
    let st = unsafe { ((*root).open)(root, &mut handle, wpath.as_ptr(), EFI_FILE_MODE_READ, 0) };
    if st == EFI_SUCCESS && !handle.is_null() {
        unsafe {
            ((*handle).close)(handle);
        }
        true
    } else {
        false
    }
}

/// Read an entire file into a UEFI pool allocation (`BootServices::allocate_pool`).
/// Caller must free the returned pointer via `BootServices::free_pool`.
pub fn read_file_pool(
    bs: *mut EfiBootServices,
    root: *mut EfiFileProtocol,
    path: &str,
) -> Option<(*mut u8, usize)> {
    let mut wpath = [0u16; 256];
    ascii_to_utf16(path, &mut wpath);

    let mut file: *mut EfiFileProtocol = ptr::null_mut();
    let st = unsafe { ((*root).open)(root, &mut file, wpath.as_ptr(), EFI_FILE_MODE_READ, 0) };
    if st != EFI_SUCCESS || file.is_null() {
        return None;
    }

    // Query EFI_FILE_INFO to get exact 64-bit FileSize (offset 8 in EFI_FILE_INFO)
    let mut info_buf = [0u8; 512];
    let mut info_len = info_buf.len();
    let info_st = unsafe {
        ((*file).get_info)(
            file,
            &EFI_FILE_INFO_GUID,
            &mut info_len,
            info_buf.as_mut_ptr(),
        )
    };
    if info_st != EFI_SUCCESS || info_len < 16 {
        unsafe { ((*file).close)(file) };
        return None;
    }

    let file_size = u64::from_le_bytes([
        info_buf[8],
        info_buf[9],
        info_buf[10],
        info_buf[11],
        info_buf[12],
        info_buf[13],
        info_buf[14],
        info_buf[15],
    ]) as usize;

    if file_size == 0 {
        unsafe { ((*file).close)(file) };
        return None;
    }

    let mut pool_ptr: *mut u8 = ptr::null_mut();
    let alloc_st = unsafe { ((*bs).allocate_pool)(EFI_LOADER_DATA, file_size, &mut pool_ptr) };
    if alloc_st != EFI_SUCCESS || pool_ptr.is_null() {
        unsafe { ((*file).close)(file) };
        return None;
    }

    let mut read_len = file_size;
    let read_st = unsafe { ((*file).read)(file, &mut read_len, pool_ptr) };
    unsafe { ((*file).close)(file) };

    if read_st != EFI_SUCCESS {
        unsafe { ((*bs).free_pool)(pool_ptr) };
        return None;
    }

    Some((pool_ptr, read_len))
}
