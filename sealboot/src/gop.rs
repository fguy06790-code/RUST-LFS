//! UEFI Graphics Output Protocol (GOP) renderer that draws the Seal Linux
//! Arctic hexagonal crystal crest & copper diamond accents directly in the framebuffer.

use core::ffi::c_void;
use core::ptr;

use crate::uefi::{
    EfiBootServices, EfiGraphicsOutputProtocol, EFI_GRAPHICS_OUTPUT_PROTOCOL_GUID, EFI_SUCCESS,
};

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

    fn put_pixel(&self, x: i32, y: i32, color: u32) {
        if x >= 0 && y >= 0 && x < self.width && y < self.height {
            let idx = (y as isize) * (self.stride as isize) + (x as isize);
            unsafe {
                ptr::write_volatile(self.base.offset(idx), color);
            }
        }
    }

    fn fill_diamond(&self, cx: i32, cy: i32, radius: i32, color: u32) {
        for dy in -radius..=radius {
            let span = radius - dy.abs();
            for dx in -span..=span {
                self.put_pixel(cx + dx, cy + dy, color);
            }
        }
    }

    fn fill_circle(&self, cx: i32, cy: i32, r: i32, color: u32) {
        let r2 = r * r;
        for dy in -r..=r {
            for dx in -r..=r {
                if dx * dx + dy * dy <= r2 {
                    self.put_pixel(cx + dx, cy + dy, color);
                }
            }
        }
    }

    /// Draws the Seal Linux hexagonal crystal emblem in the top-right corner of the UEFI display.
    fn draw_seal_badge(&self) {
        let rad = 58;
        let cx = self.width - rad - 44;
        let cy = rad + 36;
        if cx < 100 || cy < 60 {
            return;
        }

        let navy = self.pack_color(0x0F, 0x17, 0x2A);
        let cyan = self.pack_color(0x38, 0xBD, 0xF8);
        let deep_cyan = self.pack_color(0x02, 0x84, 0xC7);
        let white = self.pack_color(0xF8, 0xFA, 0xFC);
        let copper = self.pack_color(0xF9, 0x73, 0x16);

        // Flat-top / pointy-top hexagon test: max(|dx|, |dx|/2 + |dy|*0.866) <= R
        for dy in -rad..=rad {
            for dx in -rad..=rad {
                let ax = dx.abs();
                let ay = dy.abs();
                // Integer approximation: sqrt(3)/2 ~= 866 / 1000
                let d_hex = (ax * 1000).max(ax * 500 + ay * 866);
                if d_hex <= rad * 1000 {
                    if d_hex >= (rad - 7) * 1000 {
                        let col = if dx + dy > 0 { deep_cyan } else { cyan };
                        self.put_pixel(cx + dx, cy + dy, col);
                    } else {
                        self.put_pixel(cx + dx, cy + dy, navy);
                    }
                }
            }
        }

        // Inner circular emblem ring
        let ring_o = 40 * 40;
        let ring_i = 34 * 34;
        for dy in -40..=40 {
            for dx in -40..=40 {
                let d2 = dx * dx + dy * dy;
                if d2 <= ring_o && d2 >= ring_i {
                    self.put_pixel(cx + dx, cy + dy, white);
                }
            }
        }

        // Minimalist curving seal silhouette inside the ring
        self.fill_circle(cx + 8, cy - 12, 9, white);
        self.fill_circle(cx + 4, cy + 4, 13, white);
        self.fill_circle(cx - 10, cy + 12, 11, white);
        self.fill_circle(cx - 16, cy - 2, 7, cyan);
        self.fill_circle(cx + 10, cy - 14, 2, navy);

        // Three Rust-copper crystalline diamond accents (top, bottom, right)
        self.fill_diamond(cx, cy - 38, 7, copper);
        self.fill_diamond(cx, cy + 38, 7, copper);
        self.fill_diamond(cx + 38, cy, 6, copper);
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
    fb.draw_seal_badge();
}
