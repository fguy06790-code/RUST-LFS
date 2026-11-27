//! X11 graphical Win32 (`user32.dll` / `gdi32.dll`) backend plugin for `peloader`.
//!
//! Built as a separate BLFS graphical package (`libpeloader_gui.so`) so the base LFS
//! `peloader` package remains free of X11 dependencies.

mod x11;

use std::collections::{HashMap, VecDeque};
use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int, c_uint, c_ulong, c_void};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

static TRACE: AtomicBool = AtomicBool::new(false);
static GUI_STATE: OnceLock<Mutex<GuiState>> = OnceLock::new();

// Win32 message constants
const WM_CREATE: u32 = 0x0001;
const WM_DESTROY: u32 = 0x0002;
const WM_SIZE: u32 = 0x0005;
const WM_PAINT: u32 = 0x000F;
const WM_CLOSE: u32 = 0x0010;
const WM_QUIT: u32 = 0x0012;
const WM_KEYDOWN: u32 = 0x0100;
const WM_LBUTTONDOWN: u32 = 0x0201;

const SW_HIDE: i32 = 0;
const CW_USEDEFAULT: i32 = i32::MIN;
const IDOK: i32 = 1;

// Stock GDI objects
const WHITE_BRUSH: usize = 0;
const LTGRAY_BRUSH: usize = 1;
const GRAY_BRUSH: usize = 2;
const DKGRAY_BRUSH: usize = 3;
const BLACK_BRUSH: usize = 4;
const STOCK_BASE: usize = 0x8000_0000;

pub type WndProc = extern "win64" fn(hwnd: usize, msg: u32, wparam: usize, lparam: isize) -> isize;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Msg {
    pub hwnd: usize,
    pub message: u32,
    pub wparam: usize,
    pub lparam: isize,
    pub time: u32,
    pub pt: Point,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct PaintStruct {
    pub hdc: usize,
    pub f_erase: i32,
    pub rc_paint: Rect,
    pub f_restore: i32,
    pub f_inc_update: i32,
    pub rgb_reserved: [u8; 32],
}

#[repr(C)]
pub struct WndClassExA {
    pub cb_size: u32,
    pub style: u32,
    pub lpfn_wnd_proc: usize,
    pub cb_cls_extra: i32,
    pub cb_wnd_extra: i32,
    pub h_instance: usize,
    pub h_icon: usize,
    pub h_cursor: usize,
    pub hbr_background: usize,
    pub lpsz_menu_name: *const c_char,
    pub lpsz_class_name: *const c_char,
    pub h_icon_sm: usize,
}

#[repr(C)]
pub struct WndClassA {
    pub style: u32,
    pub lpfn_wnd_proc: usize,
    pub cb_cls_extra: i32,
    pub cb_wnd_extra: i32,
    pub h_instance: usize,
    pub h_icon: usize,
    pub h_cursor: usize,
    pub hbr_background: usize,
    pub lpsz_menu_name: *const c_char,
    pub lpsz_class_name: *const c_char,
}

#[derive(Clone)]
struct WindowClass {
    wnd_proc: usize,
    bg_brush: usize,
}

#[derive(Clone)]
struct WindowInfo {
    xwin: x11::Window,
    wnd_proc: usize,
    bg_color: c_ulong,
    width: i32,
    height: i32,
}

#[derive(Clone)]
struct DeviceContext {
    xwin: x11::Window,
    gc: usize,
    text_color: c_ulong,
    bk_color: c_ulong,
    bk_mode: i32,
    pen_x: i32,
    pen_y: i32,
}

struct GuiState {
    display: usize,
    screen: c_int,
    wm_delete_window: x11::Atom,
    next_hwnd: usize,
    next_gdi: usize,
    next_hdc: usize,
    classes: HashMap<String, WindowClass>,
    windows: HashMap<usize, WindowInfo>,
    xwin_to_hwnd: HashMap<x11::Window, usize>,
    brushes: HashMap<usize, c_ulong>,
    dcs: HashMap<usize, DeviceContext>,
    queue: VecDeque<Msg>,
}

impl GuiState {
    fn new() -> Self {
        Self {
            display: 0,
            screen: 0,
            wm_delete_window: 0,
            next_hwnd: 0x1000,
            next_gdi: 0x2000,
            next_hdc: 0x3000,
            classes: HashMap::new(),
            windows: HashMap::new(),
            xwin_to_hwnd: HashMap::new(),
            brushes: HashMap::new(),
            dcs: HashMap::new(),
            queue: VecDeque::new(),
        }
    }

    fn ensure_display(&mut self) -> Result<*mut x11::Display, &'static str> {
        if self.display != 0 {
            return Ok(self.display as *mut x11::Display);
        }
        unsafe {
            let dpy = x11::XOpenDisplay(core::ptr::null());
            if dpy.is_null() {
                return Err("failed to open X11 display (is $DISPLAY set?)");
            }
            let screen = x11::XDefaultScreen(dpy);
            let atom_name = CString::new("WM_DELETE_WINDOW").unwrap();
            let wm_del = x11::XInternAtom(dpy, atom_name.as_ptr(), 0);
            self.display = dpy as usize;
            self.screen = screen;
            self.wm_delete_window = wm_del;
            Ok(dpy)
        }
    }

    fn resolve_brush_color(&self, hbrush: usize) -> c_ulong {
        if let Some(&color) = self.brushes.get(&hbrush) {
            return color;
        }
        if hbrush >= STOCK_BASE {
            return match hbrush - STOCK_BASE {
                WHITE_BRUSH => 0x00FF_FFFF,
                LTGRAY_BRUSH => 0x00C0_C0C0,
                GRAY_BRUSH => 0x0080_8080,
                DKGRAY_BRUSH => 0x0040_4040,
                BLACK_BRUSH => 0x0000_0000,
                _ => 0x00FF_FFFF,
            };
        }
        // Standard Win32 (HBRUSH)(COLOR_* + 1) values
        match hbrush {
            6 => 0x00FF_FFFF,  // COLOR_WINDOW + 1
            16 => 0x00F0_F0F0, // COLOR_BTNFACE + 1
            _ => 0x00FF_FFFF,
        }
    }
}

fn state() -> &'static Mutex<GuiState> {
    GUI_STATE.get_or_init(|| Mutex::new(GuiState::new()))
}

fn trace_enabled() -> bool {
    TRACE.load(Ordering::Relaxed)
}

fn colorref_to_x11(colorref: u32) -> c_ulong {
    let r = (colorref & 0xFF) as c_ulong;
    let g = ((colorref >> 8) & 0xFF) as c_ulong;
    let b = ((colorref >> 16) & 0xFF) as c_ulong;
    (r << 16) | (g << 8) | b
}

unsafe fn read_cstr(ptr: *const c_char) -> String {
    if ptr.is_null() {
        return String::new();
    }
    CStr::from_ptr(ptr).to_string_lossy().into_owned()
}

fn call_wnd_proc(proc_addr: usize, hwnd: usize, msg: u32, wparam: usize, lparam: isize) -> isize {
    if proc_addr == 0 {
        return u32_def_window_proc_a(hwnd, msg, wparam, lparam);
    }
    let f: WndProc = unsafe { core::mem::transmute(proc_addr as *const ()) };
    f(hwnd, msg, wparam, lparam)
}

// ---------------------------------------------------------------------------
// Plugin entry points exported to `peloader`
// ---------------------------------------------------------------------------

#[no_mangle]
pub extern "C" fn peloader_gui_set_trace(enabled: c_int) {
    TRACE.store(enabled != 0, Ordering::Relaxed);
}

/// Address of the GUI function `func_name` exported by `dll_name`, or 0 if this plugin
/// does not provide it.
///
/// # Safety
/// Both arguments must be null or point to NUL-terminated strings (peloader passes
/// C string literals and names read from the program's import table).
#[no_mangle]
pub unsafe extern "C" fn peloader_gui_resolve(
    dll_name: *const c_char,
    func_name: *const c_char,
) -> usize {
    if dll_name.is_null() || func_name.is_null() {
        return 0;
    }
    let dll = read_cstr(dll_name).to_ascii_lowercase();
    let func = read_cstr(func_name);

    match dll.as_str() {
        "user32" => match func.as_str() {
            "MessageBoxA" => u32_message_box_a as *const () as usize,
            "RegisterClassExA" => u32_register_class_ex_a as *const () as usize,
            "RegisterClassA" => u32_register_class_a as *const () as usize,
            "CreateWindowExA" => u32_create_window_ex_a as *const () as usize,
            "ShowWindow" => u32_show_window as *const () as usize,
            "UpdateWindow" => u32_update_window as *const () as usize,
            "GetMessageA" => u32_get_message_a as *const () as usize,
            "TranslateMessage" => u32_translate_message as *const () as usize,
            "DispatchMessageA" => u32_dispatch_message_a as *const () as usize,
            "DefWindowProcA" => u32_def_window_proc_a as *const () as usize,
            "DestroyWindow" => u32_destroy_window as *const () as usize,
            "PostQuitMessage" => u32_post_quit_message as *const () as usize,
            "BeginPaint" => u32_begin_paint as *const () as usize,
            "EndPaint" => u32_end_paint as *const () as usize,
            "FillRect" => u32_fill_rect as *const () as usize,
            "InvalidateRect" => u32_invalidate_rect as *const () as usize,
            "GetClientRect" => u32_get_client_rect as *const () as usize,
            "LoadCursorA" => u32_load_cursor_a as *const () as usize,
            "LoadIconA" => u32_load_icon_a as *const () as usize,
            _ => 0,
        },
        "gdi32" => match func.as_str() {
            "CreateSolidBrush" => gdi_create_solid_brush as *const () as usize,
            "DeleteObject" => gdi_delete_object as *const () as usize,
            "GetStockObject" => gdi_get_stock_object as *const () as usize,
            "SetTextColor" => gdi_set_text_color as *const () as usize,
            "SetBkColor" => gdi_set_bk_color as *const () as usize,
            "SetBkMode" => gdi_set_bk_mode as *const () as usize,
            "TextOutA" => gdi_text_out_a as *const () as usize,
            "Rectangle" => gdi_rectangle as *const () as usize,
            "MoveToEx" => gdi_move_to_ex as *const () as usize,
            "LineTo" => gdi_line_to as *const () as usize,
            _ => 0,
        },
        _ => 0,
    }
}

// ---------------------------------------------------------------------------
// user32.dll implementations (Windows x64 ABI: extern "win64")
// ---------------------------------------------------------------------------

extern "win64" fn u32_message_box_a(
    _hwnd: usize,
    text: *const c_char,
    caption: *const c_char,
    _u_type: u32,
) -> i32 {
    let body = unsafe { read_cstr(text) };
    let title = {
        let t = unsafe { read_cstr(caption) };
        if t.is_empty() {
            "Message".to_string()
        } else {
            t
        }
    };

    if trace_enabled() {
        eprintln!(
            "[peloader-gui] MessageBoxA(title={:?}, body={:?})",
            title, body
        );
    }

    let (dpy, screen, wm_del) = {
        let mut st = state().lock().unwrap();
        match st.ensure_display() {
            Ok(d) => (d, st.screen, st.wm_delete_window),
            Err(err) => {
                eprintln!("[peloader-gui] {}: falling back to stdout", err);
                println!("[MessageBoxA: {}] {}", title, body);
                return IDOK;
            }
        }
    };

    let lines: Vec<&str> = body.lines().collect();
    let max_chars = lines.iter().map(|l| l.len()).max().unwrap_or(10);
    let win_w: c_uint = ((max_chars * 7 + 60).clamp(320, 760)) as c_uint;
    let win_h: c_uint = ((lines.len().max(1) * 20 + 100).clamp(130, 480)) as c_uint;

    let btn_w: c_int = 84;
    let btn_h: c_int = 28;
    let btn_x: c_int = (win_w as c_int - btn_w) / 2;
    let btn_y: c_int = win_h as c_int - 46;

    unsafe {
        let root = x11::XRootWindow(dpy, screen);
        let black = x11::XBlackPixel(dpy, screen);
        let xwin =
            x11::XCreateSimpleWindow(dpy, root, 200, 200, win_w, win_h, 1, black, 0x00F0_F0F0);

        if let Ok(ctitle) = CString::new(title.as_str()) {
            x11::XStoreName(dpy, xwin, ctitle.as_ptr());
        }
        let mut del_atom = wm_del;
        x11::XSetWMProtocols(dpy, xwin, &mut del_atom, 1);
        x11::XSelectInput(
            dpy,
            xwin,
            x11::EXPOSURE_MASK | x11::KEY_PRESS_MASK | x11::BUTTON_PRESS_MASK,
        );
        x11::XMapWindow(dpy, xwin);

        let gc = x11::XCreateGC(dpy, xwin, 0, core::ptr::null());
        let ok_label = CString::new("OK").unwrap();

        let mut ev = x11::XEvent::default();
        loop {
            x11::XNextEvent(dpy, &mut ev);
            match ev.event_type() {
                x11::EXPOSE => {
                    // Dialog background
                    x11::XSetForeground(dpy, gc, 0x00F0_F0F0);
                    x11::XFillRectangle(dpy, xwin, gc, 0, 0, win_w, win_h);

                    // Message text
                    x11::XSetForeground(dpy, gc, 0x0018_1818);
                    for (idx, line) in lines.iter().enumerate() {
                        if let Ok(cline) = CString::new(*line) {
                            x11::XDrawString(
                                dpy,
                                xwin,
                                gc,
                                24,
                                36 + (idx as c_int) * 20,
                                cline.as_ptr(),
                                line.len() as c_int,
                            );
                        }
                    }

                    // OK button
                    x11::XSetForeground(dpy, gc, 0x00E1_E1E1);
                    x11::XFillRectangle(
                        dpy,
                        xwin,
                        gc,
                        btn_x,
                        btn_y,
                        btn_w as c_uint,
                        btn_h as c_uint,
                    );
                    x11::XSetForeground(dpy, gc, 0x0060_6060);
                    x11::XDrawRectangle(
                        dpy,
                        xwin,
                        gc,
                        btn_x,
                        btn_y,
                        btn_w as c_uint,
                        btn_h as c_uint,
                    );
                    x11::XSetForeground(dpy, gc, 0x0000_0000);
                    x11::XDrawString(dpy, xwin, gc, btn_x + 34, btn_y + 18, ok_label.as_ptr(), 2);
                    x11::XFlush(dpy);
                }
                x11::BUTTON_PRESS => {
                    let bev = &*(&ev as *const x11::XEvent as *const x11::XButtonEvent);
                    if bev.window == xwin
                        && bev.x >= btn_x
                        && bev.x <= btn_x + btn_w
                        && bev.y >= btn_y
                        && bev.y <= btn_y + btn_h
                    {
                        break;
                    }
                }
                x11::KEY_PRESS => {
                    let kev = &*(&ev as *const x11::XEvent as *const x11::XKeyEvent);
                    if kev.window == xwin {
                        break;
                    }
                }
                x11::CLIENT_MESSAGE => {
                    let cev = &*(&ev as *const x11::XEvent as *const x11::XClientMessageEvent);
                    if cev.window == xwin && (cev.data_l[0] as x11::Atom) == wm_del {
                        break;
                    }
                }
                _ => {}
            }
        }

        x11::XFreeGC(dpy, gc);
        x11::XDestroyWindow(dpy, xwin);
        x11::XFlush(dpy);
    }

    IDOK
}

extern "win64" fn u32_register_class_ex_a(wc: *const WndClassExA) -> u16 {
    if wc.is_null() {
        return 0;
    }
    let (name, proc_addr, bg_brush) = unsafe {
        let w = &*wc;
        (
            read_cstr(w.lpsz_class_name).to_ascii_lowercase(),
            w.lpfn_wnd_proc,
            w.hbr_background,
        )
    };
    if trace_enabled() {
        eprintln!(
            "[peloader-gui] RegisterClassExA(class={:?}, wndproc=0x{:x})",
            name, proc_addr
        );
    }
    let mut st = state().lock().unwrap();
    st.classes.insert(
        name,
        WindowClass {
            wnd_proc: proc_addr,
            bg_brush,
        },
    );
    1
}

extern "win64" fn u32_register_class_a(wc: *const WndClassA) -> u16 {
    if wc.is_null() {
        return 0;
    }
    let (name, proc_addr, bg_brush) = unsafe {
        let w = &*wc;
        (
            read_cstr(w.lpsz_class_name).to_ascii_lowercase(),
            w.lpfn_wnd_proc,
            w.hbr_background,
        )
    };
    if trace_enabled() {
        eprintln!(
            "[peloader-gui] RegisterClassA(class={:?}, wndproc=0x{:x})",
            name, proc_addr
        );
    }
    let mut st = state().lock().unwrap();
    st.classes.insert(
        name,
        WindowClass {
            wnd_proc: proc_addr,
            bg_brush,
        },
    );
    1
}

extern "win64" fn u32_create_window_ex_a(
    _ex_style: u32,
    class_name: *const c_char,
    window_name: *const c_char,
    _style: u32,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    _parent: usize,
    _menu: usize,
    _instance: usize,
    _param: *mut c_void,
) -> usize {
    let cls = unsafe { read_cstr(class_name) }.to_ascii_lowercase();
    let title = unsafe { read_cstr(window_name) };
    let wx = if x == CW_USEDEFAULT { 120 } else { x };
    let wy = if y == CW_USEDEFAULT { 120 } else { y };
    let ww = if width == CW_USEDEFAULT || width <= 0 {
        640
    } else {
        width
    };
    let wh = if height == CW_USEDEFAULT || height <= 0 {
        480
    } else {
        height
    };

    if trace_enabled() {
        eprintln!(
            "[peloader-gui] CreateWindowExA(class={:?}, title={:?}, {}x{})",
            cls, title, ww, wh
        );
    }

    let (hwnd, wnd_proc) = {
        let mut st = state().lock().unwrap();
        let dpy = match st.ensure_display() {
            Ok(d) => d,
            Err(err) => {
                eprintln!("[peloader-gui] {}", err);
                return 0;
            }
        };
        let screen = st.screen;
        let wm_del = st.wm_delete_window;

        let (wnd_proc, bg_color) = match st.classes.get(&cls).cloned() {
            Some(c) => (c.wnd_proc, st.resolve_brush_color(c.bg_brush)),
            None => (0, 0x00FF_FFFF),
        };

        let xwin = unsafe {
            let root = x11::XRootWindow(dpy, screen);
            let black = x11::XBlackPixel(dpy, screen);
            let w = x11::XCreateSimpleWindow(
                dpy,
                root,
                wx as c_int,
                wy as c_int,
                ww as c_uint,
                wh as c_uint,
                1,
                black,
                bg_color,
            );
            if let Ok(ctitle) = CString::new(title.as_str()) {
                x11::XStoreName(dpy, w, ctitle.as_ptr());
            }
            let mut del_atom = wm_del;
            x11::XSetWMProtocols(dpy, w, &mut del_atom, 1);
            x11::XSelectInput(
                dpy,
                w,
                x11::EXPOSURE_MASK
                    | x11::KEY_PRESS_MASK
                    | x11::BUTTON_PRESS_MASK
                    | x11::STRUCTURE_NOTIFY_MASK,
            );
            x11::XFlush(dpy);
            w
        };

        let hwnd = st.next_hwnd;
        st.next_hwnd += 1;
        st.windows.insert(
            hwnd,
            WindowInfo {
                xwin,
                wnd_proc,
                bg_color,
                width: ww,
                height: wh,
            },
        );
        st.xwin_to_hwnd.insert(xwin, hwnd);
        (hwnd, wnd_proc)
    };

    // Deliver WM_CREATE outside the GuiState lock to avoid recursive deadlock.
    call_wnd_proc(wnd_proc, hwnd, WM_CREATE, 0, 0);
    hwnd
}

extern "win64" fn u32_show_window(hwnd: usize, cmd_show: i32) -> i32 {
    if trace_enabled() {
        eprintln!(
            "[peloader-gui] ShowWindow(hwnd=0x{:x}, cmd={})",
            hwnd, cmd_show
        );
    }
    let st = state().lock().unwrap();
    if st.display == 0 {
        return 0;
    }
    if let Some(win) = st.windows.get(&hwnd) {
        let dpy = st.display as *mut x11::Display;
        unsafe {
            if cmd_show == SW_HIDE {
                x11::XUnmapWindow(dpy, win.xwin);
            } else {
                x11::XMapWindow(dpy, win.xwin);
            }
            x11::XFlush(dpy);
        }
        1
    } else {
        0
    }
}

extern "win64" fn u32_update_window(hwnd: usize) -> i32 {
    let mut st = state().lock().unwrap();
    if st.windows.contains_key(&hwnd) {
        st.queue.push_back(Msg {
            hwnd,
            message: WM_PAINT,
            wparam: 0,
            lparam: 0,
            time: 0,
            pt: Point::default(),
        });
        1
    } else {
        0
    }
}

extern "win64" fn u32_get_message_a(
    msg_out: *mut Msg,
    _hwnd: usize,
    _filter_min: u32,
    _filter_max: u32,
) -> i32 {
    if msg_out.is_null() {
        return -1;
    }

    loop {
        let (dpy, wm_del) = {
            let mut st = state().lock().unwrap();
            if let Some(m) = st.queue.pop_front() {
                unsafe {
                    *msg_out = m;
                }
                return if m.message == WM_QUIT { 0 } else { 1 };
            }
            if st.display == 0 {
                return 0;
            }
            (st.display as *mut x11::Display, st.wm_delete_window)
        };

        let mut xev = x11::XEvent::default();
        unsafe {
            x11::XNextEvent(dpy, &mut xev);
        }

        let maybe_msg = match xev.event_type() {
            x11::EXPOSE => {
                let e = unsafe { &*(&xev as *const x11::XEvent as *const x11::XExposeEvent) };
                if e.count == 0 {
                    let st = state().lock().unwrap();
                    st.xwin_to_hwnd.get(&e.window).copied().map(|hwnd| Msg {
                        hwnd,
                        message: WM_PAINT,
                        ..Default::default()
                    })
                } else {
                    None
                }
            }
            x11::CLIENT_MESSAGE => {
                let e =
                    unsafe { &*(&xev as *const x11::XEvent as *const x11::XClientMessageEvent) };
                if (e.data_l[0] as x11::Atom) == wm_del {
                    let st = state().lock().unwrap();
                    st.xwin_to_hwnd.get(&e.window).copied().map(|hwnd| Msg {
                        hwnd,
                        message: WM_CLOSE,
                        ..Default::default()
                    })
                } else {
                    None
                }
            }
            x11::KEY_PRESS => {
                let e = unsafe { &*(&xev as *const x11::XEvent as *const x11::XKeyEvent) };
                let st = state().lock().unwrap();
                st.xwin_to_hwnd.get(&e.window).copied().map(|hwnd| Msg {
                    hwnd,
                    message: WM_KEYDOWN,
                    wparam: e.keycode as usize,
                    ..Default::default()
                })
            }
            x11::BUTTON_PRESS => {
                let e = unsafe { &*(&xev as *const x11::XEvent as *const x11::XButtonEvent) };
                let st = state().lock().unwrap();
                st.xwin_to_hwnd.get(&e.window).copied().map(|hwnd| Msg {
                    hwnd,
                    message: WM_LBUTTONDOWN,
                    wparam: 1,
                    lparam: (((e.y as isize) & 0xFFFF) << 16) | ((e.x as isize) & 0xFFFF),
                    pt: Point { x: e.x, y: e.y },
                    ..Default::default()
                })
            }
            x11::CONFIGURE_NOTIFY => {
                let e = unsafe { &*(&xev as *const x11::XEvent as *const x11::XConfigureEvent) };
                let mut st = state().lock().unwrap();
                if let Some(&hwnd) = st.xwin_to_hwnd.get(&e.window) {
                    if let Some(win) = st.windows.get_mut(&hwnd) {
                        win.width = e.width;
                        win.height = e.height;
                    }
                    Some(Msg {
                        hwnd,
                        message: WM_SIZE,
                        lparam: (((e.height as isize) & 0xFFFF) << 16)
                            | ((e.width as isize) & 0xFFFF),
                        ..Default::default()
                    })
                } else {
                    None
                }
            }
            x11::DESTROY_NOTIFY => None,
            _ => None,
        };

        if let Some(m) = maybe_msg {
            unsafe {
                *msg_out = m;
            }
            return if m.message == WM_QUIT { 0 } else { 1 };
        }
    }
}

extern "win64" fn u32_translate_message(_msg: *const Msg) -> i32 {
    1
}

extern "win64" fn u32_dispatch_message_a(msg: *const Msg) -> isize {
    if msg.is_null() {
        return 0;
    }
    let m = unsafe { *msg };
    let proc_addr = {
        let st = state().lock().unwrap();
        st.windows.get(&m.hwnd).map(|w| w.wnd_proc).unwrap_or(0)
    };
    call_wnd_proc(proc_addr, m.hwnd, m.message, m.wparam, m.lparam)
}

extern "win64" fn u32_def_window_proc_a(
    hwnd: usize,
    msg: u32,
    _wparam: usize,
    _lparam: isize,
) -> isize {
    if msg == WM_CLOSE {
        u32_destroy_window(hwnd);
        return 0;
    }
    0
}

extern "win64" fn u32_destroy_window(hwnd: usize) -> i32 {
    if trace_enabled() {
        eprintln!("[peloader-gui] DestroyWindow(hwnd=0x{:x})", hwnd);
    }
    let info = {
        let st = state().lock().unwrap();
        st.windows.get(&hwnd).cloned()
    };
    let win = match info {
        Some(w) => w,
        None => return 0,
    };

    // Invoke WM_DESTROY outside the lock so WndProc can call PostQuitMessage.
    call_wnd_proc(win.wnd_proc, hwnd, WM_DESTROY, 0, 0);

    let mut st = state().lock().unwrap();
    st.windows.remove(&hwnd);
    st.xwin_to_hwnd.remove(&win.xwin);
    if st.display != 0 {
        let dpy = st.display as *mut x11::Display;
        unsafe {
            x11::XDestroyWindow(dpy, win.xwin);
            x11::XFlush(dpy);
        }
    }
    1
}

extern "win64" fn u32_post_quit_message(exit_code: i32) {
    if trace_enabled() {
        eprintln!("[peloader-gui] PostQuitMessage({})", exit_code);
    }
    let mut st = state().lock().unwrap();
    st.queue.push_back(Msg {
        hwnd: 0,
        message: WM_QUIT,
        wparam: exit_code as usize,
        lparam: 0,
        time: 0,
        pt: Point::default(),
    });
}

extern "win64" fn u32_begin_paint(hwnd: usize, ps: *mut PaintStruct) -> usize {
    let mut st = state().lock().unwrap();
    if st.display == 0 {
        return 0;
    }
    let win = match st.windows.get(&hwnd).cloned() {
        Some(w) => w,
        None => return 0,
    };
    let dpy = st.display as *mut x11::Display;
    let gc = unsafe {
        let gc = x11::XCreateGC(dpy, win.xwin, 0, core::ptr::null());
        x11::XSetForeground(dpy, gc, win.bg_color);
        x11::XFillRectangle(
            dpy,
            win.xwin,
            gc,
            0,
            0,
            win.width.max(1) as c_uint,
            win.height.max(1) as c_uint,
        );
        x11::XSetForeground(dpy, gc, 0x0000_0000);
        gc
    };

    let hdc = st.next_hdc;
    st.next_hdc += 1;
    st.dcs.insert(
        hdc,
        DeviceContext {
            xwin: win.xwin,
            gc: gc as usize,
            text_color: 0x0000_0000,
            bk_color: win.bg_color,
            bk_mode: 1,
            pen_x: 0,
            pen_y: 0,
        },
    );

    if !ps.is_null() {
        unsafe {
            (*ps).hdc = hdc;
            (*ps).f_erase = 1;
            (*ps).rc_paint = Rect {
                left: 0,
                top: 0,
                right: win.width,
                bottom: win.height,
            };
            (*ps).f_restore = 0;
            (*ps).f_inc_update = 0;
            (*ps).rgb_reserved = [0; 32];
        }
    }
    hdc
}

extern "win64" fn u32_end_paint(_hwnd: usize, ps: *const PaintStruct) -> i32 {
    if ps.is_null() {
        return 0;
    }
    let hdc = unsafe { (*ps).hdc };
    let mut st = state().lock().unwrap();
    if st.display == 0 {
        return 0;
    }
    let dpy = st.display as *mut x11::Display;
    if let Some(dc) = st.dcs.remove(&hdc) {
        unsafe {
            x11::XFreeGC(dpy, dc.gc as x11::GC);
            x11::XFlush(dpy);
        }
        1
    } else {
        0
    }
}

extern "win64" fn u32_fill_rect(hdc: usize, rect: *const Rect, hbrush: usize) -> i32 {
    if rect.is_null() {
        return 0;
    }
    let r = unsafe { *rect };
    let st = state().lock().unwrap();
    if st.display == 0 {
        return 0;
    }
    let dc = match st.dcs.get(&hdc) {
        Some(d) => d,
        None => return 0,
    };
    let color = st.resolve_brush_color(hbrush);
    let w = (r.right - r.left).max(0) as c_uint;
    let h = (r.bottom - r.top).max(0) as c_uint;
    let dpy = st.display as *mut x11::Display;
    unsafe {
        x11::XSetForeground(dpy, dc.gc as x11::GC, color);
        x11::XFillRectangle(dpy, dc.xwin, dc.gc as x11::GC, r.left, r.top, w, h);
    }
    1
}

extern "win64" fn u32_invalidate_rect(hwnd: usize, _rect: *const Rect, erase: i32) -> i32 {
    let mut st = state().lock().unwrap();
    if let Some(win) = st.windows.get(&hwnd).cloned() {
        if erase != 0 && st.display != 0 {
            let dpy = st.display as *mut x11::Display;
            unsafe {
                x11::XClearWindow(dpy, win.xwin);
            }
        }
        st.queue.push_back(Msg {
            hwnd,
            message: WM_PAINT,
            ..Default::default()
        });
        1
    } else {
        0
    }
}

extern "win64" fn u32_get_client_rect(hwnd: usize, rect: *mut Rect) -> i32 {
    if rect.is_null() {
        return 0;
    }
    let st = state().lock().unwrap();
    if let Some(win) = st.windows.get(&hwnd) {
        unsafe {
            *rect = Rect {
                left: 0,
                top: 0,
                right: win.width,
                bottom: win.height,
            };
        }
        1
    } else {
        0
    }
}

extern "win64" fn u32_load_cursor_a(_instance: usize, _name: *const c_char) -> usize {
    1
}

extern "win64" fn u32_load_icon_a(_instance: usize, _name: *const c_char) -> usize {
    1
}

// ---------------------------------------------------------------------------
// gdi32.dll implementations (Windows x64 ABI: extern "win64")
// ---------------------------------------------------------------------------

extern "win64" fn gdi_create_solid_brush(color: u32) -> usize {
    let mut st = state().lock().unwrap();
    let handle = st.next_gdi;
    st.next_gdi += 1;
    st.brushes.insert(handle, colorref_to_x11(color));
    handle
}

extern "win64" fn gdi_delete_object(obj: usize) -> i32 {
    let mut st = state().lock().unwrap();
    st.brushes.remove(&obj);
    1
}

extern "win64" fn gdi_get_stock_object(index: i32) -> usize {
    STOCK_BASE + (index.max(0) as usize)
}

extern "win64" fn gdi_set_text_color(hdc: usize, color: u32) -> u32 {
    let mut st = state().lock().unwrap();
    if let Some(dc) = st.dcs.get_mut(&hdc) {
        let prev = dc.text_color as u32;
        dc.text_color = colorref_to_x11(color);
        prev
    } else {
        0
    }
}

extern "win64" fn gdi_set_bk_color(hdc: usize, color: u32) -> u32 {
    let mut st = state().lock().unwrap();
    if let Some(dc) = st.dcs.get_mut(&hdc) {
        let prev = dc.bk_color as u32;
        dc.bk_color = colorref_to_x11(color);
        prev
    } else {
        0
    }
}

extern "win64" fn gdi_set_bk_mode(hdc: usize, mode: i32) -> i32 {
    let mut st = state().lock().unwrap();
    if let Some(dc) = st.dcs.get_mut(&hdc) {
        let prev = dc.bk_mode;
        dc.bk_mode = mode;
        prev
    } else {
        0
    }
}

extern "win64" fn gdi_text_out_a(hdc: usize, x: i32, y: i32, text: *const c_char, len: i32) -> i32 {
    if text.is_null() || len <= 0 {
        return 0;
    }
    let st = state().lock().unwrap();
    if st.display == 0 {
        return 0;
    }
    let dc = match st.dcs.get(&hdc) {
        Some(d) => d,
        None => return 0,
    };
    let dpy = st.display as *mut x11::Display;
    unsafe {
        x11::XSetForeground(dpy, dc.gc as x11::GC, dc.text_color);
        x11::XSetBackground(dpy, dc.gc as x11::GC, dc.bk_color);
        // XDrawString uses the font baseline; shift down ~14px to match Win32 top-left origin.
        x11::XDrawString(
            dpy,
            dc.xwin,
            dc.gc as x11::GC,
            x,
            y + 14,
            text,
            len as c_int,
        );
    }
    1
}

extern "win64" fn gdi_rectangle(hdc: usize, left: i32, top: i32, right: i32, bottom: i32) -> i32 {
    let st = state().lock().unwrap();
    if st.display == 0 {
        return 0;
    }
    let dc = match st.dcs.get(&hdc) {
        Some(d) => d,
        None => return 0,
    };
    let dpy = st.display as *mut x11::Display;
    let w = (right - left).max(0) as c_uint;
    let h = (bottom - top).max(0) as c_uint;
    unsafe {
        x11::XSetForeground(dpy, dc.gc as x11::GC, dc.text_color);
        x11::XDrawRectangle(dpy, dc.xwin, dc.gc as x11::GC, left, top, w, h);
    }
    1
}

extern "win64" fn gdi_move_to_ex(hdc: usize, x: i32, y: i32, prev: *mut Point) -> i32 {
    let mut st = state().lock().unwrap();
    if let Some(dc) = st.dcs.get_mut(&hdc) {
        if !prev.is_null() {
            unsafe {
                *prev = Point {
                    x: dc.pen_x,
                    y: dc.pen_y,
                };
            }
        }
        dc.pen_x = x;
        dc.pen_y = y;
        1
    } else {
        0
    }
}

extern "win64" fn gdi_line_to(hdc: usize, x: i32, y: i32) -> i32 {
    let mut st = state().lock().unwrap();
    if st.display == 0 {
        return 0;
    }
    let dpy = st.display as *mut x11::Display;
    if let Some(dc) = st.dcs.get_mut(&hdc) {
        unsafe {
            x11::XSetForeground(dpy, dc.gc as x11::GC, dc.text_color);
            x11::XDrawLine(dpy, dc.xwin, dc.gc as x11::GC, dc.pen_x, dc.pen_y, x, y);
        }
        dc.pen_x = x;
        dc.pen_y = y;
        1
    } else {
        0
    }
}
