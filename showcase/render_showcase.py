#!/usr/bin/env python3
"""
Seal Linux — HD Showcase Video Generator (zero pip dependencies)

Renders a smooth 960x540 @ 20 FPS TrueColor Motion-JPEG (.avi) showcase video
compositing:
  - The exact Seal Linux hexagonal crystal logo (`branding/seal-logo.jpg`),
    featured in SealBoot, installer, top menu bar, dock Start Menu,
    Neofetch image output inside Konsole, and closing title card
  - The matching Seal Linux Arctic wallpaper (`branding/seal-wallpaper.jpg`)
  - Official Papirus icon theme SVGs (`showcase/papirus-icons/*.svg` from
    https://github.com/PapirusDevelopmentTeam/papirus-icon-theme) for every app!

Usage:
    python3 showcase/render_showcase.py [output.avi] [--keyframes-dir DIR]
"""

import ctypes
import math
import struct
import sys
import time
from pathlib import Path

W, H = 960, 540
FPS = 20
DURATION_SEC = 24
TOTAL_FRAMES = FPS * DURATION_SEC

libcairo = ctypes.CDLL("libcairo.so.2")
libpango = ctypes.CDLL("libpango-1.0.so.0")
libpc = ctypes.CDLL("libpangocairo-1.0.so.0")
libgdk = ctypes.CDLL("libgdk_pixbuf-2.0.so.0")
libglib = ctypes.CDLL("libglib-2.0.so.0")
libgobj = ctypes.CDLL("libgobject-2.0.so.0")

c_vp = ctypes.c_void_p
c_d = ctypes.c_double
c_i = ctypes.c_int
c_cp = ctypes.c_char_p

libcairo.cairo_image_surface_create.argtypes = [c_i, c_i, c_i]
libcairo.cairo_image_surface_create.restype = c_vp
libcairo.cairo_image_surface_create_for_data.argtypes = [c_vp, c_i, c_i, c_i, c_i]
libcairo.cairo_image_surface_create_for_data.restype = c_vp
libcairo.cairo_image_surface_get_data.argtypes = [c_vp]
libcairo.cairo_image_surface_get_data.restype = c_vp
libcairo.cairo_surface_flush.argtypes = [c_vp]
libcairo.cairo_surface_destroy.argtypes = [c_vp]
libcairo.cairo_surface_write_to_png.argtypes = [c_vp, c_cp]
libcairo.cairo_surface_write_to_png.restype = c_i

libcairo.cairo_create.argtypes = [c_vp]
libcairo.cairo_create.restype = c_vp
libcairo.cairo_destroy.argtypes = [c_vp]
libcairo.cairo_save.argtypes = [c_vp]
libcairo.cairo_restore.argtypes = [c_vp]
libcairo.cairo_set_source_rgb.argtypes = [c_vp, c_d, c_d, c_d]
libcairo.cairo_set_source_rgba.argtypes = [c_vp, c_d, c_d, c_d, c_d]
libcairo.cairo_set_source_surface.argtypes = [c_vp, c_vp, c_d, c_d]
libcairo.cairo_set_source.argtypes = [c_vp, c_vp]
libcairo.cairo_paint.argtypes = [c_vp]
libcairo.cairo_paint_with_alpha.argtypes = [c_vp, c_d]
libcairo.cairo_rectangle.argtypes = [c_vp, c_d, c_d, c_d, c_d]
libcairo.cairo_arc.argtypes = [c_vp, c_d, c_d, c_d, c_d, c_d]
libcairo.cairo_move_to.argtypes = [c_vp, c_d, c_d]
libcairo.cairo_line_to.argtypes = [c_vp, c_d, c_d]
libcairo.cairo_close_path.argtypes = [c_vp]
libcairo.cairo_new_sub_path.argtypes = [c_vp]
libcairo.cairo_new_path.argtypes = [c_vp]
libcairo.cairo_fill.argtypes = [c_vp]
libcairo.cairo_fill_preserve.argtypes = [c_vp]
libcairo.cairo_stroke.argtypes = [c_vp]
libcairo.cairo_clip.argtypes = [c_vp]
libcairo.cairo_set_line_width.argtypes = [c_vp, c_d]
libcairo.cairo_translate.argtypes = [c_vp, c_d, c_d]
libcairo.cairo_scale.argtypes = [c_vp, c_d, c_d]

libcairo.cairo_pattern_create_linear.argtypes = [c_d, c_d, c_d, c_d]
libcairo.cairo_pattern_create_linear.restype = c_vp
libcairo.cairo_pattern_create_radial.argtypes = [c_d, c_d, c_d, c_d, c_d, c_d]
libcairo.cairo_pattern_create_radial.restype = c_vp
libcairo.cairo_pattern_add_color_stop_rgba.argtypes = [c_vp, c_d, c_d, c_d, c_d, c_d]
libcairo.cairo_pattern_destroy.argtypes = [c_vp]

libpc.pango_cairo_create_layout.argtypes = [c_vp]
libpc.pango_cairo_create_layout.restype = c_vp
libpc.pango_cairo_show_layout.argtypes = [c_vp, c_vp]
libpango.pango_layout_set_text.argtypes = [c_vp, c_cp, c_i]
libpango.pango_layout_set_font_description.argtypes = [c_vp, c_vp]
libpango.pango_layout_set_width.argtypes = [c_vp, c_i]
libpango.pango_layout_set_alignment.argtypes = [c_vp, c_i]
libpango.pango_font_description_from_string.argtypes = [c_cp]
libpango.pango_font_description_from_string.restype = c_vp
libpango.pango_font_description_free.argtypes = [c_vp]

libgdk.gdk_pixbuf_new_from_file_at_scale.argtypes = [c_cp, c_i, c_i, c_i, c_vp]
libgdk.gdk_pixbuf_new_from_file_at_scale.restype = c_vp
libgdk.gdk_pixbuf_get_width.argtypes = [c_vp]
libgdk.gdk_pixbuf_get_height.argtypes = [c_vp]
libgdk.gdk_pixbuf_get_n_channels.argtypes = [c_vp]
libgdk.gdk_pixbuf_get_rowstride.argtypes = [c_vp]
libgdk.gdk_pixbuf_get_pixels.argtypes = [c_vp]
libgdk.gdk_pixbuf_get_pixels.restype = c_vp
libgdk.gdk_pixbuf_new_from_data.argtypes = [
    c_cp, c_i, c_i, c_i, c_i, c_i, c_i, c_vp, c_vp
]
libgdk.gdk_pixbuf_new_from_data.restype = c_vp
libgdk.gdk_pixbuf_save_to_bufferv.argtypes = [
    c_vp, ctypes.POINTER(c_vp), ctypes.POINTER(ctypes.c_size_t),
    c_cp, ctypes.POINTER(c_cp), ctypes.POINTER(c_cp), c_vp
]
libgdk.gdk_pixbuf_save_to_bufferv.restype = c_i

libglib.g_free.argtypes = [c_vp]
libgobj.g_object_unref.argtypes = [c_vp]

FONT_CACHE = {}


def get_font(desc: str):
    f = FONT_CACHE.get(desc)
    if f is None:
        f = libpango.pango_font_description_from_string(desc.encode("utf-8"))
        FONT_CACHE[desc] = f
    return f


def load_image_surface(path: Path, target_w: int, target_h: int, preserve_aspect: int = 0):
    """Load JPG/PNG/SVG via GdkPixbuf -> premultiplied Cairo ARGB32 surface."""
    pb = libgdk.gdk_pixbuf_new_from_file_at_scale(
        str(path).encode("utf-8"), target_w, target_h, preserve_aspect, None
    )
    if not pb:
        raise RuntimeError(f"Failed to load image: {path}")
    w = libgdk.gdk_pixbuf_get_width(pb)
    h = libgdk.gdk_pixbuf_get_height(pb)
    ch = libgdk.gdk_pixbuf_get_n_channels(pb)
    rs = libgdk.gdk_pixbuf_get_rowstride(pb)
    ptr = libgdk.gdk_pixbuf_get_pixels(pb)
    raw = ctypes.string_at(ptr, rs * h)
    libgobj.g_object_unref(pb)

    bgra = bytearray(w * h * 4)
    if ch == 3 and rs == w * 3:
        bgra[0::4] = raw[2::3]
        bgra[1::4] = raw[1::3]
        bgra[2::4] = raw[0::3]
        bgra[3::4] = b"\xff" * (w * h)
    else:
        for y in range(h):
            row = raw[y * rs : y * rs + w * ch]
            off = y * w * 4
            for x in range(w):
                r, g, b = row[x * ch], row[x * ch + 1], row[x * ch + 2]
                a = row[x * ch + 3] if ch == 4 else 255
                if a == 255:
                    bgra[off + x * 4 + 0] = b
                    bgra[off + x * 4 + 1] = g
                    bgra[off + x * 4 + 2] = r
                    bgra[off + x * 4 + 3] = 255
                elif a > 0:
                    bgra[off + x * 4 + 0] = (b * a + 127) // 255
                    bgra[off + x * 4 + 1] = (g * a + 127) // 255
                    bgra[off + x * 4 + 2] = (r * a + 127) // 255
                    bgra[off + x * 4 + 3] = a

    buf = (ctypes.c_ubyte * len(bgra)).from_buffer(bgra)
    surf = libcairo.cairo_image_surface_create_for_data(buf, 0, w, h, w * 4)
    return surf, buf, w, h


def draw_icon_surface(cr, icon_entry, x: float, y: float, size: float):
    surf, _buf, iw, ih = icon_entry
    libcairo.cairo_save(cr)
    libcairo.cairo_translate(cr, x, y)
    libcairo.cairo_scale(cr, size / iw, size / ih)
    libcairo.cairo_set_source_surface(cr, surf, 0, 0)
    libcairo.cairo_paint(cr)
    libcairo.cairo_restore(cr)


def clamp01(x: float) -> float:
    return 0.0 if x < 0.0 else (1.0 if x > 1.0 else x)


def ease_out_cubic(t: float) -> float:
    t = clamp01(t)
    return 1.0 - (1.0 - t) ** 3


def ease_in_out(t: float) -> float:
    t = clamp01(t)
    return t * t * (3.0 - 2.0 * t)


def rounded_rect(cr, x, y, w, h, r):
    r = min(r, w * 0.5, h * 0.5)
    libcairo.cairo_new_sub_path(cr)
    libcairo.cairo_arc(cr, x + w - r, y + r, r, -math.pi / 2, 0)
    libcairo.cairo_arc(cr, x + w - r, y + h - r, r, 0, math.pi / 2)
    libcairo.cairo_arc(cr, x + r, y + h - r, r, math.pi / 2, math.pi)
    libcairo.cairo_arc(cr, x + r, y + r, r, math.pi, 1.5 * math.pi)
    libcairo.cairo_close_path(cr)


def fill_rounded(cr, x, y, w, h, r, rgba):
    rounded_rect(cr, x, y, w, h, r)
    libcairo.cairo_set_source_rgba(cr, *rgba)
    libcairo.cairo_fill(cr)


def stroke_rounded(cr, x, y, w, h, r, rgba, lw=1.2):
    rounded_rect(cr, x, y, w, h, r)
    libcairo.cairo_set_source_rgba(cr, *rgba)
    libcairo.cairo_set_line_width(cr, lw)
    libcairo.cairo_stroke(cr)


def draw_text(cr, text: str, x: float, y: float, font: str, rgba, align: int = 0, width: int = -1):
    layout = libpc.pango_cairo_create_layout(cr)
    libpango.pango_layout_set_font_description(layout, get_font(font))
    if width > 0:
        libpango.pango_layout_set_width(layout, int(width * 1024))
    libpango.pango_layout_set_alignment(layout, align)
    raw = text.encode("utf-8")
    libpango.pango_layout_set_text(layout, raw, len(raw))
    libcairo.cairo_set_source_rgba(cr, *rgba)
    libcairo.cairo_move_to(cr, x, y)
    libpc.pango_cairo_show_layout(cr, layout)
    libgobj.g_object_unref(layout)


def draw_seal_logo_square(cr, logo_entry, x: float, y: float, size: float, radius: float = 12.0, glow: float = 0.0):
    """Draw the exact Seal Linux logo image inside a clean rounded frame (used in Neofetch & splash)."""
    surf, _buf, lw, lh = logo_entry
    if glow > 0.01:
        cx, cy = x + size / 2, y + size / 2
        pat = libcairo.cairo_pattern_create_radial(cx, cy, size * 0.25, cx, cy, size * 0.85)
        libcairo.cairo_pattern_add_color_stop_rgba(pat, 0.0, 0.0, 0.90, 1.0, 0.34 * glow)
        libcairo.cairo_pattern_add_color_stop_rgba(pat, 1.0, 0.0, 0.90, 1.0, 0.0)
        libcairo.cairo_set_source(cr, pat)
        libcairo.cairo_arc(cr, cx, cy, size * 0.85, 0, 2 * math.pi)
        libcairo.cairo_fill(cr)
        libcairo.cairo_pattern_destroy(pat)

    libcairo.cairo_save(cr)
    rounded_rect(cr, x, y, size, size, radius)
    libcairo.cairo_clip(cr)
    libcairo.cairo_translate(cr, x, y)
    libcairo.cairo_scale(cr, size / lw, size / lh)
    libcairo.cairo_set_source_surface(cr, surf, 0, 0)
    libcairo.cairo_paint(cr)
    libcairo.cairo_restore(cr)

    stroke_rounded(cr, x, y, size, size, radius, (0.0, 0.90, 1.0, 0.65), 1.4)


def draw_hex_logo(cr, logo_entry, cx: float, cy: float, radius: float, glow: float = 1.0):
    """Draw the exact Seal Linux logo clipped to a glowing Arctic hexagon."""
    surf, _buf, lw, lh = logo_entry
    pat = libcairo.cairo_pattern_create_radial(cx, cy, radius * 0.4, cx, cy, radius * 1.48)
    libcairo.cairo_pattern_add_color_stop_rgba(pat, 0.0, 0.0, 0.90, 1.0, 0.38 * glow)
    libcairo.cairo_pattern_add_color_stop_rgba(pat, 1.0, 0.0, 0.90, 1.0, 0.0)
    libcairo.cairo_set_source(cr, pat)
    libcairo.cairo_arc(cr, cx, cy, radius * 1.48, 0, 2 * math.pi)
    libcairo.cairo_fill(cr)
    libcairo.cairo_pattern_destroy(pat)

    def hex_path(rad):
        libcairo.cairo_new_path(cr)
        for i in range(6):
            ang = math.radians(60 * i - 90)
            px = cx + rad * math.cos(ang)
            py = cy + rad * math.sin(ang)
            if i == 0:
                libcairo.cairo_move_to(cr, px, py)
            else:
                libcairo.cairo_line_to(cr, px, py)
        libcairo.cairo_close_path(cr)

    libcairo.cairo_save(cr)
    hex_path(radius)
    libcairo.cairo_clip(cr)
    # Crop slightly inward (1.36x) so the hexagonal seal crest fills the hex nicely
    scale = (radius * 2.55) / lw
    libcairo.cairo_translate(cr, cx - (lw / 2) * scale, cy - (lh / 2) * scale)
    libcairo.cairo_scale(cr, scale, scale)
    libcairo.cairo_set_source_surface(cr, surf, 0, 0)
    libcairo.cairo_paint(cr)
    libcairo.cairo_restore(cr)

    hex_path(radius)
    libcairo.cairo_set_source_rgba(cr, 0.0, 0.90, 1.0, 0.92)
    libcairo.cairo_set_line_width(cr, 2.0)
    libcairo.cairo_stroke(cr)


def draw_circle_logo(cr, logo_entry, cx: float, cy: float, radius: float):
    surf, _buf, lw, lh = logo_entry
    libcairo.cairo_save(cr)
    libcairo.cairo_arc(cr, cx, cy, radius, 0, 2 * math.pi)
    libcairo.cairo_clip(cr)
    scale = (radius * 2.65) / lw
    libcairo.cairo_translate(cr, cx - (lw / 2) * scale, cy - (lh / 2) * scale)
    libcairo.cairo_scale(cr, scale, scale)
    libcairo.cairo_set_source_surface(cr, surf, 0, 0)
    libcairo.cairo_paint(cr)
    libcairo.cairo_restore(cr)
    libcairo.cairo_arc(cr, cx, cy, radius, 0, 2 * math.pi)
    libcairo.cairo_set_source_rgba(cr, 0.36, 0.90, 0.98, 0.88)
    libcairo.cairo_set_line_width(cr, 1.3)
    libcairo.cairo_stroke(cr)


def draw_cursor(cr, x: float, y: float):
    libcairo.cairo_save(cr)
    libcairo.cairo_translate(cr, x, y)
    libcairo.cairo_new_path(cr)
    libcairo.cairo_move_to(cr, 0, 0)
    libcairo.cairo_line_to(cr, 0, 17)
    libcairo.cairo_line_to(cr, 4.5, 13)
    libcairo.cairo_line_to(cr, 8.2, 20)
    libcairo.cairo_line_to(cr, 10.8, 18.6)
    libcairo.cairo_line_to(cr, 7.2, 11.8)
    libcairo.cairo_line_to(cr, 12.8, 11.8)
    libcairo.cairo_close_path(cr)
    libcairo.cairo_set_source_rgba(cr, 1.0, 1.0, 1.0, 0.96)
    libcairo.cairo_fill_preserve(cr)
    libcairo.cairo_set_source_rgba(cr, 0.04, 0.08, 0.14, 0.95)
    libcairo.cairo_set_line_width(cr, 1.2)
    libcairo.cairo_stroke(cr)
    libcairo.cairo_restore(cr)


def draw_scene_badge(cr, step_num: int, label: str):
    fill_rounded(cr, 14, H - 34, 214, 23, 11.5, (0.04, 0.08, 0.14, 0.84))
    stroke_rounded(cr, 14, H - 34, 214, 23, 11.5, (0.0, 0.90, 1.0, 0.44), 1.0)
    draw_text(cr, f"0{step_num}/06  •  {label}", 24, H - 29.5, "DejaVu Sans Bold 8.5", (0.78, 0.96, 1.0, 0.96))


def draw_desktop_chrome(cr, wp_surf, logo_entry, icons, t_global: float, hover_idx: float = -1.0, active_idx: int = -1, show_widgets: float = 1.0):
    """Seal Linux KDE Plasma Arctic Desktop with real wallpaper, real Seal menu logo, & real Papirus dock icons."""
    libcairo.cairo_set_source_surface(cr, wp_surf, 0, 0)
    libcairo.cairo_paint(cr)

    pat = libcairo.cairo_pattern_create_linear(0, 0, 0, H)
    libcairo.cairo_pattern_add_color_stop_rgba(pat, 0.0, 0.03, 0.06, 0.12, 0.36)
    libcairo.cairo_pattern_add_color_stop_rgba(pat, 0.5, 0.03, 0.06, 0.12, 0.08)
    libcairo.cairo_pattern_add_color_stop_rgba(pat, 1.0, 0.03, 0.06, 0.12, 0.46)
    libcairo.cairo_set_source(cr, pat)
    libcairo.cairo_rectangle(cr, 0, 0, W, H)
    libcairo.cairo_fill(cr)
    libcairo.cairo_pattern_destroy(pat)

    # 1. macOS Top Global Menu Bar (28px frosted glass)
    libcairo.cairo_set_source_rgba(cr, 0.05, 0.09, 0.16, 0.82)
    libcairo.cairo_rectangle(cr, 0, 0, W, 28)
    libcairo.cairo_fill(cr)
    libcairo.cairo_set_source_rgba(cr, 0.36, 0.88, 0.95, 0.26)
    libcairo.cairo_rectangle(cr, 0, 27.2, W, 0.8)
    libcairo.cairo_fill(cr)

    draw_circle_logo(cr, logo_entry, 18, 14, 9.5)
    draw_text(cr, "Seal Linux", 34, 7, "DejaVu Sans Bold 9.5", (0.94, 0.98, 1.0, 0.96))
    draw_text(cr, "File   Edit   View   Tools   Window", 118, 7.5, "DejaVu Sans 9", (0.76, 0.86, 0.94, 0.82))
    draw_text(cr, "Sun Nov 22   13:05", W / 2 - 62, 7.5, "DejaVu Sans Bold 9", (0.92, 0.97, 1.0, 0.94))
    draw_text(cr, "Papirus-Dark  •  zram  •  100%", W - 196, 7.5, "DejaVu Sans 8.5", (0.68, 0.92, 0.98, 0.90))

    # 2. Startup Right-Column Widgets
    if show_widgets > 0.01:
        wx = W - 216 + (1.0 - show_widgets) * 240
        fill_rounded(cr, wx, 44, 198, 76, 14, (0.05, 0.10, 0.18, 0.80))
        stroke_rounded(cr, wx, 44, 198, 76, 14, (0.0, 0.90, 1.0, 0.30), 1.0)
        draw_text(cr, "13:05", wx + 16, 51, "DejaVu Sans Bold 24", (0.94, 0.99, 1.0, 0.98))
        draw_text(cr, "ARCTIC FROST  •  PLASMA 6", wx + 16, 94, "DejaVu Sans Bold 7.5", (0.36, 0.88, 0.95, 0.90))

        fill_rounded(cr, wx, 130, 198, 86, 14, (0.05, 0.10, 0.18, 0.80))
        stroke_rounded(cr, wx, 130, 198, 86, 14, (0.0, 0.90, 1.0, 0.28), 1.0)
        cpu_pct = 1.6 + 0.5 * math.sin(t_global * 2.2)
        draw_text(cr, "CPU  •  i7-12700K", wx + 14, 139, "DejaVu Sans Bold 8.5", (0.76, 0.88, 0.96, 0.85))
        draw_text(cr, f"{cpu_pct:.1f}%", wx + 148, 138, "DejaVu Sans Bold 10", (0.0, 0.92, 1.0, 0.98))
        libcairo.cairo_new_path(cr)
        for i in range(28):
            sx = wx + 14 + i * 6.3
            sy = 202 - (10 + 9 * math.sin(t_global * 3.0 + i * 0.45) + 4 * math.cos(i * 0.9))
            if i == 0:
                libcairo.cairo_move_to(cr, sx, sy)
            else:
                libcairo.cairo_line_to(cr, sx, sy)
        libcairo.cairo_set_source_rgba(cr, 0.0, 0.90, 1.0, 0.92)
        libcairo.cairo_set_line_width(cr, 1.8)
        libcairo.cairo_stroke(cr)

        fill_rounded(cr, wx, 226, 198, 66, 14, (0.05, 0.10, 0.18, 0.80))
        stroke_rounded(cr, wx, 226, 198, 66, 14, (0.0, 0.90, 1.0, 0.28), 1.0)
        draw_text(cr, "MEMORY  •  BALOO OFF", wx + 14, 235, "DejaVu Sans Bold 8", (0.76, 0.88, 0.96, 0.85))
        draw_text(cr, "418 MiB / 15.8 GiB", wx + 14, 252, "DejaVu Sans Bold 10", (0.94, 0.99, 1.0, 0.96))
        fill_rounded(cr, wx + 14, 274, 170, 7, 3.5, (1.0, 1.0, 1.0, 0.12))
        fill_rounded(cr, wx + 14, 274, 24, 7, 3.5, (0.0, 0.90, 1.0, 0.95))

        fill_rounded(cr, wx, 302, 198, 66, 14, (0.05, 0.10, 0.18, 0.80))
        stroke_rounded(cr, wx, 302, 198, 66, 14, (0.0, 0.90, 1.0, 0.28), 1.0)
        draw_text(cr, "NVMe STORAGE  •  zstd", wx + 14, 311, "DejaVu Sans Bold 8", (0.76, 0.88, 0.96, 0.85))
        draw_text(cr, "954 GiB Free", wx + 14, 328, "DejaVu Sans Bold 10", (0.36, 0.96, 0.76, 0.96))
        fill_rounded(cr, wx + 14, 350, 170, 7, 3.5, (1.0, 1.0, 1.0, 0.12))
        fill_rounded(cr, wx + 14, 350, 32, 7, 3.5, (0.28, 0.92, 0.74, 0.95))

    # 3. Floating Centered macOS Bottom Dock with ACTUAL Papirus SVG icons + Seal Menu Logo!
    dock_items = [
        ("Seal Menu", None),
        ("Dolphin", "dolphin"),
        ("Konsole", "konsole"),
        ("Discover", "discover"),
        ("Seal Store", "sealstore"),
        ("Settings", "settings"),
        ("Installer", "installer"),
        ("Trash", "trash"),
    ]
    n = len(dock_items)
    dock_w = n * 50 + 24
    dock_x = (W - dock_w) / 2
    dock_y = H - 64

    fill_rounded(cr, dock_x, dock_y, dock_w, 52, 18, (0.05, 0.10, 0.18, 0.80))
    stroke_rounded(cr, dock_x, dock_y, dock_w, 52, 18, (0.36, 0.88, 0.95, 0.36), 1.1)

    for idx, (lbl, icon_key) in enumerate(dock_items):
        dist = abs(idx - hover_idx) if hover_idx >= 0 else 99.0
        bump = max(0.0, 1.0 - dist * 0.65)
        sz = 38.0 + 14.0 * bump
        ix = dock_x + 12 + idx * 50 + (50 - sz) / 2
        iy = dock_y + (52 - sz) / 2 - 11.0 * bump

        if icon_key is None:
            draw_circle_logo(cr, logo_entry, ix + sz / 2, iy + sz / 2, sz * 0.47)
        else:
            draw_icon_surface(cr, icons[icon_key], ix, iy, sz)

        if idx == active_idx:
            libcairo.cairo_arc(cr, ix + sz / 2, dock_y + 47.5, 2.3, 0, 2 * math.pi)
            libcairo.cairo_set_source_rgba(cr, 0.0, 0.94, 1.0, 0.98)
            libcairo.cairo_fill(cr)

        if bump > 0.55:
            tw = 78
            fill_rounded(cr, ix + sz / 2 - tw / 2, iy - 22, tw, 17, 6, (0.04, 0.08, 0.14, 0.92))
            draw_text(cr, lbl, ix + sz / 2 - tw / 2, iy - 19.5, "DejaVu Sans Bold 7.8", (0.88, 0.98, 1.0, 0.98), align=1, width=tw)


def draw_window(cr, x, y, w, h, title: str, icon_entry=None, accent=(0.0, 0.90, 1.0, 0.45)):
    fill_rounded(cr, x + 4, y + 6, w, h, 12, (0.0, 0.0, 0.0, 0.42))
    fill_rounded(cr, x, y, w, h, 12, (0.06, 0.10, 0.18, 0.94))
    stroke_rounded(cr, x, y, w, h, 12, accent, 1.2)
    libcairo.cairo_set_source_rgba(cr, 0.09, 0.15, 0.25, 0.96)
    rounded_rect(cr, x, y, w, 28, 12)
    libcairo.cairo_fill(cr)
    libcairo.cairo_rectangle(cr, x, y + 16, w, 12)
    libcairo.cairo_fill(cr)
    for i, c in enumerate([(0.98, 0.38, 0.35, 1.0), (0.98, 0.74, 0.22, 1.0), (0.20, 0.82, 0.46, 1.0)]):
        libcairo.cairo_arc(cr, x + 16 + i * 16, y + 14, 5.0, 0, 2 * math.pi)
        libcairo.cairo_set_source_rgba(cr, *c)
        libcairo.cairo_fill(cr)
    tx = x + 64
    if icon_entry is not None:
        draw_icon_surface(cr, icon_entry, x + 62, y + 5, 18)
        tx = x + 86
    draw_text(cr, title, tx, y + 7.5, "DejaVu Sans Bold 9", (0.86, 0.95, 1.0, 0.96))


def render_scene_1_sealboot(cr, logo_entry, t: float):
    pat = libcairo.cairo_pattern_create_linear(0, 0, 0, H)
    libcairo.cairo_pattern_add_color_stop_rgba(pat, 0.0, 0.03, 0.06, 0.12, 1.0)
    libcairo.cairo_pattern_add_color_stop_rgba(pat, 1.0, 0.05, 0.11, 0.20, 1.0)
    libcairo.cairo_set_source(cr, pat)
    libcairo.cairo_rectangle(cr, 0, 0, W, H)
    libcairo.cairo_fill(cr)
    libcairo.cairo_pattern_destroy(pat)

    pulse = 0.8 + 0.2 * math.sin(t * 4.0)
    draw_hex_logo(cr, logo_entry, W / 2, 114, 58, glow=pulse)

    draw_text(cr, "SEAL LINUX  •  SealBoot UEFI 2.10", 0, 190, "DejaVu Sans Bold 18", (0.94, 0.99, 1.0, 0.98), align=1, width=W)
    draw_text(cr, "Custom #![no_std] x86_64 Rust Bootloader  (BOOTX64.EFI)", 0, 220, "DejaVu Sans Mono 9.5", (0.36, 0.88, 0.95, 0.88), align=1, width=W)

    entries = [
        ("Seal Linux 1.0  (KDE Plasma Lite  •  Linux EFI Stub)", "root=LABEL=SEAL_ROOT zram=on quiet splash"),
        ("Seal Linux 1.0  (Minimal Console / Recovery)", "root=LABEL=SEAL_ROOT single"),
        ("Windows Boot Manager  (Dual-Boot Chainload)", "\\EFI\\Microsoft\\Boot\\bootmgfw.efi"),
    ]
    sel = 0 if t < 1.2 or t >= 2.2 else 2

    for i, (title, sub) in enumerate(entries):
        ey = 262 + i * 56
        is_sel = (i == sel)
        bg = (0.0, 0.34, 0.46, 0.55) if is_sel else (0.07, 0.12, 0.21, 0.72)
        bd = (0.0, 0.92, 1.0, 0.95) if is_sel else (0.28, 0.45, 0.62, 0.28)
        fill_rounded(cr, 180, ey, 600, 46, 10, bg)
        stroke_rounded(cr, 180, ey, 600, 46, 10, bd, 1.6 if is_sel else 1.0)
        prefix = "▸  " if is_sel else "    "
        draw_text(cr, prefix + title, 198, ey + 7, "DejaVu Sans Bold 10.5", (0.96, 0.99, 1.0, 0.98))
        draw_text(cr, "     " + sub, 198, ey + 25, "DejaVu Sans Mono 8", (0.64, 0.85, 0.96, 0.82))

    rem = max(0, int(math.ceil(3.4 - t)))
    if sel == 2:
        status = "Dual-Boot Ready: Windows Boot Manager detected on ESP"
    elif t < 3.3:
        status = f"Auto-booting Seal Linux 1.0 in {rem}s..."
    else:
        status = "Loading Linux EFI Stub (/vmlinuz-seal)..."
    draw_text(cr, status, 0, 444, "DejaVu Sans Mono Bold 10", (0.36, 0.96, 0.78, 0.96), align=1, width=W)
    draw_text(cr, "[↑/↓] Select   [Enter] Boot   [R] Reboot   [S] UEFI Firmware", 0, 472, "DejaVu Sans Mono 8.5", (0.58, 0.74, 0.86, 0.75), align=1, width=W)
    draw_scene_badge(cr, 1, "SealBoot Rust UEFI")


def render_scene_2_installer(cr, logo_entry, icons, t: float):
    libcairo.cairo_set_source_rgb(cr, 0.04, 0.07, 0.13)
    libcairo.cairo_paint(cr)

    draw_window(cr, 90, 38, 780, 446, "sealinstall 0.1.0  —  Seal Linux System Installer (Rust)", icons["installer"])
    draw_circle_logo(cr, logo_entry, 134, 98, 22)
    draw_text(cr, "Choose Installation Target Mode", 170, 81, "DejaVu Sans Bold 14", (0.94, 0.99, 1.0, 0.98))
    draw_text(cr, "Zero-dependency Rust installer with Erase-Disk, Partition Dual-Boot & Image modes", 170, 103, "DejaVu Sans 9", (0.62, 0.80, 0.92, 0.85))

    sel_dual = t >= 1.1
    modes = [
        (
            "[1]  Erase Entire Disk  (GPT + 512M EFI + Root)",
            "Wipes target drive (/dev/nvme0n1) for a dedicated Seal Linux installation",
            not sel_dual,
        ),
        (
            "[2]  Install Into Partition / Dual-Boot  (Safe)",
            "Installs into /dev/nvme0n1p5 • Preserves Windows EFI (/dev/nvme0n1p1) • format_efi=false",
            sel_dual,
        ),
    ]
    for i, (title, desc, active) in enumerate(modes):
        my = 138 + i * 74
        bg = (0.0, 0.34, 0.44, 0.45) if active else (0.08, 0.13, 0.22, 0.80)
        bd = (0.0, 0.92, 1.0, 0.95) if active else (0.30, 0.44, 0.58, 0.30)
        fill_rounded(cr, 120, my, 720, 62, 10, bg)
        stroke_rounded(cr, 120, my, 720, 62, 10, bd, 1.6 if active else 1.0)
        draw_text(cr, ("●  " if active else "○  ") + title, 138, my + 11, "DejaVu Sans Bold 10.5", (0.95, 0.99, 1.0, 0.98))
        draw_text(cr, "     " + desc, 138, my + 33, "DejaVu Sans Mono 8.2", (0.58, 0.92, 0.84, 0.92) if active else (0.64, 0.78, 0.88, 0.76))

    specs = [
        ("Bootloader", "sealboot (UEFI)"),
        ("Icon Theme", "Papirus-Dark ✓"),
        ("Swap", "zram (Compressed)"),
        ("Desktop", "Plasma 6 Arctic"),
    ]
    for i, (k, v) in enumerate(specs):
        sx = 120 + i * 183
        fill_rounded(cr, sx, 298, 171, 56, 8, (0.08, 0.14, 0.24, 0.85))
        stroke_rounded(cr, sx, 298, 171, 56, 8, (0.36, 0.88, 0.95, 0.25), 1.0)
        draw_text(cr, k, sx + 12, 307, "DejaVu Sans 8", (0.60, 0.78, 0.90, 0.85))
        draw_text(cr, v, sx + 12, 326, "DejaVu Sans Bold 9.5", (0.36, 0.96, 0.80, 0.98))

    prog = ease_in_out((t - 1.5) / 2.2)
    fill_rounded(cr, 120, 376, 720, 82, 10, (0.04, 0.08, 0.15, 0.92))
    stroke_rounded(cr, 120, 376, 720, 82, 10, (0.0, 0.90, 1.0, 0.30), 1.0)
    stage = (
        "Ready to install (preserving Windows Boot Manager)..."
        if prog < 0.05
        else (
            "Formatting /dev/nvme0n1p5 (ext4) & syncing Seal base..."
            if prog < 0.55
            else (
                "Installing SealBoot EFI + Papirus-Dark + Arctic Plasma Rice..."
                if prog < 0.96
                else "Installation complete! Ready to boot Seal Linux 1.0 ✓"
            )
        )
    )
    draw_text(cr, stage, 138, 388, "DejaVu Sans Mono 9", (0.86, 0.96, 1.0, 0.95))
    fill_rounded(cr, 138, 418, 684, 14, 7, (1.0, 1.0, 1.0, 0.10))
    fill_rounded(cr, 138, 418, max(14, 684 * prog), 14, 7, (0.0, 0.90, 1.0, 0.95))
    draw_text(cr, f"{int(prog * 100)}%", 790, 438, "DejaVu Sans Mono Bold 9", (0.36, 0.96, 0.80, 0.96))

    draw_scene_badge(cr, 2, "sealinstall Dual-Boot")


def render_scene_3_desktop(cr, wp_surf, logo_entry, icons, t: float, t_global: float):
    w_slide = ease_out_cubic(t / 1.1)
    sweep = ease_in_out((t - 0.8) / 2.6)
    hover_idx = -1.0 if t < 0.8 else (0.5 + sweep * 5.6)
    draw_desktop_chrome(cr, wp_surf, logo_entry, icons, t_global, hover_idx=hover_idx, show_widgets=w_slide)

    alpha = ease_out_cubic(t / 0.9)
    fill_rounded(cr, 38, 52, 438, 114, 16, (0.05, 0.10, 0.18, 0.78 * alpha))
    stroke_rounded(cr, 38, 52, 438, 114, 16, (0.0, 0.90, 1.0, 0.38 * alpha), 1.1)
    draw_seal_logo_square(cr, logo_entry, 54, 67, 84, radius=14, glow=0.45 * alpha)
    draw_text(cr, "Welcome to Seal Linux 1.0", 154, 72, "DejaVu Sans Bold 13.5", (0.95, 0.99, 1.0, alpha))
    draw_text(cr, "KDE Plasma 6  •  Papirus-Dark Icons", 154, 98, "DejaVu Sans 9.5", (0.36, 0.88, 0.95, alpha))
    draw_text(cr, "macOS Global Bar + Floating Dock + Widgets", 154, 121, "DejaVu Sans 8.5", (0.76, 0.88, 0.96, 0.92 * alpha))

    if t >= 0.7:
        cx = 282 + sweep * 318
        cy = H - 36 - 10 * math.sin(sweep * math.pi)
        draw_cursor(cr, cx, cy)

    draw_scene_badge(cr, 3, "Arctic Desktop")


def render_scene_4_neofetch(cr, wp_surf, logo_entry, icons, t: float, t_global: float):
    """Scene 4 (12-16s): Konsole showing Neofetch with the ACTUAL Seal Linux logo IMAGE!"""
    draw_desktop_chrome(cr, wp_surf, logo_entry, icons, t_global, hover_idx=-1.0, active_idx=2, show_widgets=1.0)

    pop = ease_out_cubic(t / 0.45)
    wx, wy, ww, wh = 40, 44 + (1.0 - pop) * 28, 682, 414
    draw_window(cr, wx, wy, ww, wh, "mrseal@seal-linux:~  —  Konsole", icons["konsole"])

    cmd = "neofetch"
    typed = cmd[: int(clamp01(t / 0.65) * len(cmd))]
    draw_text(cr, f"mrseal@seal-linux:~$ {typed}" + ("█" if t < 0.8 else ""), wx + 18, wy + 40, "DejaVu Sans Mono Bold 10", (0.36, 0.96, 0.80, 0.98))

    if t >= 0.85:
        # ACTUAL SEAL LINUX LOGO IMAGE displayed inside Konsole Neofetch (Sixel / Chafa)!
        img_a = ease_out_cubic((t - 0.85) / 0.35)
        draw_seal_logo_square(cr, logo_entry, wx + 22, wy + 68, 178, radius=14, glow=0.5 * img_a)

        info = [
            ("mrseal@seal-linux", "", True),
            ("OS:", "Seal Linux 1.0 (LFS + Rust)", False),
            ("Kernel:", "Linux 6.12.x-seal x86_64", False),
            ("Packages:", "7 Rust crates (seal pkg)", False),
            ("DE / WM:", "KDE Plasma 6 / KWin (Arctic)", False),
            ("Icons:", "Papirus-Dark [Papirus]", False),
            ("CPU:", "Intel i7-12700K (20) @ 5.0GHz", False),
            ("Memory:", "418 MiB / 15.8 GiB (zram)", False),
            ("Win32:", "peloader + LiberNT DLLs", False),
        ]
        for idx, (k, v, hdr) in enumerate(info):
            iy = wy + 68 + idx * 18.5
            if hdr:
                draw_text(cr, k, wx + 224, iy, "DejaVu Sans Mono Bold 10", (0.36, 0.96, 0.82, 0.98))
            else:
                draw_text(cr, k, wx + 224, iy, "DejaVu Sans Mono Bold 9", (0.0, 0.90, 1.0, 0.95))
                draw_text(cr, v, wx + 306, iy, "DejaVu Sans Mono 9", (0.90, 0.96, 1.0, 0.95))

        palette = [(0.06, 0.11, 0.20), (0.0, 0.90, 1.0), (0.36, 0.96, 0.80), (0.20, 0.56, 0.98), (0.94, 0.52, 0.18), (0.94, 0.98, 1.0)]
        for i, (r, g, b) in enumerate(palette):
            fill_rounded(cr, wx + 224 + i * 26, wy + 238, 20, 11, 3, (r, g, b, 1.0))

    if t >= 1.9:
        draw_text(cr, "mrseal@seal-linux:~$ seal list", wx + 18, wy + 264, "DejaVu Sans Mono Bold 9.5", (0.36, 0.96, 0.80, 0.98))
        pkgs = [
            "seal          0.1.0   Zero-dep LFS package manager (.seal.tar.xz)",
            "sealinstall   0.1.0   Erase-disk & dual-boot partition installer",
            "sealboot      0.1.0   #![no_std] Rust UEFI 2.10 bootloader",
            "sealflash     0.1.0   Bootable USB creator (Linux + Windows .exe)",
            "seal-store    0.1.0   Flathub + seal + winget-pkgs + LiberNT CLI",
            "peloader      0.1.0   x86_64 Windows PE32+ & DLL loader",
        ]
        nshow = int(clamp01((t - 2.1) / 1.1) * len(pkgs))
        for i in range(nshow):
            draw_text(cr, "  ✓ " + pkgs[i], wx + 18, wy + 286 + i * 18, "DejaVu Sans Mono 8.3", (0.82, 0.93, 0.99, 0.94))

    draw_scene_badge(cr, 4, "Neofetch Logo & seal")


def render_scene_5_stores(cr, wp_surf, logo_entry, icons, t: float, t_global: float):
    """Scene 5 (16-20s): KDE Discover (real Papirus icons for Firefox/Blender/VSCode/VLC) & seal-store."""
    draw_desktop_chrome(cr, wp_surf, logo_entry, icons, t_global, hover_idx=-1.0, active_idx=3, show_widgets=0.0)

    draw_window(cr, 28, 44, 444, 412, "Discover  —  Linux Software Manager (Flathub)", icons["discover"])
    fill_rounded(cr, 46, 86, 408, 30, 8, (0.09, 0.16, 0.28, 0.92))
    libcairo.cairo_arc(cr, 62, 100, 4.8, 0, 2 * math.pi)
    libcairo.cairo_set_source_rgba(cr, 0.36, 0.88, 0.95, 0.90)
    libcairo.cairo_set_line_width(cr, 1.5)
    libcairo.cairo_stroke(cr)
    libcairo.cairo_move_to(cr, 65.5, 103.5)
    libcairo.cairo_line_to(cr, 69.5, 107.5)
    libcairo.cairo_stroke(cr)
    draw_text(cr, "Search Flathub & Seal Linux apps...", 78, 94, "DejaVu Sans 9", (0.64, 0.80, 0.92, 0.88))

    apps = [
        ("Mozilla Firefox", "Fast Web Browser  •  Flathub", "firefox", t > 1.3),
        ("Blender 4.x", "3D Modeling & Animation  •  Flathub", "blender", t > 2.2),
        ("Visual Studio Code", "Code Editor  •  Flathub", "vscode", True),
        ("VLC Media Player", "Universal Video Player  •  Flathub", "vlc", True),
    ]
    for i, (name, desc, icon_key, installed) in enumerate(apps):
        ay = 132 + i * 74
        fill_rounded(cr, 46, ay, 408, 62, 10, (0.08, 0.14, 0.24, 0.90))
        stroke_rounded(cr, 46, ay, 408, 62, 10, (0.36, 0.88, 0.95, 0.22), 1.0)
        draw_icon_surface(cr, icons[icon_key], 56, ay + 10, 42)
        draw_text(cr, name, 110, ay + 13, "DejaVu Sans Bold 10", (0.94, 0.99, 1.0, 0.98))
        draw_text(cr, desc, 110, ay + 34, "DejaVu Sans 8.2", (0.64, 0.80, 0.92, 0.85))
        btn_bg = (0.14, 0.72, 0.52, 0.92) if installed else (0.0, 0.62, 0.84, 0.95)
        fill_rounded(cr, 356, ay + 18, 86, 26, 7, btn_bg)
        draw_text(cr, "Installed ✓" if installed else "Install", 356, ay + 24, "DejaVu Sans Bold 8.5", (1.0, 1.0, 1.0, 0.98), align=1, width=86)

    draw_window(cr, 488, 44, 444, 412, "seal-store  —  winget-pkgs & LiberNT", icons["sealstore"])
    lines = [
        ("$ seal-store search notepad --source winget", (0.36, 0.96, 0.80, 0.98)),
        ("Querying github.com/microsoft/winget-pkgs ...", (0.68, 0.84, 0.94, 0.88)),
        ("  [winget] Notepad++.Notepad++   v8.7.x", (0.94, 0.99, 1.0, 0.96)),
        ("  [winget] 7zip.7zip             v24.09", (0.94, 0.99, 1.0, 0.96)),
        ("  [winget] VideoLAN.VLC          v3.0.21", (0.94, 0.99, 1.0, 0.96)),
        ("", (1, 1, 1, 0)),
        ("$ seal-store install-libernt", (0.36, 0.96, 0.80, 0.98)),
        ("Fetching github.com/LiberNT/LiberNT (GPL-3.0)", (0.0, 0.90, 1.0, 0.95)),
        ("Extracting amd64 PE32+ Win32 DLLs...", (0.86, 0.94, 1.0, 0.92)),
        ("  ✓ /usr/lib/peloader/sys32/shell32.dll", (0.36, 0.96, 0.78, 0.95)),
        ("  ✓ /usr/lib/peloader/sys32/comctl32.dll", (0.36, 0.96, 0.78, 0.95)),
        ("  ✓ /usr/lib/peloader/sys32/shlwapi.dll", (0.36, 0.96, 0.78, 0.95)),
        ("  ✓ /usr/lib/peloader/sys32/version.dll", (0.36, 0.96, 0.78, 0.95)),
        ("  ✓ /usr/lib/peloader/sys32/COPYING (GPL-3.0)", (0.68, 0.84, 0.94, 0.88)),
        ("Ready! Run .exe natively via `peloader`.", (0.0, 0.92, 1.0, 0.98)),
    ]
    nlines = int(clamp01(t / 3.0) * len(lines))
    for i in range(nlines):
        txt, col = lines[i]
        if txt:
            draw_text(cr, txt, 504, 86 + i * 23, "DejaVu Sans Mono 8.6", col)

    draw_scene_badge(cr, 5, "Discover & seal-store")


def render_scene_6_win32_outro(cr, wp_surf, logo_entry, icons, t: float, t_global: float):
    draw_desktop_chrome(cr, wp_surf, logo_entry, icons, t_global, hover_idx=-1.0, active_idx=2, show_widgets=1.0)

    draw_window(cr, 38, 48, 520, 340, "peloader  —  Native x86_64 Windows PE32+ Loader", icons["konsole"])
    logs = [
        ("$ peloader --trace --dll-dir sys32 hello_dll.exe", (0.36, 0.96, 0.80, 0.98)),
        ("[peloader] mapped 16384B PE32+ at 0x0000000140000000", (0.76, 0.90, 0.98, 0.92)),
        ("[peloader] loading external DLL 'seal_helper.dll'", (0.0, 0.90, 1.0, 0.96)),
        ("[peloader] calling DllMain (DLL_PROCESS_ATTACH) -> OK", (0.36, 0.96, 0.78, 0.96)),
        ("[peloader] IAT resolved: kernel32, ntdll, seal_helper", (0.76, 0.90, 0.98, 0.92)),
        ("Hello from Seal Linux PE32+ DLL (SealGreet OK)!", (1.0, 0.96, 0.62, 0.98)),
        ("", (1, 1, 1, 0)),
        ("$ peloader tests/hello_msgbox.exe", (0.36, 0.96, 0.80, 0.98)),
        ("[peloader] loaded X11 plugin libpeloader_gui.so", (0.0, 0.90, 1.0, 0.96)),
    ]
    for i, (txt, col) in enumerate(logs):
        if txt:
            draw_text(cr, txt, 54, 88 + i * 24, "DejaVu Sans Mono 8.5", col)

    if t > 0.35:
        s = ease_out_cubic((t - 0.35) / 0.45)
        bx, by = 340, 206 + (1.0 - s) * 24
        fill_rounded(cr, bx + 5, by + 7, 386, 170, 8, (0.0, 0.0, 0.0, 0.45))
        fill_rounded(cr, bx, by, 386, 170, 8, (0.94, 0.95, 0.97, 0.98))
        stroke_rounded(cr, bx, by, 386, 170, 8, (0.0, 0.65, 0.88, 0.95), 1.6)
        fill_rounded(cr, bx, by, 386, 30, 8, (0.07, 0.22, 0.38, 1.0))
        libcairo.cairo_rectangle(cr, bx, by + 18, 386, 12)
        libcairo.cairo_fill(cr)
        draw_icon_surface(cr, icons["win_app"], bx + 8, by + 6, 18)
        draw_text(cr, "hello_msgbox.exe  —  Win32 MessageBoxA (X11)", bx + 32, by + 8, "DejaVu Sans Bold 8.8", (1.0, 1.0, 1.0, 0.98))
        draw_icon_surface(cr, icons["sealstore"], bx + 18, by + 48, 44)
        draw_text(cr, "Running Windows x64 PE32+ natively", bx + 74, by + 50, "DejaVu Sans Bold 9.8", (0.10, 0.14, 0.20, 0.98))
        draw_text(cr, "on Seal Linux via peloader + LiberNT!", bx + 74, by + 72, "DejaVu Sans 9.2", (0.18, 0.24, 0.32, 0.95))
        fill_rounded(cr, bx + 149, by + 120, 88, 30, 6, (0.0, 0.56, 0.80, 1.0))
        draw_text(cr, "OK", bx + 149, by + 128, "DejaVu Sans Bold 9.5", (1.0, 1.0, 1.0, 0.98), align=1, width=88)

    if t > 2.3:
        oa = ease_in_out((t - 2.3) / 0.55)
        libcairo.cairo_set_source_rgba(cr, 0.03, 0.06, 0.12, oa)
        libcairo.cairo_rectangle(cr, 0, 0, W, H)
        libcairo.cairo_fill(cr)
        draw_seal_logo_square(cr, logo_entry, W / 2 - 74, 86, 148, radius=24, glow=0.8 * oa)
        draw_text(cr, "SEAL LINUX 1.0", 0, 256, "DejaVu Sans Bold 26", (0.95, 0.99, 1.0, oa), align=1, width=W)
        draw_text(cr, "LFS  •  7 Zero-Dep Rust Crates  •  Papirus-Dark  •  KDE Plasma Arctic Rice", 0, 304, "DejaVu Sans 11", (0.36, 0.90, 0.96, oa), align=1, width=W)
        draw_text(cr, "~950 MB–1.35 GB Live ISO  •  Dual-Boot Safe  •  github.com/fguy06790-code/RUST-LFS", 0, 336, "DejaVu Sans Mono 9.5", (0.72, 0.86, 0.96, 0.9 * oa), align=1, width=W)

    draw_scene_badge(cr, 6, "Native Win32 .exe")


def surface_to_jpeg(surf, quality: int = 80) -> bytes:
    libcairo.cairo_surface_flush(surf)
    ptr = libcairo.cairo_image_surface_get_data(surf)
    raw_bgra = ctypes.string_at(ptr, W * H * 4)
    rgb = bytearray(W * H * 3)
    rgb[0::3] = raw_bgra[2::4]
    rgb[1::3] = raw_bgra[1::4]
    rgb[2::3] = raw_bgra[0::4]
    raw_rgb = bytes(rgb)

    pb = libgdk.gdk_pixbuf_new_from_data(raw_rgb, 0, 0, 8, W, H, W * 3, None, None)
    buf = ctypes.c_void_p()
    sz = ctypes.c_size_t()
    keys = (ctypes.c_char_p * 2)(b"quality", None)
    vals = (ctypes.c_char_p * 2)(str(quality).encode("ascii"), None)
    ok = libgdk.gdk_pixbuf_save_to_bufferv(pb, ctypes.byref(buf), ctypes.byref(sz), b"jpeg", keys, vals, None)
    if not ok:
        libgobj.g_object_unref(pb)
        raise RuntimeError("GdkPixbuf JPEG encode failed")
    jpg = ctypes.string_at(buf.value, sz.value)
    libglib.g_free(buf)
    libgobj.g_object_unref(pb)
    return jpg


def write_mjpeg_avi(output_path: Path, frames: list[bytes], width: int, height: int, fps: int):
    n_frames = len(frames)
    usec_per_frame = int(round(1_000_000 / fps))
    max_frame_size = max(len(f) for f in frames)
    avg_bps = int(sum(len(f) for f in frames) / max(1, n_frames / fps))

    avih = struct.pack(
        "<14I", usec_per_frame, avg_bps, 0, 0x10, n_frames, 0, 1,
        max_frame_size, width, height, 0, 0, 0, 0,
    )
    avih_chunk = b"avih" + struct.pack("<I", len(avih)) + avih

    strh = struct.pack(
        "<4s4sIHHIIIIIIII4h",
        b"vids", b"MJPG", 0, 0, 0, 0, 1, fps, 0, n_frames,
        max_frame_size, 0xFFFFFFFF, 0, 0, 0, width, height,
    )
    strh_chunk = b"strh" + struct.pack("<I", len(strh)) + strh

    strf = struct.pack(
        "<IiiHH4sIiiII", 40, width, height, 1, 24, b"MJPG", width * height * 3, 0, 0, 0, 0
    )
    strf_chunk = b"strf" + struct.pack("<I", len(strf)) + strf

    strl_body = b"strl" + strh_chunk + strf_chunk
    strl_list = b"LIST" + struct.pack("<I", len(strl_body)) + strl_body

    hdrl_body = b"hdrl" + avih_chunk + strl_list
    hdrl_list = b"LIST" + struct.pack("<I", len(hdrl_body)) + hdrl_body

    movi_parts = [b"movi"]
    idx1_entries = []
    offset = 4
    for jpg in frames:
        sz = len(jpg)
        pad = b"\x00" if (sz & 1) else b""
        movi_parts.append(b"00dc" + struct.pack("<I", sz) + jpg + pad)
        idx1_entries.append(struct.pack("<4sIII", b"00dc", 0x10, offset, sz))
        offset += 8 + sz + len(pad)

    movi_body = b"".join(movi_parts)
    movi_list = b"LIST" + struct.pack("<I", len(movi_body)) + movi_body

    idx1_body = b"".join(idx1_entries)
    idx1_chunk = b"idx1" + struct.pack("<I", len(idx1_body)) + idx1_body

    riff_body = b"AVI " + hdrl_list + movi_list + idx1_chunk
    riff = b"RIFF" + struct.pack("<I", len(riff_body)) + riff_body

    output_path.parent.mkdir(parents=True, exist_ok=True)
    output_path.write_bytes(riff)


def main():
    repo_root = Path(__file__).resolve().parent.parent
    out_path = Path(sys.argv[1]) if len(sys.argv) > 1 else repo_root / "showcase" / "seal-linux-showcase.avi"
    keyframes_dir = None
    if "--keyframes-dir" in sys.argv:
        idx = sys.argv.index("--keyframes-dir")
        if idx + 1 < len(sys.argv):
            keyframes_dir = Path(sys.argv[idx + 1])
            keyframes_dir.mkdir(parents=True, exist_ok=True)

    wp_surf, _wp_buf, _, _ = load_image_surface(repo_root / "branding" / "seal-wallpaper.jpg", W, H, 0)
    logo_entry = load_image_surface(repo_root / "branding" / "seal-logo.jpg", 256, 256, 1)

    icon_dir = repo_root / "showcase" / "papirus-icons"
    icon_names = [
        "dolphin", "konsole", "discover", "sealstore", "settings", "installer",
        "trash", "firefox", "blender", "vscode", "vlc", "win_app",
    ]
    icons = {}
    for name in icon_names:
        icons[name] = load_image_surface(icon_dir / f"{name}.svg", 64, 64, 1)

    surf = libcairo.cairo_image_surface_create(0, W, H)
    cr = libcairo.cairo_create(surf)

    t0 = time.time()
    jpeg_frames: list[bytes] = []
    keyframe_indices = {
        35: "kf_01_sealboot.png",
        130: "kf_02_installer.png",
        215: "kf_03_desktop.png",
        290: "kf_04_neofetch.png",
        375: "kf_05_stores.png",
        430: "kf_06_win32.png",
        472: "kf_07_outro.png",
    }

    for f in range(TOTAL_FRAMES):
        t_global = f / FPS
        scene = int(t_global // 4.0)
        t_local = t_global - scene * 4.0

        if scene == 0:
            render_scene_1_sealboot(cr, logo_entry, t_local)
        elif scene == 1:
            render_scene_2_installer(cr, logo_entry, icons, t_local)
        elif scene == 2:
            render_scene_3_desktop(cr, wp_surf, logo_entry, icons, t_local, t_global)
        elif scene == 3:
            render_scene_4_neofetch(cr, wp_surf, logo_entry, icons, t_local, t_global)
        elif scene == 4:
            render_scene_5_stores(cr, wp_surf, logo_entry, icons, t_local, t_global)
        else:
            render_scene_6_win32_outro(cr, wp_surf, logo_entry, icons, t_local, t_global)

        if t_local < 0.25 and scene > 0:
            alpha = 1.0 - (t_local / 0.25)
            libcairo.cairo_set_source_rgba(cr, 0.03, 0.06, 0.12, alpha)
            libcairo.cairo_rectangle(cr, 0, 0, W, H)
            libcairo.cairo_fill(cr)
        elif t_local > 3.75 and scene < 5:
            alpha = (t_local - 3.75) / 0.25
            libcairo.cairo_set_source_rgba(cr, 0.03, 0.06, 0.12, alpha)
            libcairo.cairo_rectangle(cr, 0, 0, W, H)
            libcairo.cairo_fill(cr)

        libcairo.cairo_set_source_rgba(cr, 0.0, 0.90, 1.0, 0.72)
        libcairo.cairo_rectangle(cr, 0, H - 2.5, W * ((f + 1) / TOTAL_FRAMES), 2.5)
        libcairo.cairo_fill(cr)

        if keyframes_dir and f in keyframe_indices:
            kf_path = keyframes_dir / keyframe_indices[f]
            libcairo.cairo_surface_write_to_png(surf, str(kf_path).encode("utf-8"))

        jpeg_frames.append(surface_to_jpeg(surf, quality=80))

    write_mjpeg_avi(out_path, jpeg_frames, W, H, FPS)
    libcairo.cairo_destroy(cr)
    libcairo.cairo_surface_destroy(surf)
    libcairo.cairo_surface_destroy(wp_surf)
    libcairo.cairo_surface_destroy(logo_entry[0])
    for entry in icons.values():
        libcairo.cairo_surface_destroy(entry[0])
    for fd in FONT_CACHE.values():
        libpango.pango_font_description_free(fd)

    elapsed = time.time() - t0
    size_mb = out_path.stat().st_size / (1024 * 1024)
    print(f"Rendered {TOTAL_FRAMES} frames ({DURATION_SEC}s @ {FPS}fps, {W}x{H}) -> {out_path} ({size_mb:.2f} MiB) in {elapsed:.1f}s")


if __name__ == "__main__":
    main()
