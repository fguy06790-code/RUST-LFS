//! `sealboot` — Custom `#![no_std]` Rust x86-64 UEFI Bootloader (`BOOTX64.EFI`).
//!
//! Capabilities:
//!   - Parses `\EFI\SealBoot\sealboot.conf` from the EFI System Partition (ESP)
//!   - Auto-detects Linux kernels (`\vmlinuz`), GRUB (`\EFI\SealLinux\grubx64.efi`),
//!     and Windows Boot Manager (`\EFI\Microsoft\Boot\bootmgfw.efi`)
//!   - Draws the Seal Linux logo (the seal) via UEFI GOP next to an interactive boot menu
//!   - Boots Linux kernels natively via EFI Stub (`LoadImage` + UTF-16 `load_options` + `StartImage`)
//!     and chainloads Windows / GRUB seamlessly

#![no_std]
#![no_main]

mod config;
mod fs;
mod gop;
mod uefi;

use core::ffi::c_void;
use core::panic::PanicInfo;
use core::ptr;

use config::{BootConfig, BootEntry, EntryKind, FixedStr};
use uefi::{
    ascii_to_utf16, print_ascii, EfiBootServices, EfiFileProtocol, EfiHandle, EfiInputKey,
    EfiLoadedImageProtocol, EfiSimpleTextInputProtocol, EfiSimpleTextOutputProtocol, EfiStatus,
    EfiSystemTable, ATTR_BLACK_ON_CYAN, ATTR_CYAN_ON_BLACK, ATTR_GRAY_ON_BLACK,
    ATTR_WHITE_ON_BLACK, ATTR_YELLOW_ON_BLACK, EFI_LOADED_IMAGE_PROTOCOL_GUID, EFI_RESET_COLD,
    EFI_RESET_SHUTDOWN, EFI_SUCCESS, SCAN_DOWN, SCAN_UP,
};

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    loop {
        core::hint::spin_loop();
    }
}

fn load_config(bs: *mut EfiBootServices, root: *mut EfiFileProtocol) -> BootConfig {
    let mut cfg = BootConfig::new();

    if let Some((buf, len)) = fs::read_file_pool(bs, root, "\\EFI\\SealBoot\\sealboot.conf") {
        let slice = unsafe { core::slice::from_raw_parts(buf, len) };
        if let Ok(text) = core::str::from_utf8(slice) {
            cfg.parse_into(text);
        }
        unsafe { ((*bs).free_pool)(buf) };
    }

    // Auto-discover entries if sealboot.conf had none
    if cfg.count == 0 {
        if fs::file_exists(root, "\\vmlinuz") {
            cfg.push(BootEntry::image(
                "Seal Linux 0.1.0 (EFI Stub - KDE Plasma)",
                "\\vmlinuz",
                "root=LABEL=SEALROOT initrd=\\initrd.img rw quiet",
            ));
            cfg.push(BootEntry::image(
                "Seal Linux 0.1.0 (Recovery Console)",
                "\\vmlinuz",
                "root=LABEL=SEALROOT initrd=\\initrd.img rw",
            ));
        }
        if fs::file_exists(root, "\\EFI\\SealLinux\\grubx64.efi") {
            cfg.push(BootEntry::image(
                "Seal Linux (GRUB UEFI)",
                "\\EFI\\SealLinux\\grubx64.efi",
                "",
            ));
        }
        if fs::file_exists(root, "\\EFI\\Microsoft\\Boot\\bootmgfw.efi") {
            cfg.push(BootEntry::image(
                "Windows Boot Manager",
                "\\EFI\\Microsoft\\Boot\\bootmgfw.efi",
                "",
            ));
        }
    }

    // Always append Reboot & Shutdown utility entries
    cfg.push(BootEntry {
        title: FixedStr::from_str("Reboot System"),
        path: FixedStr::empty(),
        options: FixedStr::empty(),
        kind: EntryKind::Reboot,
    });
    cfg.push(BootEntry {
        title: FixedStr::from_str("Power Off"),
        path: FixedStr::empty(),
        options: FixedStr::empty(),
        kind: EntryKind::Shutdown,
    });

    cfg
}

/// `n` in decimal, written into `buf` (no allocator in UEFI).
fn format_u32(mut n: u32, buf: &mut [u8; 10]) -> &str {
    let mut i = buf.len();
    loop {
        i -= 1;
        buf[i] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    core::str::from_utf8(&buf[i..]).unwrap_or("?")
}

fn draw_countdown(con_out: *mut EfiSimpleTextOutputProtocol, row: usize, countdown: Option<u32>) {
    unsafe {
        ((*con_out).set_cursor_position)(con_out, 2, row);
        if let Some(secs) = countdown {
            ((*con_out).set_attribute)(con_out, ATTR_YELLOW_ON_BLACK);
            print_ascii(con_out, "Auto-booting default entry in ");
            let mut digits = [0u8; 10];
            print_ascii(con_out, format_u32(secs, &mut digits));
            print_ascii(con_out, "s...        ");
        } else {
            ((*con_out).set_attribute)(con_out, ATTR_GRAY_ON_BLACK);
            print_ascii(con_out, "Auto-boot timer paused.                       ");
        }
    }
}

fn draw_menu(
    bs: *mut EfiBootServices,
    con_out: *mut EfiSimpleTextOutputProtocol,
    cfg: &BootConfig,
    selected: usize,
    countdown: Option<u32>,
) {
    unsafe {
        ((*con_out).set_attribute)(con_out, ATTR_WHITE_ON_BLACK);
        ((*con_out).clear_screen)(con_out);
        ((*con_out).enable_cursor)(con_out, false);
        ((*con_out).set_attribute)(con_out, ATTR_CYAN_ON_BLACK);
    }

    // The UEFI text console only shows ASCII; each header line is placed at column 2.
    const RULE: &str = "======================================================";
    for (row, text) in [
        RULE,
        "SEALBOOT 0.1.0 - Seal Linux UEFI Boot Manager (Rust)",
        RULE,
    ]
    .iter()
    .enumerate()
    {
        unsafe { ((*con_out).set_cursor_position)(con_out, 2, 1 + row) };
        print_ascii(con_out, text);
    }

    for (i, entry) in cfg.entries.iter().take(cfg.count).enumerate() {
        unsafe {
            ((*con_out).set_cursor_position)(con_out, 3, 6 + i * 2);
            if i == selected {
                ((*con_out).set_attribute)(con_out, ATTR_BLACK_ON_CYAN);
            } else {
                ((*con_out).set_attribute)(con_out, ATTR_WHITE_ON_BLACK);
            }
        }
        if i == selected {
            print_ascii(con_out, " > ");
        } else {
            print_ascii(con_out, "   ");
        }
        print_ascii(con_out, entry.title.as_str());
        print_ascii(con_out, "   ");
    }

    unsafe {
        ((*con_out).set_attribute)(con_out, ATTR_GRAY_ON_BLACK);
        ((*con_out).set_cursor_position)(con_out, 2, 8 + cfg.count * 2);
    }
    print_ascii(
        con_out,
        "Controls: [Up/Down] Select  [Enter] Boot  [R] Reboot  [S] Power Off\n",
    );

    draw_countdown(con_out, 10 + cfg.count * 2, countdown);

    // Draw the Seal Linux crest in the top-right corner of the framebuffer
    gop::draw_seal_crest(bs);
}

fn poll_key(con_in: *mut EfiSimpleTextInputProtocol) -> Option<EfiInputKey> {
    let mut key = EfiInputKey::default();
    let st = unsafe { ((*con_in).read_key_stroke)(con_in, &mut key) };
    if st == EFI_SUCCESS {
        Some(key)
    } else {
        None
    }
}

fn boot_efi_entry(
    image_handle: EfiHandle,
    device_handle: EfiHandle,
    bs: *mut EfiBootServices,
    root: *mut EfiFileProtocol,
    con_out: *mut EfiSimpleTextOutputProtocol,
    entry: &BootEntry,
) -> EfiStatus {
    unsafe {
        ((*con_out).set_attribute)(con_out, ATTR_CYAN_ON_BLACK);
        ((*con_out).clear_screen)(con_out);
        ((*con_out).enable_cursor)(con_out, true);
    }
    print_ascii(con_out, "sealboot: loading ");
    print_ascii(con_out, entry.path.as_str());
    print_ascii(con_out, " ...\n");

    let (img_buf, img_len) = match fs::read_file_pool(bs, root, entry.path.as_str()) {
        Some(pair) => pair,
        None => {
            unsafe { ((*con_out).set_attribute)(con_out, ATTR_YELLOW_ON_BLACK) };
            print_ascii(
                con_out,
                "sealboot: ERROR - file not found on EFI System Partition!\n",
            );
            print_ascii(con_out, "Press any key to return to menu...\n");
            return 1;
        }
    };

    let mut child_handle: EfiHandle = ptr::null_mut();
    let load_st = unsafe {
        ((*bs).load_image)(
            false,
            image_handle,
            ptr::null(),
            img_buf,
            img_len,
            &mut child_handle,
        )
    };
    unsafe { ((*bs).free_pool)(img_buf) };

    if load_st != EFI_SUCCESS || child_handle.is_null() {
        unsafe { ((*con_out).set_attribute)(con_out, ATTR_YELLOW_ON_BLACK) };
        print_ascii(
            con_out,
            "sealboot: LoadImage failed (is CONFIG_EFI_STUB=y enabled?)\n",
        );
        return load_st;
    }

    // Bind device_handle and UTF-16 kernel command line options on child LoadedImageProtocol
    let mut child_li_ptr: *mut c_void = ptr::null_mut();
    let mut wopts = [0u16; 256];
    let li_st = unsafe {
        ((*bs).handle_protocol)(
            child_handle,
            &EFI_LOADED_IMAGE_PROTOCOL_GUID,
            &mut child_li_ptr,
        )
    };
    if li_st == EFI_SUCCESS && !child_li_ptr.is_null() {
        let child_li = child_li_ptr as *mut EfiLoadedImageProtocol;
        unsafe {
            (*child_li).device_handle = device_handle;
            if !entry.options.is_empty() {
                let chars = ascii_to_utf16(entry.options.as_str(), &mut wopts);
                (*child_li).load_options = wopts.as_mut_ptr() as *mut c_void;
                (*child_li).load_options_size = ((chars + 1) * 2) as u32;
            }
        }
    }

    print_ascii(
        con_out,
        "sealboot: transferring control via StartImage...\n",
    );
    let start_st = unsafe { ((*bs).start_image)(child_handle, ptr::null_mut(), ptr::null_mut()) };
    if start_st != EFI_SUCCESS {
        unsafe { ((*bs).unload_image)(child_handle) };
    }
    start_st
}

/// UEFI entry point.
///
/// # Safety
/// Called only by the firmware, with a valid image handle and system table.
#[no_mangle]
pub unsafe extern "efiapi" fn efi_main(
    image_handle: EfiHandle,
    system_table: *mut EfiSystemTable,
) -> EfiStatus {
    let st = unsafe { &*system_table };
    let bs = st.boot_services;
    let rt = st.runtime_services;
    let con_in = st.con_in;
    let con_out = st.con_out;

    // Disable UEFI 5-minute watchdog timer so menu doesn't auto-reset
    unsafe {
        ((*bs).set_watchdog_timer)(0, 0, 0, ptr::null());
    }

    // Locate our own LoadedImageProtocol to obtain the EFI System Partition device handle
    let mut self_li_ptr: *mut c_void = ptr::null_mut();
    let li_status = unsafe {
        ((*bs).handle_protocol)(
            image_handle,
            &EFI_LOADED_IMAGE_PROTOCOL_GUID,
            &mut self_li_ptr,
        )
    };
    if li_status != EFI_SUCCESS || self_li_ptr.is_null() {
        print_ascii(con_out, "sealboot: failed to locate LoadedImageProtocol\n");
        return li_status;
    }
    let device_handle = unsafe { (*(self_li_ptr as *mut EfiLoadedImageProtocol)).device_handle };

    let root = match fs::open_root_volume(bs, device_handle) {
        Some(r) => r,
        None => {
            print_ascii(
                con_out,
                "sealboot: failed to open EFI System Partition volume\n",
            );
            return 1;
        }
    };

    let cfg = load_config(bs, root);
    let mut selected: usize = 0;
    // Auto-boot only when there is something to boot: with only "Reboot System" and
    // "Power Off" left, the countdown would restart the machine over and over.
    let has_bootable = cfg
        .entries
        .iter()
        .take(cfg.count)
        .any(|e| !matches!(e.kind, EntryKind::Reboot | EntryKind::Shutdown));
    let mut timer: Option<u32> = if cfg.timeout_secs > 0 && has_bootable {
        Some(cfg.timeout_secs)
    } else {
        None
    };

    let countdown_row = 10 + cfg.count * 2;
    let mut full_redraw = true;

    loop {
        if full_redraw {
            draw_menu(bs, con_out, &cfg, selected, timer);
            full_redraw = false;
        }

        // Poll keyboard in 50ms slices; flicker-free in-place countdown updates
        let mut boot_now = false;
        let mut ticks = 0u32;
        loop {
            if let Some(key) = poll_key(con_in) {
                let had_timer = timer.is_some();
                timer = None;
                if key.scan_code == SCAN_UP {
                    selected = if selected == 0 {
                        cfg.count.saturating_sub(1)
                    } else {
                        selected - 1
                    };
                    full_redraw = true;
                    break;
                } else if key.scan_code == SCAN_DOWN {
                    selected = (selected + 1) % cfg.count.max(1);
                    full_redraw = true;
                    break;
                } else if key.unicode_char == b'r' as u16 || key.unicode_char == b'R' as u16 {
                    unsafe { ((*rt).reset_system)(EFI_RESET_COLD, EFI_SUCCESS, 0, ptr::null()) };
                } else if key.unicode_char == b's' as u16 || key.unicode_char == b'S' as u16 {
                    unsafe {
                        ((*rt).reset_system)(EFI_RESET_SHUTDOWN, EFI_SUCCESS, 0, ptr::null())
                    };
                } else if key.unicode_char == b'\r' as u16 || key.unicode_char == b'\n' as u16 {
                    boot_now = true;
                    break;
                } else if had_timer {
                    draw_countdown(con_out, countdown_row, None);
                }
            }

            unsafe {
                ((*bs).stall)(50_000); // 50ms
            }
            ticks += 1;
            if ticks >= 20 {
                ticks = 0;
                if let Some(rem) = timer {
                    if rem <= 1 {
                        boot_now = true;
                        break;
                    } else {
                        timer = Some(rem - 1);
                        draw_countdown(con_out, countdown_row, timer);
                    }
                }
            }
        }

        if boot_now && selected < cfg.count {
            full_redraw = true;
            let entry = cfg.entries[selected];
            match entry.kind {
                EntryKind::Reboot => unsafe {
                    ((*rt).reset_system)(EFI_RESET_COLD, EFI_SUCCESS, 0, ptr::null());
                },
                EntryKind::Shutdown => unsafe {
                    ((*rt).reset_system)(EFI_RESET_SHUTDOWN, EFI_SUCCESS, 0, ptr::null());
                },
                EntryKind::EfiImage => {
                    let status =
                        boot_efi_entry(image_handle, device_handle, bs, root, con_out, &entry);
                    if status != EFI_SUCCESS {
                        // Wait for a keypress before returning to menu
                        while poll_key(con_in).is_none() {
                            unsafe { ((*bs).stall)(50_000) };
                        }
                    }
                }
            }
        }
    }
}
