//! UEFI Graphics Output Protocol (GOP) renderer: draws the Seal Linux logo (the seal on a
//! white disc) in the top-right corner of the framebuffer, blended over what is there.

use core::ffi::c_void;
use core::ptr;

use crate::uefi::{
    EfiBootServices, EfiGraphicsOutputProtocol, EFI_GRAPHICS_OUTPUT_PROTOCOL_GUID, EFI_SUCCESS,
};

/// Width and height of the logo bitmap (see tools/gen_sealboot_logo.py).
const LOGO_SIZE: i32 = 128;
/// The logo as raw RGBA pixels, row by row, generated from branding/seal-logo.png.
static LOGO_RGBA: &[u8; (LOGO_SIZE * LOGO_SIZE * 4) as usize] = include_bytes!("seal_logo.rgba");

/// Space between the logo and the screen edges, in pixels.
const MARGIN: i32 = 36;

struct Framebuffer {
    base: *mut u32,
    width: i32,
    height: i32,
    stride: i32,
    is_bgr: bool,
}

impl Framebuffer {
    fn pack_color(&self, r: u8, g: u8, b: u8) -> u32 {
        if self.is_bgr {
            ((r as u32) << 16) | ((g as u32) << 8) | (b as u32)
        } else {
            ((b as u32) << 16) | ((g as u32) << 8) | (r as u32)
        }
    }

    fn unpack_color(&self, px: u32) -> (u8, u8, u8) {
        let (hi, mid, lo) = ((px >> 16) as u8, (px >> 8) as u8, px as u8);
        if self.is_bgr {
            (hi, mid, lo)
        } else {
            (lo, mid, hi)
        }
    }

    fn index(&self, x: i32, y: i32) -> Option<isize> {
        (x >= 0 && y >= 0 && x < self.width && y < self.height)
            .then(|| (y as isize) * (self.stride as isize) + (x as isize))
    }

    /// Blends an RGBA pixel over the framebuffer pixel at (x, y).
    fn blend_pixel(&self, x: i32, y: i32, r: u8, g: u8, b: u8, a: u8) {
        let Some(idx) = self.index(x, y) else {
            return;
        };
        if a == 0 {
            return;
        }
        let color = if a == 255 {
            self.pack_color(r, g, b)
        } else {
            let old = unsafe { ptr::read_volatile(self.base.offset(idx)) };
            let (or, og, ob) = self.unpack_color(old);
            let mix = |new: u8, old: u8| -> u8 {
                ((new as u32 * a as u32 + old as u32 * (255 - a as u32) + 127) / 255) as u8
            };
            self.pack_color(mix(r, or), mix(g, og), mix(b, ob))
        };
        unsafe { ptr::write_volatile(self.base.offset(idx), color) };
    }

    /// Draws the seal logo in the top-right corner (skipped on screens too small for it).
    fn draw_logo(&self) {
        let left = self.width - LOGO_SIZE - MARGIN;
        let top = MARGIN;
        if left < 320 || self.height < LOGO_SIZE + 2 * MARGIN {
            return;
        }
        for (i, &[r, g, b, a]) in LOGO_RGBA.as_chunks::<4>().0.iter().enumerate() {
            let x = left + (i as i32 % LOGO_SIZE);
            let y = top + (i as i32 / LOGO_SIZE);
            self.blend_pixel(x, y, r, g, b, a);
        }
    }
}

pub fn draw_seal_crest(bs: *mut EfiBootServices) {
    let mut gop_ptr: *mut c_void = ptr::null_mut();
    let st = unsafe {
        ((*bs).locate_protocol)(
            &EFI_GRAPHICS_OUTPUT_PROTOCOL_GUID,
            ptr::null_mut(),
            &mut gop_ptr,
        )
    };
    if st != EFI_SUCCESS || gop_ptr.is_null() {
        return;
    }

    let gop = gop_ptr as *mut EfiGraphicsOutputProtocol;
    let mode = unsafe { (*gop).mode };
    if mode.is_null() {
        return;
    }
    let info = unsafe { (*mode).info };
    if info.is_null() {
        return;
    }

    let fb_base = unsafe { (*mode).frame_buffer_base };
    let pixel_fmt = unsafe { (*info).pixel_format };
    // 0 = RGB, 1 = BGR (8 bits each); bitmask and blt-only modes have no direct framebuffer.
    if fb_base == 0 || (pixel_fmt != 0 && pixel_fmt != 1) {
        return;
    }

    let fb = Framebuffer {
        base: fb_base as *mut u32,
        width: unsafe { (*info).horizontal_resolution as i32 },
        height: unsafe { (*info).vertical_resolution as i32 },
        stride: unsafe { (*info).pixels_per_scan_line as i32 },
        is_bgr: pixel_fmt == 1,
    };
    fb.draw_logo();
}
