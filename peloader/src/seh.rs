//! Windows x64 structured exception handling for PE code.
//!
//! * `RtlCaptureContext` / `RtlRestoreContext` (assembly)
//! * `RtlLookupFunctionEntry` / `RtlVirtualUnwind` over each module's .pdata/.xdata
//! * `RaiseException` -> first-pass dispatch to vectored and language handlers
//! * `RtlUnwindEx` / `RtlUnwind` second-pass unwinding (C++ `catch`, `__finally`, longjmp)
//! * `__C_specific_handler` for `__try/__except/__finally` scope tables
//! * Linux SIGSEGV / SIGFPE / SIGILL / SIGTRAP raised in PE code become Windows exceptions
//!
//! peloader's own (Rust) frames carry no Windows unwind data. When a stack walk reaches
//! one while an exception is being dispatched, it continues from the context where the
//! exception was raised, so handlers always see a consistent chain of PE frames.
#![allow(clippy::missing_safety_doc)]

use std::cell::RefCell;
use std::os::raw::{c_int, c_void};
use std::sync::Mutex;

use crate::{loader, nt, sys};

// --- CONTEXT (x64) ------------------------------------------------------------
pub const CONTEXT_SIZE: usize = 0x4D0;
const CTX_FLAGS: usize = 0x30;
const CTX_MXCSR: usize = 0x34;
const CTX_EFLAGS: usize = 0x44;
const CTX_RAX: usize = 0x78;
const CTX_RCX: usize = 0x80;
const CTX_RDX: usize = 0x88;
const CTX_RBX: usize = 0x90;
const CTX_RSP: usize = 0x98;
const CTX_RBP: usize = 0xA0;
const CTX_RSI: usize = 0xA8;
const CTX_RDI: usize = 0xB0;
const CTX_R8: usize = 0xB8;
const CTX_R12: usize = 0xD8;
const CTX_RIP: usize = 0xF8;
const CTX_XMM0: usize = 0x1A0;

// --- EXCEPTION_RECORD (x64) ------------------------------------------------------
const REC_SIZE: usize = 152;
const EXCEPTION_NONCONTINUABLE: u32 = 0x1;
const EH_UNWINDING: u32 = 0x2;
const EH_EXIT_UNWIND: u32 = 0x4;
const EH_STACK_INVALID: u32 = 0x8;
const EH_TARGET_UNWIND: u32 = 0x20;
const EH_COLLIDED_UNWIND: u32 = 0x40;
const STATUS_UNWIND: u32 = 0xC000_0027;
const STATUS_LONGJUMP: u32 = 0x8000_0026;
const STATUS_ACCESS_VIOLATION: u32 = 0xC000_0005;
const STATUS_ILLEGAL_INSTRUCTION: u32 = 0xC000_001D;
const STATUS_INTEGER_DIVIDE_BY_ZERO: u32 = 0xC000_0094;
const STATUS_BREAKPOINT: u32 = 0x8000_0003;
const STATUS_NONCONTINUABLE_EXCEPTION: u32 = 0xC000_0025;

// --- unwind info ------------------------------------------------------------------
const UNW_FLAG_EHANDLER: u32 = 1;
const UNW_FLAG_UHANDLER: u32 = 2;
const UNW_FLAG_CHAININFO: u32 = 4;

// --- dispositions ---------------------------------------------------------------------
const EXCEPTION_CONTINUE_EXECUTION_DISP: u32 = 0;
const EXCEPTION_CONTINUE_SEARCH_DISP: u32 = 1;
const EXCEPTION_COLLIDED_UNWIND_DISP: u32 = 3;

core::arch::global_asm!(
    ".globl peloader_rtl_capture_context",
    "peloader_rtl_capture_context:",
    "mov [rcx+0x78], rax",
    "mov [rcx+0x80], rcx",
    "mov [rcx+0x88], rdx",
    "mov [rcx+0x90], rbx",
    "lea rax, [rsp+8]",
    "mov [rcx+0x98], rax",
    "mov [rcx+0xA0], rbp",
    "mov [rcx+0xA8], rsi",
    "mov [rcx+0xB0], rdi",
    "mov [rcx+0xB8], r8",
    "mov [rcx+0xC0], r9",
    "mov [rcx+0xC8], r10",
    "mov [rcx+0xD0], r11",
    "mov [rcx+0xD8], r12",
    "mov [rcx+0xE0], r13",
    "mov [rcx+0xE8], r14",
    "mov [rcx+0xF0], r15",
    "mov rax, [rsp]",
    "mov [rcx+0xF8], rax",
    "mov word ptr [rcx+0x38], cs",
    "mov word ptr [rcx+0x3A], ds",
    "mov word ptr [rcx+0x3C], es",
    "mov word ptr [rcx+0x3E], fs",
    "mov word ptr [rcx+0x40], gs",
    "mov word ptr [rcx+0x42], ss",
    "pushfq",
    "pop rax",
    "mov [rcx+0x44], eax",
    "stmxcsr [rcx+0x34]",
    "fxsave [rcx+0x100]",
    "mov dword ptr [rcx+0x30], 0x10000F",
    "mov rax, [rcx+0x78]",
    "ret",
    "",
    ".globl peloader_rtl_restore_context",
    "peloader_rtl_restore_context:",
    "fxrstor [rcx+0x100]",
    "ldmxcsr [rcx+0x34]",
    "mov rdx, [rcx+0x98]",
    "mov r8, [rcx+0xF8]",
    "sub rdx, 8",
    "mov [rdx], r8",
    "mov rax, [rcx+0x78]",
    "mov rbx, [rcx+0x90]",
    "mov rbp, [rcx+0xA0]",
    "mov rsi, [rcx+0xA8]",
    "mov rdi, [rcx+0xB0]",
    "mov r8, [rcx+0xB8]",
    "mov r9, [rcx+0xC0]",
    "mov r10, [rcx+0xC8]",
    "mov r11, [rcx+0xD0]",
    "mov r12, [rcx+0xD8]",
    "mov r13, [rcx+0xE0]",
    "mov r14, [rcx+0xE8]",
    "mov r15, [rcx+0xF0]",
    "mov rsp, rdx",
    "mov rdx, [rcx+0x88]",
    "mov rcx, [rcx+0x80]",
    "ret",
    "",
    // RaiseException(code, flags, nargs, args): capture the PE caller's context, then dispatch.
    ".globl peloader_raise_exception",
    "peloader_raise_exception:",
    "mov [rsp+8], rcx",
    "mov [rsp+16], rdx",
    "mov [rsp+24], r8",
    "mov [rsp+32], r9",
    "sub rsp, 0x508",
    "lea rcx, [rsp+0x30]",
    "call peloader_rtl_capture_context",
    "mov rax, [rsp+0x508]",
    "mov [rsp+0x30+0xF8], rax",
    "lea rax, [rsp+0x510]",
    "mov [rsp+0x30+0x98], rax",
    "mov rcx, [rsp+0x510]",
    "mov rdx, [rsp+0x518]",
    "mov r8, [rsp+0x520]",
    "mov r9, [rsp+0x528]",
    "mov [rsp+0x30+0x80], rcx",
    "mov [rsp+0x30+0x88], rdx",
    "mov [rsp+0x30+0xB8], r8",
    "mov [rsp+0x30+0xC0], r9",
    "lea rax, [rsp+0x30]",
    "mov [rsp+0x20], rax",
    "call {raise}",
    "add rsp, 0x508",
    "ret",
    "",
    // RtlUnwindEx(frame, target_ip, rec, retval, ctx, history): same trick.
    ".globl peloader_rtl_unwind_ex",
    "peloader_rtl_unwind_ex:",
    "mov [rsp+8], rcx",
    "mov [rsp+16], rdx",
    "mov [rsp+24], r8",
    "mov [rsp+32], r9",
    "sub rsp, 0x508",
    "lea rcx, [rsp+0x30]",
    "call peloader_rtl_capture_context",
    "mov rax, [rsp+0x508]",
    "mov [rsp+0x30+0xF8], rax",
    "lea rax, [rsp+0x510]",
    "mov [rsp+0x30+0x98], rax",
    "mov rcx, [rsp+0x510]",
    "mov rdx, [rsp+0x518]",
    "mov r8, [rsp+0x520]",
    "mov r9, [rsp+0x528]",
    "lea rax, [rsp+0x30]",
    "mov [rsp+0x20], rax",
    "mov rax, [rsp+0x530]",
    "mov [rsp+0x28], rax",
    "call {unwind}",
    "add rsp, 0x508",
    "ret",
    "",
    // RtlUnwind(frame, target_ip, rec, retval): RtlUnwindEx without a context buffer.
    ".globl peloader_rtl_unwind",
    "peloader_rtl_unwind:",
    "mov [rsp+8], rcx",
    "mov [rsp+16], rdx",
    "mov [rsp+24], r8",
    "mov [rsp+32], r9",
    "sub rsp, 0x508",
    "lea rcx, [rsp+0x30]",
    "call peloader_rtl_capture_context",
    "mov rax, [rsp+0x508]",
    "mov [rsp+0x30+0xF8], rax",
    "lea rax, [rsp+0x510]",
    "mov [rsp+0x30+0x98], rax",
    "mov rcx, [rsp+0x510]",
    "mov rdx, [rsp+0x518]",
    "mov r8, [rsp+0x520]",
    "mov r9, [rsp+0x528]",
    "lea rax, [rsp+0x30]",
    "mov [rsp+0x20], rax",
    "mov qword ptr [rsp+0x28], 0",
    "call {unwind}",
    "add rsp, 0x508",
    "ret",
    raise = sym raise_from_trampoline,
    unwind = sym unwind_from_trampoline,
);

extern "C" {
    fn peloader_rtl_capture_context();
    fn peloader_rtl_restore_context();
    fn peloader_raise_exception();
    fn peloader_rtl_unwind_ex();
    fn peloader_rtl_unwind();
}

pub fn unwind_addr() -> usize {
    peloader_rtl_unwind as *const () as usize
}

pub fn capture_context_addr() -> usize {
    peloader_rtl_capture_context as *const () as usize
}

pub fn restore_context_addr() -> usize {
    peloader_rtl_restore_context as *const () as usize
}

pub fn raise_exception_addr() -> usize {
    peloader_raise_exception as *const () as usize
}

pub fn unwind_ex_addr() -> usize {
    peloader_rtl_unwind_ex as *const () as usize
}

fn rd<T: Copy>(base: usize, off: usize) -> T {
    unsafe { core::ptr::read_unaligned((base + off) as *const T) }
}

fn wr<T>(base: usize, off: usize, v: T) {
    unsafe { core::ptr::write_unaligned((base + off) as *mut T, v) }
}

/// Context register by x64 register number (rax=0 ... r15=15).
fn int_reg_off(reg: u32) -> usize {
    CTX_RAX + reg as usize * 8
}

unsafe fn restore_context(ctx: usize) -> ! {
    let f: extern "win64" fn(usize, usize) -> ! =
        core::mem::transmute(peloader_rtl_restore_context as *const () as usize);
    f(ctx, 0)
}

// ---------------------------------------------------------------------------
// Function tables
// ---------------------------------------------------------------------------

struct DynTable {
    base: usize,
    entries: usize,
    count: u32,
}

static DYN_TABLES: Mutex<Vec<DynTable>> = Mutex::new(Vec::new());

pub extern "win64" fn rtl_add_function_table(table: usize, count: u32, base: u64) -> u8 {
    DYN_TABLES.lock().unwrap().push(DynTable {
        base: base as usize,
        entries: table,
        count,
    });
    1
}

pub extern "win64" fn rtl_delete_function_table(table: usize) -> u8 {
    let mut t = DYN_TABLES.lock().unwrap();
    let before = t.len();
    t.retain(|d| d.entries != table);
    (t.len() != before) as u8
}

pub extern "win64" fn rtl_install_function_table_callback(
    _id: u64,
    _base: u64,
    _len: u32,
    _cb: usize,
    _ctx: usize,
    _dll: usize,
) -> u8 {
    1
}

fn search_table(entries: usize, count: usize, rva: u32) -> Option<usize> {
    let (mut lo, mut hi) = (0usize, count);
    while lo < hi {
        let mid = (lo + hi) / 2;
        let e = entries + mid * 12;
        let begin: u32 = rd(e, 0);
        let end: u32 = rd(e, 4);
        if rva < begin {
            hi = mid;
        } else if rva >= end {
            lo = mid + 1;
        } else {
            return Some(e);
        }
    }
    None
}

/// (function entry, image base) for a PC inside a PE module.
pub fn lookup_function_entry(pc: usize) -> Option<(usize, usize)> {
    for t in DYN_TABLES.lock().unwrap().iter() {
        if pc >= t.base {
            let rva = (pc - t.base) as u32;
            // Dynamic tables are not required to be sorted: linear scan.
            for i in 0..t.count as usize {
                let e = t.entries + i * 12;
                if rva >= rd::<u32>(e, 0) && rva < rd::<u32>(e, 4) {
                    return Some((e, t.base));
                }
            }
        }
    }
    let (base, pdata_rva, pdata_size) = loader::exception_directory(pc)?;
    let rva = (pc - base) as u32;
    search_table(base + pdata_rva as usize, pdata_size as usize / 12, rva).map(|e| (e, base))
}

pub extern "win64" fn rtl_lookup_function_entry(
    pc: u64,
    image_base: *mut u64,
    _history: *mut c_void,
) -> usize {
    match lookup_function_entry(pc as usize) {
        Some((e, base)) => {
            unsafe {
                if !image_base.is_null() {
                    *image_base = base as u64;
                }
            }
            e
        }
        None => 0,
    }
}

pub extern "win64" fn rtl_pc_to_file_header(pc: usize, base_out: *mut usize) -> usize {
    let base = loader::module_base_for_address(pc).unwrap_or(0);
    unsafe {
        if !base_out.is_null() {
            *base_out = base;
        }
    }
    base
}

// ---------------------------------------------------------------------------
// RtlVirtualUnwind
// ---------------------------------------------------------------------------

fn opcode_slots(op: u8, info: u8) -> usize {
    match op {
        1 => {
            if info == 0 {
                2
            } else {
                3
            }
        } // UWOP_ALLOC_LARGE
        4 => 2, // UWOP_SAVE_NONVOL
        5 => 3, // UWOP_SAVE_NONVOL_FAR
        8 => 2, // UWOP_SAVE_XMM128
        9 => 3, // UWOP_SAVE_XMM128_FAR
        _ => 1,
    }
}

/// Interprets the unwind codes of `func` for the frame at `ctx` and moves `ctx` to the
/// caller. Returns (language handler, handler data, establisher frame).
pub unsafe fn virtual_unwind(
    handler_type: u32,
    base: usize,
    pc: usize,
    mut func: usize,
    ctx: usize,
) -> (usize, usize, usize) {
    let mut frame: usize = rd(ctx, CTX_RSP);
    let mut handler = 0usize;
    let mut handler_data = 0usize;
    let mut mach_frame = false;
    let first_func = func;
    loop {
        let info = base + rd::<u32>(func, 8) as usize;
        let ver_flags: u8 = rd(info, 0);
        let version = ver_flags & 7;
        let flags = (ver_flags >> 3) as u32;
        let prolog: u8 = rd(info, 1);
        let count: u8 = rd(info, 2);
        let frame_byte: u8 = rd(info, 3);
        let frame_reg = (frame_byte & 0xF) as u32;
        let frame_off = (frame_byte >> 4) as usize;
        if version != 1 && version != 2 {
            break;
        }
        let codes = info + 4;
        if frame_reg != 0 {
            frame = rd::<usize>(ctx, int_reg_off(frame_reg)).wrapping_sub(frame_off * 16);
        }
        let begin = base + rd::<u32>(func, 0) as usize;
        let prolog_offset = if pc >= begin && pc < begin + prolog as usize && func == first_func {
            pc - begin
        } else {
            usize::MAX
        };
        let mut i = 0usize;
        while i < count as usize {
            let slot = codes + i * 2;
            let code_offset: u8 = rd(slot, 0);
            let opinfo: u8 = rd(slot, 1);
            let op = opinfo & 0xF;
            let info4 = opinfo >> 4;
            let slots = opcode_slots(op, info4);
            if prolog_offset != usize::MAX && (code_offset as usize) > prolog_offset {
                i += slots;
                continue;
            }
            let rsp: usize = rd(ctx, CTX_RSP);
            match op {
                0 => {
                    // UWOP_PUSH_NONVOL
                    wr::<usize>(ctx, int_reg_off(info4 as u32), rd::<usize>(rsp, 0));
                    wr::<usize>(ctx, CTX_RSP, rsp + 8);
                }
                1 => {
                    let size = if info4 == 0 {
                        rd::<u16>(slot, 2) as usize * 8
                    } else {
                        rd::<u32>(slot, 2) as usize
                    };
                    wr::<usize>(ctx, CTX_RSP, rsp + size);
                }
                2 => wr::<usize>(ctx, CTX_RSP, rsp + (info4 as usize + 1) * 8),
                3 => {
                    // UWOP_SET_FPREG
                    let fp: usize = rd(ctx, int_reg_off(frame_reg));
                    wr::<usize>(ctx, CTX_RSP, fp.wrapping_sub(frame_off * 16));
                }
                4 => {
                    let off = frame + rd::<u16>(slot, 2) as usize * 8;
                    wr::<usize>(ctx, int_reg_off(info4 as u32), rd::<usize>(off, 0));
                }
                5 => {
                    let off = frame + rd::<u32>(slot, 2) as usize;
                    wr::<usize>(ctx, int_reg_off(info4 as u32), rd::<usize>(off, 0));
                }
                8 => {
                    let off = frame + rd::<u16>(slot, 2) as usize * 16;
                    let v: u128 = rd(off, 0);
                    wr::<u128>(ctx, CTX_XMM0 + info4 as usize * 16, v);
                }
                9 => {
                    let off = frame + rd::<u32>(slot, 2) as usize;
                    let v: u128 = rd(off, 0);
                    wr::<u128>(ctx, CTX_XMM0 + info4 as usize * 16, v);
                }
                10 => {
                    // UWOP_PUSH_MACHFRAME
                    let mut sp = rsp;
                    if info4 != 0 {
                        sp += 8;
                    }
                    wr::<usize>(ctx, CTX_RIP, rd::<usize>(sp, 0));
                    wr::<usize>(ctx, CTX_RSP, rd::<usize>(sp, 24));
                    mach_frame = true;
                }
                _ => {}
            }
            i += slots;
        }
        let data = codes + ((count as usize + 1) & !1) * 2;
        if flags & UNW_FLAG_CHAININFO != 0 {
            func = data;
            continue;
        }
        if flags & handler_type != 0 && prolog_offset == usize::MAX {
            handler = base + rd::<u32>(data, 0) as usize;
            handler_data = data + 4;
        }
        break;
    }
    if !mach_frame {
        let rsp: usize = rd(ctx, CTX_RSP);
        wr::<usize>(ctx, CTX_RIP, rd::<usize>(rsp, 0));
        wr::<usize>(ctx, CTX_RSP, rsp + 8);
    }
    (handler, handler_data, frame)
}

pub extern "win64" fn rtl_virtual_unwind(
    handler_type: u32,
    base: u64,
    pc: u64,
    func: usize,
    ctx: usize,
    handler_data: *mut usize,
    establisher: *mut u64,
    _ctx_ptrs: *mut c_void,
) -> usize {
    let (h, d, f) = unsafe { virtual_unwind(handler_type, base as usize, pc as usize, func, ctx) };
    unsafe {
        if !handler_data.is_null() {
            *handler_data = d;
        }
        if !establisher.is_null() {
            *establisher = f as u64;
        }
    }
    h
}

// ---------------------------------------------------------------------------
// Dispatch
// ---------------------------------------------------------------------------

thread_local! {
    /// PE contexts from which control entered peloader's own exception code on this
    /// thread: raise points of exceptions being dispatched and starting points of
    /// unwinds in progress. Stack walks that reach a peloader frame continue from the
    /// nearest of these above it.
    ///
    /// Boxed because each saved CONTEXT is handed out (cloned) as a heap buffer whose
    /// address is passed to PE code; moving 1.2 KB arrays around inside the Vec gains nothing.
    #[allow(clippy::vec_box)]
    static ACTIVE: RefCell<Vec<Box<[u8; CONTEXT_SIZE]>>> = const { RefCell::new(Vec::new()) };
}

fn push_active(ctx: usize) {
    let mut saved = Box::new([0u8; CONTEXT_SIZE]);
    unsafe { core::ptr::copy_nonoverlapping(ctx as *const u8, saved.as_mut_ptr(), CONTEXT_SIZE) };
    ACTIVE.with(|a| a.borrow_mut().push(saved));
}

/// The registered PE context closest above `rsp` on the stack.
fn active_context_above(rsp: usize) -> Option<Box<[u8; CONTEXT_SIZE]>> {
    ACTIVE.with(|a| {
        a.borrow()
            .iter()
            .filter(|c| rd::<usize>(c.as_ptr() as usize, CTX_RSP) > rsp)
            .min_by_key(|c| rd::<usize>(c.as_ptr() as usize, CTX_RSP))
            .cloned()
    })
}

/// Forgets registered contexts that live below `rsp` (their frames are being abandoned).
fn drop_active_below(rsp: usize) {
    ACTIVE.with(|a| {
        a.borrow_mut()
            .retain(|c| rd::<usize>(c.as_ptr() as usize, CTX_RSP) > rsp)
    });
}

#[derive(Default)]
struct Dispatch {
    control_pc: usize,
    image_base: usize,
    function_entry: usize,
    establisher: usize,
    target_ip: usize,
    context_record: usize,
    language_handler: usize,
    handler_data: usize,
    history: usize,
    scope_index: u32,
}

impl Dispatch {
    fn to_raw(&self) -> [u8; 80] {
        let mut b = [0u8; 80];
        let p = b.as_mut_ptr() as usize;
        wr::<usize>(p, 0, self.control_pc);
        wr::<usize>(p, 8, self.image_base);
        wr::<usize>(p, 16, self.function_entry);
        wr::<usize>(p, 24, self.establisher);
        wr::<usize>(p, 32, self.target_ip);
        wr::<usize>(p, 40, self.context_record);
        wr::<usize>(p, 48, self.language_handler);
        wr::<usize>(p, 56, self.handler_data);
        wr::<usize>(p, 64, self.history);
        wr::<u32>(p, 72, self.scope_index);
        b
    }
}

/// One step of the stack walk: unwinds `ctx` to the caller and fills `d`.
/// Returns false when the walk cannot continue.
unsafe fn walk_step(handler_type: u32, d: &mut Dispatch, ctx: usize) -> bool {
    let mut pc: usize = rd(ctx, CTX_RIP);
    if loader::module_base_for_address(pc).is_none() {
        // A peloader (non-PE) frame: continue from the nearest PE context above it.
        match active_context_above(rd::<usize>(ctx, CTX_RSP)) {
            Some(outer) => {
                core::ptr::copy_nonoverlapping(outer.as_ptr(), ctx as *mut u8, CONTEXT_SIZE);
                pc = rd(ctx, CTX_RIP);
                if loader::module_base_for_address(pc).is_none() {
                    return false;
                }
            }
            None => return false,
        }
    }
    d.control_pc = pc;
    d.scope_index = 0;
    match lookup_function_entry(pc) {
        Some((func, base)) => {
            d.function_entry = func;
            d.image_base = base;
            let (h, data, frame) = virtual_unwind(handler_type, base, pc, func, ctx);
            d.language_handler = h;
            d.handler_data = data;
            d.establisher = frame;
        }
        None => {
            // Leaf function: the return address is on top of the stack.
            let rsp: usize = rd(ctx, CTX_RSP);
            d.function_entry = 0;
            d.image_base = 0;
            d.establisher = rsp;
            d.language_handler = 0;
            wr::<usize>(ctx, CTX_RIP, rd::<usize>(rsp, 0));
            wr::<usize>(ctx, CTX_RSP, rsp + 8);
        }
    }
    true
}

fn frame_valid(frame: usize) -> bool {
    let (lo, hi) = nt::stack_bounds();
    frame & 7 == 0 && frame >= lo.saturating_sub(0x1000_0000) && frame <= hi
}

static VECTORED: Mutex<Vec<(usize, usize)>> = Mutex::new(Vec::new());

pub extern "win64" fn add_vectored_exception_handler(first: u32, handler: usize) -> usize {
    let mut v = VECTORED.lock().unwrap();
    let id = handler ^ 0x5EA1;
    if first != 0 {
        v.insert(0, (id, handler));
    } else {
        v.push((id, handler));
    }
    id
}

pub extern "win64" fn remove_vectored_exception_handler(id: usize) -> u32 {
    let mut v = VECTORED.lock().unwrap();
    let before = v.len();
    v.retain(|(i, _)| *i != id);
    (v.len() != before) as u32
}

const EXCEPTION_CONTINUE_EXECUTION: i32 = -1;

unsafe fn call_vectored(rec: usize, ctx: usize) -> bool {
    let handlers: Vec<usize> = VECTORED.lock().unwrap().iter().map(|(_, h)| *h).collect();
    let ptrs = [rec, ctx];
    for h in handlers {
        let f: extern "win64" fn(*const usize) -> i32 = core::mem::transmute(h);
        if f(ptrs.as_ptr()) == EXCEPTION_CONTINUE_EXECUTION {
            return true;
        }
    }
    false
}

/// First pass: find a handler. Restores the (possibly modified) context when a handler
/// asks to continue execution; returns when nobody handled the exception.
fn leave_dispatch() {
    ACTIVE.with(|a| {
        a.borrow_mut().pop();
    });
}

unsafe fn dispatch_exception(rec: usize, ctx: usize) {
    if call_vectored(rec, ctx) {
        leave_dispatch();
        restore_context(ctx);
    }
    let mut walk = Box::new([0u8; CONTEXT_SIZE]);
    core::ptr::copy_nonoverlapping(ctx as *const u8, walk.as_mut_ptr(), CONTEXT_SIZE);
    let w = walk.as_mut_ptr() as usize;
    let mut d = Dispatch {
        context_record: w,
        ..Default::default()
    };
    for _ in 0..4096 {
        if !walk_step(UNW_FLAG_EHANDLER, &mut d, w) {
            break;
        }
        if d.establisher == 0 {
            break;
        }
        if !frame_valid(d.establisher) {
            let f: u32 = rd(rec, 4);
            wr::<u32>(rec, 4, f | EH_STACK_INVALID);
            break;
        }
        if d.language_handler != 0 {
            let raw = d.to_raw();
            let handler: extern "win64" fn(usize, usize, usize, usize) -> u32 =
                core::mem::transmute(d.language_handler);
            match handler(rec, d.establisher, ctx, raw.as_ptr() as usize) {
                EXCEPTION_CONTINUE_EXECUTION_DISP => {
                    let flags: u32 = rd(rec, 4);
                    if flags & EXCEPTION_NONCONTINUABLE != 0 {
                        fatal(STATUS_NONCONTINUABLE_EXCEPTION, rec, ctx);
                    }
                    leave_dispatch();
                    restore_context(ctx);
                }
                EXCEPTION_CONTINUE_SEARCH_DISP => {}
                _ => {}
            }
        }
        let pc: usize = rd(w, CTX_RIP);
        if pc == 0 || rd::<usize>(w, CTX_RSP) >= nt::stack_bounds().1 {
            break;
        }
    }
}

fn describe_address(pc: usize) -> String {
    match loader::describe_address(pc) {
        Some((name, off)) => format!("0x{:x} ({}+0x{:x})", pc, name, off),
        None => format!("0x{:x}", pc),
    }
}

fn exception_name(code: u32) -> &'static str {
    match code {
        STATUS_ACCESS_VIOLATION => "ACCESS_VIOLATION",
        STATUS_ILLEGAL_INSTRUCTION => "ILLEGAL_INSTRUCTION",
        STATUS_INTEGER_DIVIDE_BY_ZERO => "INTEGER_DIVIDE_BY_ZERO",
        STATUS_BREAKPOINT => "BREAKPOINT",
        0xC000_00FD => "STACK_OVERFLOW",
        0xC000_0409 => "STACK_BUFFER_OVERRUN (__fastfail)",
        0xE06D_7363 => "C++ exception (MSVC)",
        0x2047_4343 => "C++ exception (GCC)",
        0xC000_0135 => "DLL_NOT_FOUND",
        _ => "exception",
    }
}

unsafe fn fatal(code: u32, rec: usize, ctx: usize) -> ! {
    let addr: usize = rd(rec, 16);
    eprintln!(
        "peloader: unhandled Windows exception 0x{:08X} ({}) at {}",
        code,
        exception_name(code),
        describe_address(addr)
    );
    if code == STATUS_ACCESS_VIOLATION && rd::<u32>(rec, 24) >= 2 {
        let kind: usize = rd(rec, 32);
        let target: usize = rd(rec, 40);
        eprintln!(
            "peloader:   {} of address 0x{:x}",
            match kind {
                0 => "read",
                1 => "write",
                _ => "execute",
            },
            target
        );
    }
    let _ = ctx;
    crate::crt::flush_all();
    sys::_exit(code as c_int)
}

/// Full Windows behaviour for an exception: vectored handlers, frame handlers, then the
/// unhandled-exception filter, then termination.
unsafe fn handle_exception(rec: usize, ctx: usize) -> ! {
    push_active(ctx);
    dispatch_exception(rec, ctx);
    leave_dispatch();
    let filter = crate::kernel32::unhandled_exception_filter_ptr();
    if filter != 0 {
        let ptrs = [rec, ctx];
        let f: extern "win64" fn(*const usize) -> i32 = core::mem::transmute(filter);
        if f(ptrs.as_ptr()) == EXCEPTION_CONTINUE_EXECUTION {
            restore_context(ctx);
        }
    }
    let code: u32 = rd(rec, 0);
    fatal(code, rec, ctx)
}

extern "win64" fn raise_from_trampoline(
    code: u32,
    flags: u32,
    nargs: u32,
    args: *const usize,
    ctx: usize,
) {
    let mut rec = [0u8; REC_SIZE];
    let r = rec.as_mut_ptr() as usize;
    let n = nargs.min(15);
    wr::<u32>(r, 0, code);
    wr::<u32>(r, 4, flags & EXCEPTION_NONCONTINUABLE);
    wr::<usize>(r, 16, rd::<usize>(ctx, CTX_RIP));
    wr::<u32>(r, 24, n);
    for i in 0..n as usize {
        wr::<usize>(r, 32 + i * 8, unsafe { *args.add(i) });
    }
    if crate::win32::trace_enabled() {
        eprintln!(
            "[seh] RaiseException(0x{:08X}) at {}",
            code,
            describe_address(rd(ctx, CTX_RIP))
        );
    }
    unsafe { handle_exception(r, ctx) }
}

/// Used by kernel32's RaiseException entry when called from Rust code paths.
pub fn raise_exception(code: u32, flags: u32, nargs: u32, args: *const usize) {
    let f: extern "win64" fn(u32, u32, u32, *const usize) =
        unsafe { core::mem::transmute(peloader_raise_exception as *const () as usize) };
    f(code, flags, nargs, args);
}

pub extern "win64" fn rtl_raise_exception(rec: usize) {
    if rec == 0 {
        return;
    }
    let code: u32 = rd(rec, 0);
    let flags: u32 = rd(rec, 4);
    let n: u32 = rd(rec, 24);
    raise_exception(code, flags, n, (rec + 32) as *const usize);
}

// ---------------------------------------------------------------------------
// Unwinding
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
extern "win64" fn unwind_from_trampoline(
    end_frame: usize,
    target_ip: usize,
    rec_in: usize,
    retval: usize,
    caller_ctx: usize,
    ctx_out: usize,
) {
    unsafe { unwind_ex(end_frame, target_ip, rec_in, retval, caller_ctx, ctx_out) }
}

unsafe fn unwind_ex(
    end_frame: usize,
    target_ip: usize,
    rec_in: usize,
    retval: usize,
    caller_ctx: usize,
    ctx_out: usize,
) -> ! {
    // The context buffer the caller handed us (or our own if it passed none).
    let mut own = Box::new([0u8; CONTEXT_SIZE]);
    let ctx = if ctx_out != 0 {
        ctx_out
    } else {
        own.as_mut_ptr() as usize
    };
    core::ptr::copy_nonoverlapping(caller_ctx as *const u8, ctx as *mut u8, CONTEXT_SIZE);
    // Handlers called below may raise nested exceptions (GCC's cleanup protocol does);
    // their stack walks continue from this PE caller across our own frames.
    push_active(caller_ctx);

    let mut local_rec = [0u8; REC_SIZE];
    let rec = if rec_in != 0 {
        rec_in
    } else {
        let r = local_rec.as_mut_ptr() as usize;
        wr::<u32>(r, 0, STATUS_UNWIND);
        wr::<usize>(r, 16, rd::<usize>(ctx, CTX_RIP));
        r
    };
    let flags: u32 = rd(rec, 4);
    wr::<u32>(
        rec,
        4,
        flags | EH_UNWINDING | if end_frame == 0 { EH_EXIT_UNWIND } else { 0 },
    );

    let mut next = Box::new([0u8; CONTEXT_SIZE]);
    let n = next.as_mut_ptr() as usize;
    core::ptr::copy_nonoverlapping(ctx as *const u8, next.as_mut_ptr(), CONTEXT_SIZE);

    let mut d = Dispatch {
        target_ip,
        context_record: ctx,
        ..Default::default()
    };
    for _ in 0..4096 {
        if !walk_step(UNW_FLAG_UHANDLER, &mut d, n) {
            break;
        }
        if d.establisher == 0 {
            break;
        }
        if d.language_handler != 0 {
            if end_frame != 0 && d.establisher > end_frame {
                eprintln!("peloader: invalid unwind target frame 0x{:x}", end_frame);
                break;
            }
            if d.establisher == end_frame {
                let f: u32 = rd(rec, 4);
                wr::<u32>(rec, 4, f | EH_TARGET_UNWIND);
            }
            d.context_record = ctx;
            let raw = d.to_raw();
            let handler: extern "win64" fn(usize, usize, usize, usize) -> u32 =
                core::mem::transmute(d.language_handler);
            if handler(rec, d.establisher, ctx, raw.as_ptr() as usize)
                == EXCEPTION_COLLIDED_UNWIND_DISP
            {
                let f: u32 = rd(rec, 4);
                wr::<u32>(rec, 4, f | EH_COLLIDED_UNWIND);
            } else {
                let f: u32 = rd(rec, 4);
                wr::<u32>(rec, 4, f & !EH_COLLIDED_UNWIND);
            }
        }
        if d.establisher == end_frame {
            break;
        }
        core::ptr::copy_nonoverlapping(n as *const u8, ctx as *mut u8, CONTEXT_SIZE);
    }
    // longjmp through RtlUnwind (msvcrt): resume with the registers saved by setjmp.
    if rd::<u32>(rec, 0) == STATUS_LONGJUMP && rd::<u32>(rec, 24) >= 1 {
        let jb: usize = rd(rec, 32);
        for (src, dst) in [
            (0x08, CTX_RBX),
            (0x10, CTX_RSP),
            (0x18, CTX_RBP),
            (0x20, CTX_RSI),
            (0x28, CTX_RDI),
            (0x30, CTX_R12),
            (0x38, CTX_R12 + 8),
            (0x40, CTX_R12 + 16),
            (0x48, CTX_R12 + 24),
        ] {
            wr::<usize>(ctx, dst, rd::<usize>(jb, src));
        }
        wr::<u32>(ctx, CTX_MXCSR, rd::<u32>(jb, 0x58));
        for i in 0..10 {
            wr::<u128>(ctx, CTX_XMM0 + (6 + i) * 16, rd::<u128>(jb, 0x60 + i * 16));
        }
    }
    wr::<usize>(ctx, CTX_RAX, retval);
    wr::<usize>(ctx, CTX_RIP, target_ip);
    // Every frame below the target, including peloader's own, is abandoned.
    drop_active_below(rd(ctx, CTX_RSP));
    let keep = own; // keep `own` alive until the jump
    let _ = &keep;
    restore_context(ctx)
}

// ---------------------------------------------------------------------------
// __C_specific_handler
// ---------------------------------------------------------------------------

const EXCEPTION_EXECUTE_HANDLER: u32 = 1;

pub extern "win64" fn c_specific_handler(
    rec: usize,
    frame: usize,
    ctx: usize,
    dispatch: usize,
) -> u32 {
    unsafe {
        let base: usize = rd(dispatch, 8);
        let pc: usize = rd(dispatch, 0);
        let table: usize = rd(dispatch, 56);
        let target_ip: usize = rd(dispatch, 32);
        let count: u32 = rd(table, 0);
        let start: u32 = rd(dispatch, 72);
        let flags: u32 = rd(rec, 4);
        for i in start..count {
            let e = table + 4 + i as usize * 16;
            let begin = base + rd::<u32>(e, 0) as usize;
            let end = base + rd::<u32>(e, 4) as usize;
            let handler_rva: u32 = rd(e, 8);
            let jump: u32 = rd(e, 12);
            if pc < begin || pc >= end {
                continue;
            }
            if flags & (EH_UNWINDING | EH_EXIT_UNWIND) != 0 {
                if jump != 0 {
                    continue;
                }
                if flags & EH_TARGET_UNWIND != 0 && target_ip >= begin && target_ip < end {
                    break;
                }
                wr::<u32>(dispatch, 72, i + 1);
                let term: extern "win64" fn(u8, usize) =
                    core::mem::transmute(base + handler_rva as usize);
                term(1, frame);
            } else {
                if jump == 0 {
                    continue;
                }
                if handler_rva != EXCEPTION_EXECUTE_HANDLER {
                    let ptrs = [rec, ctx];
                    let filter: extern "win64" fn(*const usize, usize) -> i32 =
                        core::mem::transmute(base + handler_rva as usize);
                    match filter(ptrs.as_ptr(), frame) {
                        1 => {}
                        0 => continue,
                        -1 => return EXCEPTION_CONTINUE_EXECUTION_DISP,
                        _ => continue,
                    }
                }
                let history: usize = rd(dispatch, 64);
                let dctx: usize = rd(dispatch, 40);
                let f: extern "win64" fn(usize, usize, usize, usize, usize, usize) =
                    core::mem::transmute(peloader_rtl_unwind_ex as *const () as usize);
                f(frame, base + jump as usize, rec, 0, dctx, history);
            }
        }
    }
    EXCEPTION_CONTINUE_SEARCH_DISP
}

// ---------------------------------------------------------------------------
// Linux signals -> Windows exceptions
// ---------------------------------------------------------------------------

// ucontext_t -> uc_mcontext.gregs[] (offset 40), Linux register order.
const UC_GREGS: usize = 40;
const REG_R8: usize = 0;
const REG_RDI: usize = 8;
const REG_RSI: usize = 9;
const REG_RBP: usize = 10;
const REG_RBX: usize = 11;
const REG_RDX: usize = 12;
const REG_RAX: usize = 13;
const REG_RCX: usize = 14;
const REG_RSP: usize = 15;
const REG_RIP: usize = 16;
const REG_EFL: usize = 17;
const REG_ERR: usize = 19;

fn greg(uc: usize, r: usize) -> usize {
    rd(uc, UC_GREGS + r * 8)
}

fn set_greg(uc: usize, r: usize, v: usize) {
    wr(uc, UC_GREGS + r * 8, v)
}

extern "win64" fn dispatch_from_signal(rec: usize, ctx: usize) {
    unsafe { handle_exception(rec, ctx) }
}

extern "C" fn signal_handler(sig: c_int, info: *mut u8, uc: *mut c_void) {
    let uc = uc as usize;
    let rip = greg(uc, REG_RIP);
    if loader::module_base_for_address(rip).is_none() || nt::current_teb() == 0 {
        // A fault in peloader itself: fall back to the default action.
        unsafe {
            let dfl = sys::SigAction {
                sa_sigaction: 0,
                sa_mask: [0; 16],
                sa_flags: 0,
                sa_restorer: 0,
            };
            sys::sigaction(sig, &dfl, core::ptr::null_mut());
        }
        return;
    }
    let (code, params): (u32, [usize; 2]) = match sig {
        sys::SIGSEGV | sys::SIGBUS => {
            let addr: usize = rd(info as usize, 16);
            let write = greg(uc, REG_ERR) & 2 != 0;
            let exec = addr == rip;
            (
                STATUS_ACCESS_VIOLATION,
                [if exec { 8 } else { write as usize }, addr],
            )
        }
        sys::SIGFPE => (STATUS_INTEGER_DIVIDE_BY_ZERO, [0, 0]),
        sys::SIGILL => (STATUS_ILLEGAL_INSTRUCTION, [0, 0]),
        _ => (STATUS_BREAKPOINT, [0, 0]),
    };
    // Build CONTEXT + EXCEPTION_RECORD on the faulting thread's stack, below its red zone,
    // and make the signal return into the dispatcher.
    let rsp = greg(uc, REG_RSP);
    let ctx = (rsp - 0x2000) & !0xF;
    let rec = ctx - 0x100;
    let new_rsp = (rec - 0x40) & !0xF;
    unsafe {
        core::ptr::write_bytes(ctx as *mut u8, 0, CONTEXT_SIZE);
        core::ptr::write_bytes(rec as *mut u8, 0, REC_SIZE);
    }
    let map = [
        (REG_RAX, CTX_RAX),
        (REG_RCX, CTX_RCX),
        (REG_RDX, CTX_RDX),
        (REG_RBX, CTX_RBX),
        (REG_RSP, CTX_RSP),
        (REG_RBP, CTX_RBP),
        (REG_RSI, CTX_RSI),
        (REG_RDI, CTX_RDI),
    ];
    for (g, c) in map {
        wr::<usize>(ctx, c, greg(uc, g));
    }
    for i in 0..8 {
        wr::<usize>(ctx, CTX_R8 + i * 8, greg(uc, REG_R8 + i));
    }
    wr::<usize>(ctx, CTX_RIP, rip);
    wr::<u32>(ctx, CTX_EFLAGS, greg(uc, REG_EFL) as u32);
    wr::<u32>(ctx, CTX_FLAGS, 0x10000F);
    wr::<u32>(ctx, CTX_MXCSR, 0x1F80);
    wr::<u16>(ctx, 0x100 + 24, 0x1F80u16); // FltSave.MxCsr
    wr::<u32>(rec, 0, code);
    wr::<usize>(rec, 16, rip);
    wr::<u32>(
        rec,
        24,
        if code == STATUS_ACCESS_VIOLATION {
            2
        } else {
            0
        },
    );
    wr::<usize>(rec, 32, params[0]);
    wr::<usize>(rec, 40, params[1]);
    // Return into dispatch_from_signal(rec, ctx) with a fake return address of 0.
    wr::<usize>(new_rsp - 8, 0, 0);
    set_greg(uc, REG_RSP, new_rsp - 8);
    set_greg(uc, REG_RIP, dispatch_from_signal as *const () as usize);
    set_greg(uc, REG_RCX, rec);
    set_greg(uc, REG_RDX, ctx);
}

/// Routes CPU faults raised by PE code into Windows exception dispatch.
pub fn install_signal_handlers() {
    let act = sys::SigAction {
        sa_sigaction: signal_handler as *const () as usize,
        sa_mask: [0; 16],
        sa_flags: (sys::SA_SIGINFO) as c_int,
        sa_restorer: 0,
    };
    for sig in [
        sys::SIGSEGV,
        sys::SIGBUS,
        sys::SIGFPE,
        sys::SIGILL,
        sys::SIGTRAP,
    ] {
        unsafe {
            sys::sigaction(sig, &act, core::ptr::null_mut());
        }
    }
}
