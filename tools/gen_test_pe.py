#!/usr/bin/env python3
"""
Generates standards-compliant x86-64 Windows PE32+ test executables (console & GUI)
with proper DOS/NT headers, sections (.text, .rdata, .data, .reloc), Import Directory,
IAT, and Base Relocation Table.
"""

import os
import struct
import sys

FILE_ALIGN = 0x200
SECT_ALIGN = 0x1000
IMAGE_BASE = 0x0000000140000000


def align(val: int, a: int) -> int:
    return (val + a - 1) & ~(a - 1)


class CodeBuf:
    """Minimal x86-64 assembler helper with RIP-relative and branch fixups."""

    def __init__(self, base_rva: int):
        self.base_rva = base_rva
        self.buf = bytearray()
        self.labels = {}
        self.rip_fixups = []   # (pos_of_disp32, target_rva)
        self.lbl_fixups = []   # (pos_of_rel32, label_name)

    @property
    def rva(self) -> int:
        return self.base_rva + len(self.buf)

    def emit(self, b: bytes):
        self.buf.extend(b)

    def label(self, name: str):
        self.labels[name] = self.rva

    def sub_rsp(self, n: int):
        if n <= 0x7F:
            self.emit(bytes([0x48, 0x83, 0xEC, n]))
        else:
            self.emit(b"\x48\x81\xEC" + struct.pack("<I", n))

    def add_rsp(self, n: int):
        if n <= 0x7F:
            self.emit(bytes([0x48, 0x83, 0xC4, n]))
        else:
            self.emit(b"\x48\x81\xC4" + struct.pack("<I", n))

    def lea_rip(self, reg: str, target_rva: int):
        prefix = {
            "rcx": b"\x48\x8D\x0D",
            "rdx": b"\x48\x8D\x15",
            "r8":  b"\x4C\x8D\x05",
            "r9":  b"\x4C\x8D\x0D",
        }[reg]
        self.emit(prefix)
        self.rip_fixups.append((len(self.buf), target_rva))
        self.emit(b"\x00\x00\x00\x00")

    def mov_rdx_rip_mem(self, target_rva: int):
        self.emit(b"\x48\x8B\x15")
        self.rip_fixups.append((len(self.buf), target_rva))
        self.emit(b"\x00\x00\x00\x00")

    def call_iat(self, iat_rva: int):
        self.emit(b"\xFF\x15")
        self.rip_fixups.append((len(self.buf), iat_rva))
        self.emit(b"\x00\x00\x00\x00")

    def jmp_iat(self, iat_rva: int):
        self.emit(b"\xFF\x25")
        self.rip_fixups.append((len(self.buf), iat_rva))
        self.emit(b"\x00\x00\x00\x00")

    def je(self, label: str):
        self.emit(b"\x0F\x84")
        self.lbl_fixups.append((len(self.buf), label))
        self.emit(b"\x00\x00\x00\x00")

    def jle(self, label: str):
        self.emit(b"\x0F\x8E")
        self.lbl_fixups.append((len(self.buf), label))
        self.emit(b"\x00\x00\x00\x00")

    def jmp(self, label: str):
        self.emit(b"\xE9")
        self.lbl_fixups.append((len(self.buf), label))
        self.emit(b"\x00\x00\x00\x00")

    def mov_rsp_qword_imm32(self, disp8: int, imm32: int):
        assert 0 <= disp8 <= 0x7F
        self.emit(bytes([0x48, 0xC7, 0x44, 0x24, disp8]) + struct.pack("<i", imm32))

    def mov_rsp_dword_imm32(self, disp8: int, imm32: int):
        assert 0 <= disp8 <= 0x7F
        self.emit(bytes([0xC7, 0x44, 0x24, disp8]) + struct.pack("<i", imm32))

    def finalize(self) -> bytes:
        for pos, target_rva in self.rip_fixups:
            insn_end = self.base_rva + pos + 4
            disp = target_rva - insn_end
            struct.pack_into("<i", self.buf, pos, disp)
        for pos, label in self.lbl_fixups:
            insn_end = self.base_rva + pos + 4
            disp = self.labels[label] - insn_end
            struct.pack_into("<i", self.buf, pos, disp)
        return bytes(self.buf)


def build_rdata(rdata_rva: int, imports: list, strings: dict):
    """
    Build .rdata containing:
      - Import Directory Table (IMAGE_IMPORT_DESCRIPTOR[])
      - ILT arrays
      - IAT arrays
      - DLL name strings + IMAGE_IMPORT_BY_NAME entries
      - User strings (returned as name -> rva map)
    """
    buf = bytearray()
    num_dlls = len(imports)
    desc_table_off = 0
    buf.extend(b"\x00" * ((num_dlls + 1) * 20))

    # Align to 8 bytes
    while len(buf) % 8:
        buf.append(0)

    iat_rvas = {}
    dll_ilt_offs = []
    dll_iat_offs = []

    for dll_name, funcs in imports:
        ilt_off = len(buf)
        dll_ilt_offs.append(ilt_off)
        buf.extend(b"\x00" * ((len(funcs) + 1) * 8))

        iat_off = len(buf)
        dll_iat_offs.append(iat_off)
        for idx, fn in enumerate(funcs):
            iat_rvas[(dll_name, fn)] = rdata_rva + iat_off + idx * 8
        buf.extend(b"\x00" * ((len(funcs) + 1) * 8))

    # Strings for DLL names and Hint/Name entries
    for i, (dll_name, funcs) in enumerate(imports):
        dll_name_off = len(buf)
        buf.extend(dll_name.encode("ascii") + b"\x00")
        if len(buf) % 2:
            buf.append(0)

        ilt_off = dll_ilt_offs[i]
        iat_off = dll_iat_offs[i]

        for j, fn in enumerate(funcs):
            hn_off = len(buf)
            buf.extend(struct.pack("<H", 0))  # Hint = 0
            buf.extend(fn.encode("ascii") + b"\x00")
            if len(buf) % 2:
                buf.append(0)
            hn_rva = rdata_rva + hn_off
            struct.pack_into("<Q", buf, ilt_off + j * 8, hn_rva)
            struct.pack_into("<Q", buf, iat_off + j * 8, hn_rva)

        # Fill IMAGE_IMPORT_DESCRIPTOR
        struct.pack_into(
            "<IIIII",
            buf,
            desc_table_off + i * 20,
            rdata_rva + ilt_off,      # OriginalFirstThunk
            0,                        # TimeDateStamp
            0,                        # ForwarderChain
            rdata_rva + dll_name_off, # Name
            rdata_rva + iat_off,      # FirstThunk
        )

    str_rvas = {}
    for key, val in strings.items():
        str_rvas[key] = rdata_rva + len(buf)
        buf.extend(val)
        if not val.endswith(b"\x00"):
            buf.append(0)

    import_dir_size = (num_dlls + 1) * 20
    return bytes(buf), iat_rvas, str_rvas, import_dir_size


def build_reloc(reloc_rvas: list) -> bytes:
    """Build .reloc section from list of RVAs requiring IMAGE_REL_BASED_DIR64."""
    pages = {}
    for rva in reloc_rvas:
        page = rva & ~0xFFF
        off = rva & 0xFFF
        pages.setdefault(page, []).append(off)

    buf = bytearray()
    for page in sorted(pages.keys()):
        entries = [(10 << 12) | off for off in sorted(pages[page])]
        if len(entries) % 2 == 1:
            entries.append(0)  # IMAGE_REL_BASED_ABSOLUTE padding for 4-byte alignment
        block_size = 8 + len(entries) * 2
        buf.extend(struct.pack("<II", page, block_size))
        for e in entries:
            buf.extend(struct.pack("<H", e))
    return bytes(buf)


def assemble_pe(
    subsystem: int,
    entry_rva: int,
    sections: list,
    import_dir: tuple,
    reloc_dir: tuple,
    export_dir: tuple = (0, 0),
    is_dll: bool = False,
) -> bytes:
    """
    sections: list of (name, virtual_address, raw_bytes, characteristics)
    """
    dos_hdr = bytearray(0x80)
    struct.pack_into("<H", dos_hdr, 0, 0x5A4D)    # MZ
    struct.pack_into("<I", dos_hdr, 0x3C, 0x80)   # e_lfanew

    num_sections = len(sections)
    opt_hdr_size = 0xF0  # Standard PE32+ Optional Header (112 + 16*8 = 240)
    headers_raw_end = 0x80 + 4 + 20 + opt_hdr_size + num_sections * 40
    size_of_headers = align(headers_raw_end, FILE_ALIGN)

    # Compute raw offsets and size_of_image
    sec_meta = []
    cur_raw = size_of_headers
    max_va_end = SECT_ALIGN
    for name, va, data, chars in sections:
        vsize = len(data)
        rsize = align(len(data), FILE_ALIGN)
        sec_meta.append((name, va, vsize, cur_raw, rsize, data, chars))
        cur_raw += rsize
        max_va_end = max(max_va_end, align(va + max(vsize, 1), SECT_ALIGN))

    size_of_image = max_va_end

    # COFF File Header (20 bytes)
    coff_chars = 0x2022 if is_dll else 0x0022
    coff = struct.pack(
        "<HHIIIHH",
        0x8664,           # Machine: AMD64
        num_sections,     # NumberOfSections
        0,                # TimeDateStamp
        0,                # PointerToSymbolTable
        0,                # NumberOfSymbols
        opt_hdr_size,     # SizeOfOptionalHeader
        coff_chars,       # Characteristics: EXECUTABLE_IMAGE | LARGE_ADDRESS_AWARE [| DLL]
    )

    # Optional Header PE32+ (240 bytes)
    opt = bytearray(opt_hdr_size)
    struct.pack_into("<H", opt, 0, 0x020B)            # Magic: PE32+
    opt[2] = 14                                        # MajorLinkerVersion
    struct.pack_into("<I", opt, 16, entry_rva)        # AddressOfEntryPoint
    struct.pack_into("<Q", opt, 24, IMAGE_BASE)       # ImageBase
    struct.pack_into("<I", opt, 32, SECT_ALIGN)       # SectionAlignment
    struct.pack_into("<I", opt, 36, FILE_ALIGN)       # FileAlignment
    struct.pack_into("<H", opt, 40, 6)                # MajorOperatingSystemVersion
    struct.pack_into("<H", opt, 48, 6)                # MajorSubsystemVersion
    struct.pack_into("<I", opt, 56, size_of_image)    # SizeOfImage
    struct.pack_into("<I", opt, 60, size_of_headers)  # SizeOfHeaders
    struct.pack_into("<H", opt, 68, subsystem)        # Subsystem
    struct.pack_into("<H", opt, 70, 0x0160)           # DllCharacteristics: HIGH_ENTROPY_VA | DYNAMIC_BASE | NX_COMPAT
    struct.pack_into("<Q", opt, 72, 0x100000)         # SizeOfStackReserve
    struct.pack_into("<Q", opt, 80, 0x1000)           # SizeOfStackCommit
    struct.pack_into("<Q", opt, 88, 0x100000)         # SizeOfHeapReserve
    struct.pack_into("<Q", opt, 96, 0x1000)           # SizeOfHeapCommit
    struct.pack_into("<I", opt, 108, 16)              # NumberOfRvaAndSizes

    # Data Directory[0] = Export Table
    struct.pack_into("<II", opt, 112 + 0 * 8, export_dir[0], export_dir[1])
    # Data Directory[1] = Import Table
    struct.pack_into("<II", opt, 112 + 1 * 8, import_dir[0], import_dir[1])
    # Data Directory[5] = Base Relocation Table
    struct.pack_into("<II", opt, 112 + 5 * 8, reloc_dir[0], reloc_dir[1])

    # Section Headers
    sec_hdrs = bytearray()
    for name, va, vsize, roff, rsize, _data, chars in sec_meta:
        raw_name = name.encode("ascii")[:8].ljust(8, b"\x00")
        sec_hdrs.extend(
            raw_name
            + struct.pack("<IIIIIIHHI", vsize, va, rsize, roff, 0, 0, 0, 0, chars)
        )

    out = bytearray()
    out.extend(dos_hdr)
    out.extend(b"PE\x00\x00")
    out.extend(coff)
    out.extend(opt)
    out.extend(sec_hdrs)
    out.extend(b"\x00" * (size_of_headers - len(out)))

    for _name, _va, _vsize, roff, rsize, data, _chars in sec_meta:
        assert len(out) == roff
        out.extend(data)
        out.extend(b"\x00" * (rsize - len(data)))

    return bytes(out)


def generate_hello_console(path: str):
    text_rva = 0x1000
    rdata_rva = 0x2000
    data_rva = 0x3000
    reloc_rva = 0x4000

    msg = b"Hello from a real x86-64 Windows PE executable running on LFS!\r\n"
    imports = [("KERNEL32.dll", ["GetStdHandle", "WriteFile", "ExitProcess"])]
    rdata, iat, strs, imp_size = build_rdata(rdata_rva, imports, {"msg": msg})

    # .data holds an absolute 64-bit pointer to `msg` (relocated via .reloc!)
    data = struct.pack("<Q", IMAGE_BASE + strs["msg"])
    reloc = build_reloc([data_rva])

    c = CodeBuf(text_rva)
    c.sub_rsp(0x38)                                          # align + shadow + 5th arg + local written
    c.emit(b"\xB9" + struct.pack("<i", -11))                 # mov ecx, STD_OUTPUT_HANDLE (-11)
    c.call_iat(iat[("KERNEL32.dll", "GetStdHandle")])
    c.emit(b"\x48\x89\xC1")                                  # mov rcx, rax
    c.mov_rdx_rip_mem(data_rva)                              # mov rdx, [rip + msg_ptr] (tests .reloc!)
    c.emit(b"\x41\xB8" + struct.pack("<I", len(msg)))        # mov r8d, len(msg)
    c.emit(b"\x4C\x8D\x4C\x24\x28")                          # lea r9, [rsp + 0x28]
    c.mov_rsp_qword_imm32(0x20, 0)                           # mov qword ptr [rsp+0x20], 0
    c.call_iat(iat[("KERNEL32.dll", "WriteFile")])
    c.emit(b"\x31\xC9")                                      # xor ecx, ecx
    c.call_iat(iat[("KERNEL32.dll", "ExitProcess")])
    c.add_rsp(0x38)
    c.emit(b"\x31\xC0\xC3")                                  # xor eax, eax; ret
    text = c.finalize()

    pe = assemble_pe(
        subsystem=3,  # WINDOWS_CUI
        entry_rva=text_rva,
        sections=[
            (".text",  text_rva,  text,  0x60000020),  # R-X | CODE
            (".rdata", rdata_rva, rdata, 0x40000040),  # R-- | IDATA
            (".data",  data_rva,  data,  0xC0000040),  # RW- | IDATA
            (".reloc", reloc_rva, reloc, 0x42000040),  # R-- | DISCARDABLE
        ],
        import_dir=(rdata_rva, imp_size),
        reloc_dir=(reloc_rva, len(reloc)),
    )
    with open(path, "wb") as f:
        f.write(pe)


def generate_hello_msgbox(path: str):
    text_rva = 0x1000
    rdata_rva = 0x2000
    data_rva = 0x3000
    reloc_rva = 0x4000

    body = b"Hello from a Windows GUI PE32+ binary!\nRendered natively via peloader-gui (X11) on LFS.\x00"
    caption = b"LFS PE Loader - MessageBoxA\x00"

    imports = [
        ("USER32.dll", ["MessageBoxA"]),
        ("KERNEL32.dll", ["ExitProcess"]),
    ]
    rdata, iat, strs, imp_size = build_rdata(
        rdata_rva, imports, {"body": body, "caption": caption}
    )

    data = struct.pack("<Q", IMAGE_BASE + strs["body"])
    reloc = build_reloc([data_rva])

    c = CodeBuf(text_rva)
    c.sub_rsp(0x28)
    c.emit(b"\x31\xC9")                                      # xor ecx, ecx (hWnd=NULL)
    c.mov_rdx_rip_mem(data_rva)                              # mov rdx, [rip + body_ptr]
    c.lea_rip("r8", strs["caption"])                         # lea r8, [rip + caption]
    c.emit(b"\x45\x31\xC9")                                  # xor r9d, r9d (MB_OK)
    c.call_iat(iat[("USER32.dll", "MessageBoxA")])
    c.emit(b"\x31\xC9")                                      # xor ecx, ecx
    c.call_iat(iat[("KERNEL32.dll", "ExitProcess")])
    c.add_rsp(0x28)
    c.emit(b"\x31\xC0\xC3")
    text = c.finalize()

    pe = assemble_pe(
        subsystem=2,  # WINDOWS_GUI
        entry_rva=text_rva,
        sections=[
            (".text",  text_rva,  text,  0x60000020),
            (".rdata", rdata_rva, rdata, 0x40000040),
            (".data",  data_rva,  data,  0xC0000040),
            (".reloc", reloc_rva, reloc, 0x42000040),
        ],
        import_dir=(rdata_rva, imp_size),
        reloc_dir=(reloc_rva, len(reloc)),
    )
    with open(path, "wb") as f:
        f.write(pe)


def generate_hello_gui(path: str):
    text_rva = 0x1000
    rdata_rva = 0x2000
    data_rva = 0x3000
    reloc_rva = 0x4000

    cls_name = b"LfsPeGuiClass\x00"
    win_title = b"LFS PE Loader - Native Win32 Window\x00"
    hdr_text = b"Windows PE32+ GUI running on Linux From Scratch!"
    body_text = b"Loaded by peloader (Rust) + peloader-gui (X11). Close window to exit."

    imports = [
        ("USER32.dll", [
            "RegisterClassExA",
            "CreateWindowExA",
            "ShowWindow",
            "GetMessageA",
            "TranslateMessage",
            "DispatchMessageA",
            "DefWindowProcA",
            "BeginPaint",
            "EndPaint",
            "FillRect",
            "PostQuitMessage",
        ]),
        ("GDI32.dll", [
            "CreateSolidBrush",
            "DeleteObject",
            "SetTextColor",
            "TextOutA",
        ]),
        ("KERNEL32.dll", ["ExitProcess"]),
    ]
    rdata, iat, strs, imp_size = build_rdata(
        rdata_rva,
        imports,
        {
            "cls": cls_name,
            "title": win_title,
            "hdr": hdr_text + b"\x00",
            "body": body_text + b"\x00",
        },
    )

    c = CodeBuf(text_rva)

    # --- WndProc(rcx=hwnd, edx=msg, r8=wparam, r9=lparam) at text_rva ---
    wndproc_rva = c.rva
    c.emit(b"\x83\xFA\x0F")                                  # cmp edx, WM_PAINT (0x0F)
    c.je("on_paint")
    c.emit(b"\x83\xFA\x02")                                  # cmp edx, WM_DESTROY (0x02)
    c.je("on_destroy")
    c.jmp_iat(iat[("USER32.dll", "DefWindowProcA")])         # tail-call DefWindowProcA

    c.label("on_destroy")
    c.sub_rsp(0x28)
    c.emit(b"\x31\xC9")                                      # xor ecx, ecx
    c.call_iat(iat[("USER32.dll", "PostQuitMessage")])
    c.emit(b"\x31\xC0")                                      # xor eax, eax
    c.add_rsp(0x28)
    c.emit(b"\xC3")                                          # ret

    c.label("on_paint")
    c.emit(b"\x53\x56")                                      # push rbx; push rsi
    c.sub_rsp(0x88)                                          # 0x00..0x20 shadow, 0x20 arg5, 0x28..0x38 RECT, 0x38..0x80 PAINTSTRUCT
    c.emit(b"\x48\x89\xCB")                                  # mov rbx, rcx (hwnd)
    c.emit(b"\x48\x8D\x54\x24\x38")                          # lea rdx, [rsp+0x38] (&ps)
    c.call_iat(iat[("USER32.dll", "BeginPaint")])
    c.emit(b"\x48\x89\xC6")                                  # mov rsi, rax (hdc)

    # Header bar brush RGB(0x11, 0x44, 0xAA) -> COLORREF 0x00AA4411
    c.emit(b"\xB9" + struct.pack("<I", 0x00AA4411))          # mov ecx, 0x00AA4411
    c.call_iat(iat[("GDI32.dll", "CreateSolidBrush")])
    c.emit(b"\x49\x89\xC0")                                  # mov r8, rax (hbrush)
    c.mov_rsp_dword_imm32(0x28, 0)                           # rc.left = 0
    c.mov_rsp_dword_imm32(0x2C, 0)                           # rc.top = 0
    c.mov_rsp_dword_imm32(0x30, 520)                         # rc.right = 520
    c.mov_rsp_dword_imm32(0x34, 56)                          # rc.bottom = 56
    c.emit(b"\x48\x89\xF1")                                  # mov rcx, rsi (hdc)
    c.emit(b"\x48\x8D\x54\x24\x28")                          # lea rdx, [rsp+0x28] (&rc)
    c.call_iat(iat[("USER32.dll", "FillRect")])

    # White header text
    c.emit(b"\x48\x89\xF1")                                  # mov rcx, rsi
    c.emit(b"\xBA" + struct.pack("<I", 0x00FFFFFF))          # mov edx, white
    c.call_iat(iat[("GDI32.dll", "SetTextColor")])
    c.emit(b"\x48\x89\xF1")                                  # mov rcx, rsi
    c.emit(b"\xBA" + struct.pack("<I", 20))                  # x = 20
    c.emit(b"\x41\xB8" + struct.pack("<I", 20))              # y = 20
    c.lea_rip("r9", strs["hdr"])                             # text
    c.mov_rsp_qword_imm32(0x20, len(hdr_text))               # len
    c.call_iat(iat[("GDI32.dll", "TextOutA")])

    # Dark body text
    c.emit(b"\x48\x89\xF1")                                  # mov rcx, rsi
    c.emit(b"\xBA" + struct.pack("<I", 0x00202020))          # mov edx, dark gray
    c.call_iat(iat[("GDI32.dll", "SetTextColor")])
    c.emit(b"\x48\x89\xF1")                                  # mov rcx, rsi
    c.emit(b"\xBA" + struct.pack("<I", 20))                  # x = 20
    c.emit(b"\x41\xB8" + struct.pack("<I", 90))              # y = 90
    c.lea_rip("r9", strs["body"])                            # text
    c.mov_rsp_qword_imm32(0x20, len(body_text))              # len
    c.call_iat(iat[("GDI32.dll", "TextOutA")])

    # EndPaint(hwnd, &ps)
    c.emit(b"\x48\x89\xD9")                                  # mov rcx, rbx (hwnd)
    c.emit(b"\x48\x8D\x54\x24\x38")                          # lea rdx, [rsp+0x38]
    c.call_iat(iat[("USER32.dll", "EndPaint")])
    c.emit(b"\x31\xC0")                                      # xor eax, eax
    c.add_rsp(0x88)
    c.emit(b"\x5E\x5B\xC3")                                  # pop rsi; pop rbx; ret

    # --- Entry point (WinMain) ---
    entry_rva = c.rva
    c.sub_rsp(0x98)                                          # 0x00..0x60 args, 0x60..0x90 MSG (48 bytes)

    # RegisterClassExA(&wc) where wc lives in .data (with .reloc DIR64 fixups!)
    c.lea_rip("rcx", data_rva)
    c.call_iat(iat[("USER32.dll", "RegisterClassExA")])

    # CreateWindowExA(0, cls, title, WS_OVERLAPPEDWINDOW, 120, 120, 520, 240, 0, 0, 0, 0)
    c.emit(b"\x31\xC9")                                      # ex_style = 0
    c.lea_rip("rdx", strs["cls"])
    c.lea_rip("r8", strs["title"])
    c.emit(b"\x41\xB9" + struct.pack("<I", 0x00CF0000))      # WS_OVERLAPPEDWINDOW
    c.mov_rsp_qword_imm32(0x20, 120)                         # x
    c.mov_rsp_qword_imm32(0x28, 120)                         # y
    c.mov_rsp_qword_imm32(0x30, 520)                         # width
    c.mov_rsp_qword_imm32(0x38, 240)                         # height
    c.mov_rsp_qword_imm32(0x40, 0)                           # parent
    c.mov_rsp_qword_imm32(0x48, 0)                           # menu
    c.mov_rsp_qword_imm32(0x50, 0)                           # instance
    c.mov_rsp_qword_imm32(0x58, 0)                           # param
    c.call_iat(iat[("USER32.dll", "CreateWindowExA")])

    # ShowWindow(hwnd, SW_SHOW=5)
    c.emit(b"\x48\x89\xC1")                                  # mov rcx, rax
    c.emit(b"\xBA" + struct.pack("<I", 5))                   # SW_SHOW
    c.call_iat(iat[("USER32.dll", "ShowWindow")])

    # Message loop
    c.label("msg_loop")
    c.emit(b"\x48\x8D\x4C\x24\x60")                          # lea rcx, [rsp+0x60] (&msg)
    c.emit(b"\x31\xD2")                                      # xor edx, edx
    c.emit(b"\x45\x31\xC0")                                  # xor r8d, r8d
    c.emit(b"\x45\x31\xC9")                                  # xor r9d, r9d
    c.call_iat(iat[("USER32.dll", "GetMessageA")])
    c.emit(b"\x85\xC0")                                      # test eax, eax
    c.jle("msg_done")
    c.emit(b"\x48\x8D\x4C\x24\x60")                          # lea rcx, [rsp+0x60]
    c.call_iat(iat[("USER32.dll", "TranslateMessage")])
    c.emit(b"\x48\x8D\x4C\x24\x60")                          # lea rcx, [rsp+0x60]
    c.call_iat(iat[("USER32.dll", "DispatchMessageA")])
    c.jmp("msg_loop")

    c.label("msg_done")
    c.emit(b"\x31\xC9")                                      # xor ecx, ecx
    c.call_iat(iat[("KERNEL32.dll", "ExitProcess")])
    c.add_rsp(0x98)
    c.emit(b"\x31\xC0\xC3")
    text = c.finalize()

    # Pre-populated WNDCLASSEXA (80 bytes) in .data:
    #   +0:  cbSize = 80
    #   +8:  lpfnWndProc = IMAGE_BASE + wndproc_rva (relocated!)
    #   +48: hbrBackground = COLOR_WINDOW + 1 = 6
    #   +64: lpszClassName = IMAGE_BASE + strs["cls"] (relocated!)
    wc = bytearray(80)
    struct.pack_into("<I", wc, 0, 80)
    struct.pack_into("<Q", wc, 8, IMAGE_BASE + wndproc_rva)
    struct.pack_into("<Q", wc, 48, 6)
    struct.pack_into("<Q", wc, 64, IMAGE_BASE + strs["cls"])
    reloc = build_reloc([data_rva + 8, data_rva + 64])

    pe = assemble_pe(
        subsystem=2,  # WINDOWS_GUI
        entry_rva=entry_rva,
        sections=[
            (".text",  text_rva,  text,  0x60000020),
            (".rdata", rdata_rva, rdata, 0x40000040),
            (".data",  data_rva,  bytes(wc), 0xC0000040),
            (".reloc", reloc_rva, reloc, 0x42000040),
        ],
        import_dir=(rdata_rva, imp_size),
        reloc_dir=(reloc_rva, len(reloc)),
    )
    with open(path, "wb") as f:
        f.write(pe)


def validate_pe(path: str):
    """Independent PE32+ parser check to verify headers, imports, and relocations."""
    with open(path, "rb") as f:
        raw = f.read()

    assert struct.unpack_from("<H", raw, 0)[0] == 0x5A4D, "bad MZ"
    pe_off = struct.unpack_from("<I", raw, 0x3C)[0]
    assert raw[pe_off:pe_off + 4] == b"PE\x00\x00", "bad PE sig"
    machine, nsec = struct.unpack_from("<HH", raw, pe_off + 4)
    assert machine == 0x8664, "bad machine"
    opt_off = pe_off + 24
    opt_magic = struct.unpack_from("<H", raw, opt_off)[0]
    assert opt_magic == 0x020B, "bad PE32+ magic"
    entry_rva = struct.unpack_from("<I", raw, opt_off + 16)[0]
    img_size = struct.unpack_from("<I", raw, opt_off + 56)[0]
    subsystem = struct.unpack_from("<H", raw, opt_off + 68)[0]
    imp_rva, imp_sz = struct.unpack_from("<II", raw, opt_off + 112 + 8)
    rel_rva, rel_sz = struct.unpack_from("<II", raw, opt_off + 112 + 40)

    # Simulate virtual image mapping
    img = bytearray(img_size)
    sec_off = opt_off + struct.unpack_from("<H", raw, pe_off + 20)[0]
    for i in range(nsec):
        o = sec_off + i * 40
        vsize, va, rsize, roff = struct.unpack_from("<IIII", raw, o + 8)
        img[va:va + vsize] = raw[roff:roff + vsize]

    # Verify imports
    def cstr(rva):
        end = img.index(0, rva)
        return img[rva:end].decode("ascii")

    imp_count = 0
    d = imp_rva
    while True:
        ilt, _, _, name_rva, iat = struct.unpack_from("<IIIII", img, d)
        if ilt == 0 and name_rva == 0 and iat == 0:
            break
        dll = cstr(name_rva)
        p = ilt
        while True:
            ent = struct.unpack_from("<Q", img, p)[0]
            if ent == 0:
                break
            _fn = cstr(ent + 2)
            imp_count += 1
            p += 8
        d += 20

    # Verify relocations
    rel_count = 0
    off = rel_rva
    while off + 8 <= rel_rva + rel_sz:
        page_rva, bsz = struct.unpack_from("<II", img, off)
        for pos in range(off + 8, off + bsz, 2):
            val = struct.unpack_from("<H", img, pos)[0]
            if (val >> 12) == 10:
                rel_count += 1
        off += bsz

    sub_name = "WINDOWS_GUI" if subsystem == 2 else "WINDOWS_CUI"
    print(
        f"OK  {os.path.basename(path):20s}  {len(raw):5d}B  {sub_name:11s}  "
        f"entry=0x{entry_rva:04x}  imports={imp_count:2d}  relocs={rel_count}"
    )


def build_exports(edata_rva: int, dll_name: str, exports: list) -> bytes:
    """
    Build .edata (IMAGE_EXPORT_DIRECTORY) for a list of (func_name, func_rva).
    """
    exports = sorted(exports, key=lambda x: x[0])
    n = len(exports)
    buf = bytearray(40)  # IMAGE_EXPORT_DIRECTORY
    eat_off = len(buf)
    buf.extend(b"\x00" * (n * 4))
    enpt_off = len(buf)
    buf.extend(b"\x00" * (n * 4))
    eot_off = len(buf)
    buf.extend(b"\x00" * (n * 2))

    dll_name_off = len(buf)
    buf.extend(dll_name.encode("ascii") + b"\x00")

    for i, (fn_name, fn_rva) in enumerate(exports):
        name_off = len(buf)
        buf.extend(fn_name.encode("ascii") + b"\x00")
        struct.pack_into("<I", buf, eat_off + i * 4, fn_rva)
        struct.pack_into("<I", buf, enpt_off + i * 4, edata_rva + name_off)
        struct.pack_into("<H", buf, eot_off + i * 2, i)

    struct.pack_into(
        "<IIHHIIIIIII",
        buf,
        0,
        0,                   # Characteristics
        0,                   # TimeDateStamp
        0, 0,                # MajorVersion, MinorVersion
        edata_rva + dll_name_off,
        1,                   # Base ordinal
        n,                   # NumberOfFunctions
        n,                   # NumberOfNames
        edata_rva + eat_off,
        edata_rva + enpt_off,
        edata_rva + eot_off,
    )
    return bytes(buf)


def generate_seal_helper_dll(path: str):
    """Real PE32+ DLL with DllMain + exported SealGreet function."""
    text_rva = 0x1000
    rdata_rva = 0x2000
    edata_rva = 0x3000

    msg = b"Hello from an external PE32+ DLL loaded natively by peloader!\r\n"
    imports = [("KERNEL32.dll", ["GetStdHandle", "WriteFile"])]
    rdata, iat, strs, imp_size = build_rdata(rdata_rva, imports, {"msg": msg})

    c = CodeBuf(text_rva)
    # DllMain(hinst, reason, reserved) -> return 1 (TRUE)
    dllmain_rva = c.rva
    c.emit(b"\xB8\x01\x00\x00\x00\xC3")  # mov eax, 1; ret

    # Exported SealGreet() -> prints msg via KERNEL32!WriteFile
    greet_rva = c.rva
    c.sub_rsp(0x38)
    c.emit(b"\xB9" + struct.pack("<i", -11))
    c.call_iat(iat[("KERNEL32.dll", "GetStdHandle")])
    c.emit(b"\x48\x89\xC1")
    c.lea_rip("rdx", strs["msg"])
    c.emit(b"\x41\xB8" + struct.pack("<I", len(msg)))
    c.emit(b"\x4C\x8D\x4C\x24\x28")
    c.mov_rsp_qword_imm32(0x20, 0)
    c.call_iat(iat[("KERNEL32.dll", "WriteFile")])
    c.add_rsp(0x38)
    c.emit(b"\xB8\x2A\x00\x00\x00\xC3")  # mov eax, 42; ret
    text = c.finalize()

    edata = build_exports(edata_rva, "seal_helper.dll", [("SealGreet", greet_rva)])

    pe = assemble_pe(
        subsystem=3,
        entry_rva=dllmain_rva,
        sections=[
            (".text",  text_rva,  text,  0x60000020),
            (".rdata", rdata_rva, rdata, 0x40000040),
            (".edata", edata_rva, edata, 0x40000040),
        ],
        import_dir=(rdata_rva, imp_size),
        reloc_dir=(0, 0),
        export_dir=(edata_rva, len(edata)),
        is_dll=True,
    )
    with open(path, "wb") as f:
        f.write(pe)


def generate_hello_dll(path: str):
    """PE32+ EXE that statically imports SealGreet from seal_helper.dll AND calls LoadLibraryA/GetProcAddress."""
    text_rva = 0x1000
    rdata_rva = 0x2000

    imports = [
        ("seal_helper.dll", ["SealGreet"]),
        ("KERNEL32.dll", ["LoadLibraryA", "GetProcAddress", "ExitProcess"]),
    ]
    rdata, iat, strs, imp_size = build_rdata(
        rdata_rva,
        imports,
        {"dll": b"seal_helper.dll\x00", "fn": b"SealGreet\x00"},
    )

    c = CodeBuf(text_rva)
    c.sub_rsp(0x28)
    # 1. Static import call into seal_helper.dll!SealGreet
    c.call_iat(iat[("seal_helper.dll", "SealGreet")])
    # 2. Dynamic LoadLibraryA("seal_helper.dll") + GetProcAddress(hmod, "SealGreet")
    c.lea_rip("rcx", strs["dll"])
    c.call_iat(iat[("KERNEL32.dll", "LoadLibraryA")])
    c.emit(b"\x48\x89\xC1")  # mov rcx, rax
    c.lea_rip("rdx", strs["fn"])
    c.call_iat(iat[("KERNEL32.dll", "GetProcAddress")])
    c.emit(b"\xFF\xD0")      # call rax
    c.emit(b"\x31\xC9")      # xor ecx, ecx
    c.call_iat(iat[("KERNEL32.dll", "ExitProcess")])
    c.add_rsp(0x28)
    c.emit(b"\x31\xC0\xC3")
    text = c.finalize()

    pe = assemble_pe(
        subsystem=3,
        entry_rva=text_rva,
        sections=[
            (".text",  text_rva,  text,  0x60000020),
            (".rdata", rdata_rva, rdata, 0x40000040),
        ],
        import_dir=(rdata_rva, imp_size),
        reloc_dir=(0, 0),
    )
    with open(path, "wb") as f:
        f.write(pe)


def main():
    out_dir = sys.argv[1] if len(sys.argv) > 1 else "tests"
    os.makedirs(out_dir, exist_ok=True)
    targets = [
        (os.path.join(out_dir, "hello_console.exe"), generate_hello_console),
        (os.path.join(out_dir, "hello_msgbox.exe"), generate_hello_msgbox),
        (os.path.join(out_dir, "hello_gui.exe"), generate_hello_gui),
        (os.path.join(out_dir, "seal_helper.dll"), generate_seal_helper_dll),
        (os.path.join(out_dir, "hello_dll.exe"), generate_hello_dll),
    ]
    for path, fn in targets:
        fn(path)
        validate_pe(path)


if __name__ == "__main__":
    main()
