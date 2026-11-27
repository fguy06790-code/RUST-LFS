//! Thunks for imported Windows functions peloader does not implement.
//!
//! A program that merely *imports* an unimplemented function still loads. If it
//! actually calls one, the thunk reports `DLL!Function` once and returns 0 with
//! GetLastError() = ERROR_CALL_NOT_IMPLEMENTED, which most programs treat as an
//! ordinary API failure (Wine behaves the same way). Set `PELOADER_STRICT=1` to
//! stop the program instead.

use std::collections::HashSet;
use std::ffi::{CStr, CString};
use std::os::raw::c_char;
use std::sync::Mutex;

use crate::{nt, sys};

const THUNK_SIZE: usize = 48;
const PAGE: usize = 4096;
const ERROR_CALL_NOT_IMPLEMENTED: u32 = 120;

struct Arena {
    page: usize,
    used: usize,
}

static ARENA: Mutex<Arena> = Mutex::new(Arena {
    page: 0,
    used: PAGE,
});
static REPORTED: Mutex<Option<HashSet<usize>>> = Mutex::new(None);

extern "win64" fn unimplemented_called(name: *const c_char) -> usize {
    let first = REPORTED
        .lock()
        .map(|mut g| g.get_or_insert_with(HashSet::new).insert(name as usize))
        .unwrap_or(true);
    let label = unsafe { CStr::from_ptr(name) }.to_string_lossy();
    if std::env::var_os("PELOADER_STRICT").is_some() {
        eprintln!(
            "peloader: the program called unimplemented function {} (PELOADER_STRICT set)",
            label
        );
        unsafe { sys::_exit(127) };
    }
    if first {
        eprintln!(
            "peloader: warning: unimplemented function {} called (returning 0)",
            label
        );
    }
    nt::set_last_error(ERROR_CALL_NOT_IMPLEMENTED);
    0
}

/// Returns the address of a thunk that reports `dll!func` when called.
pub fn make_stub(dll: &str, func: &str) -> usize {
    let label = CString::new(format!("{}!{}", dll, func)).unwrap_or_default();
    let name_ptr = label.into_raw() as u64;
    let handler = unimplemented_called as *const () as u64;

    // mov rcx, imm64 ; mov rax, imm64 ; jmp rax
    let mut code = [0xCCu8; THUNK_SIZE];
    code[0] = 0x48;
    code[1] = 0xB9;
    code[2..10].copy_from_slice(&name_ptr.to_le_bytes());
    code[10] = 0x48;
    code[11] = 0xB8;
    code[12..20].copy_from_slice(&handler.to_le_bytes());
    code[20] = 0xFF;
    code[21] = 0xE0;
    emit(&code)
}

/// Thunk for a C variadic function (printf & co) with the Windows x64 ABI.
///
/// Win64 passes variadic arguments in RCX/RDX/R8/R9 and then on the stack, with the
/// caller reserving 32 bytes of home space, and duplicates floating-point varargs in
/// the integer registers. Spilling the four registers into the home space therefore
/// lays out *all* arguments as consecutive 8-byte slots. The thunk does that and calls
/// `implementation(args: *const u64) -> u64`.
pub fn make_va_thunk(implementation: usize) -> usize {
    let mut code = [0xCCu8; THUNK_SIZE];
    let prologue: [u8; 29] = [
        0x48, 0x89, 0x4C, 0x24, 0x08, // mov [rsp+8], rcx
        0x48, 0x89, 0x54, 0x24, 0x10, // mov [rsp+16], rdx
        0x4C, 0x89, 0x44, 0x24, 0x18, // mov [rsp+24], r8
        0x4C, 0x89, 0x4C, 0x24, 0x20, // mov [rsp+32], r9
        0x48, 0x83, 0xEC, 0x28, // sub rsp, 40
        0x48, 0x8D, 0x4C, 0x24, 0x30, // lea rcx, [rsp+48]
    ];
    code[..29].copy_from_slice(&prologue);
    code[29] = 0x48; // mov rax, imm64
    code[30] = 0xB8;
    code[31..39].copy_from_slice(&(implementation as u64).to_le_bytes());
    code[39..41].copy_from_slice(&[0xFF, 0xD0]); // call rax
    code[41..45].copy_from_slice(&[0x48, 0x83, 0xC4, 0x28]); // add rsp, 40
    code[45] = 0xC3; // ret
    emit(&code)
}

fn emit(code: &[u8; THUNK_SIZE]) -> usize {
    let mut arena = ARENA.lock().unwrap();
    if arena.used + THUNK_SIZE > PAGE {
        let p = unsafe {
            // Thunk pages stay writable+executable: other threads may already be running
            // thunks in a page while a new one is appended to it.
            sys::mmap(
                core::ptr::null_mut(),
                PAGE,
                sys::PROT_READ | sys::PROT_WRITE | sys::PROT_EXEC,
                sys::MAP_PRIVATE | sys::MAP_ANONYMOUS,
                -1,
                0,
            )
        };
        if p == sys::map_failed() {
            eprintln!("peloader: out of memory creating a call thunk");
            unsafe { sys::_exit(1) };
        }
        arena.page = p as usize;
        arena.used = 0;
    }
    let at = arena.page + arena.used;
    unsafe {
        core::ptr::copy_nonoverlapping(code.as_ptr(), at as *mut u8, THUNK_SIZE);
    }
    arena.used += THUNK_SIZE;
    at
}
