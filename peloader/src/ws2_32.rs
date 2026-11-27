//! ws2_32.dll / wsock32.dll / mswsock.dll: Windows Sockets on Linux sockets.
//!
//! A SOCKET is the Linux file descriptor. Structures whose layout or constants differ
//! between the two systems are converted: address family numbers (AF_INET6 is 23 on
//! Windows, 10 on Linux), socket option levels and names, fd_set, addrinfo, hostent,
//! WSAPOLLFD and poll flags, and errno -> WSA error codes.

use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int, c_void};

use crate::kernel32::heap_alloc;
use crate::nt;
use crate::winpath::{copy_out_wide, wide_ptr_to_string};

macro_rules! a {
    ($f:expr) => {
        $f as *const () as usize
    };
}

const INVALID_SOCKET: usize = usize::MAX;
const SOCKET_ERROR: i32 = -1;
const WIN_AF_INET6: u16 = 23;
const LNX_AF_INET6: u16 = 10;

#[repr(C)]
struct LinuxAddrInfo {
    flags: c_int,
    family: c_int,
    socktype: c_int,
    protocol: c_int,
    addrlen: u32,
    addr: *mut u8,
    canonname: *mut c_char,
    next: *mut LinuxAddrInfo,
}

#[repr(C)]
struct PollFd {
    fd: c_int,
    events: i16,
    revents: i16,
}

#[repr(C)]
struct LinuxHostent {
    name: *mut c_char,
    aliases: *mut *mut c_char,
    addrtype: c_int,
    length: c_int,
    addr_list: *mut *mut c_char,
}

#[repr(C)]
struct IoVec {
    base: *mut c_void,
    len: usize,
}

extern "C" {
    fn socket(domain: c_int, ty: c_int, proto: c_int) -> c_int;
    fn bind(fd: c_int, addr: *const u8, len: u32) -> c_int;
    fn connect(fd: c_int, addr: *const u8, len: u32) -> c_int;
    fn listen(fd: c_int, backlog: c_int) -> c_int;
    fn accept(fd: c_int, addr: *mut u8, len: *mut u32) -> c_int;
    fn send(fd: c_int, buf: *const c_void, len: usize, flags: c_int) -> isize;
    fn recv(fd: c_int, buf: *mut c_void, len: usize, flags: c_int) -> isize;
    fn sendto(
        fd: c_int,
        buf: *const c_void,
        len: usize,
        flags: c_int,
        addr: *const u8,
        alen: u32,
    ) -> isize;
    fn recvfrom(
        fd: c_int,
        buf: *mut c_void,
        len: usize,
        flags: c_int,
        addr: *mut u8,
        alen: *mut u32,
    ) -> isize;
    fn shutdown(fd: c_int, how: c_int) -> c_int;
    fn close(fd: c_int) -> c_int;
    fn poll(fds: *mut PollFd, n: u64, timeout: c_int) -> c_int;
    fn fcntl(fd: c_int, cmd: c_int, ...) -> c_int;
    fn setsockopt(fd: c_int, level: c_int, name: c_int, val: *const c_void, len: u32) -> c_int;
    fn getsockopt(fd: c_int, level: c_int, name: c_int, val: *mut c_void, len: *mut u32) -> c_int;
    fn getsockname(fd: c_int, addr: *mut u8, len: *mut u32) -> c_int;
    fn getpeername(fd: c_int, addr: *mut u8, len: *mut u32) -> c_int;
    fn getaddrinfo(
        node: *const c_char,
        service: *const c_char,
        hints: *const LinuxAddrInfo,
        res: *mut *mut LinuxAddrInfo,
    ) -> c_int;
    fn freeaddrinfo(res: *mut LinuxAddrInfo);
    fn getnameinfo(
        sa: *const u8,
        salen: u32,
        host: *mut c_char,
        hostlen: u32,
        serv: *mut c_char,
        servlen: u32,
        flags: c_int,
    ) -> c_int;
    fn gethostbyname(name: *const c_char) -> *mut LinuxHostent;
    fn inet_pton(af: c_int, src: *const c_char, dst: *mut c_void) -> c_int;
    fn inet_ntop(af: c_int, src: *const c_void, dst: *mut c_char, size: u32) -> *const c_char;
    fn readv(fd: c_int, iov: *const IoVec, n: c_int) -> isize;
    fn writev(fd: c_int, iov: *const IoVec, n: c_int) -> isize;
    fn __errno_location() -> *mut c_int;
}

fn errno() -> i32 {
    unsafe { *__errno_location() }
}

fn wsa_error(e: i32) -> u32 {
    match e {
        4 => 10004,
        9 => 10009,
        13 => 10013,
        14 => 10014,
        22 => 10022,
        24 => 10024,
        11 | 115 => 10035, // EAGAIN / EINPROGRESS -> WSAEWOULDBLOCK
        114 => 10037,
        88 => 10038,
        89 => 10039,
        90 => 10040,
        91 => 10041,
        92 => 10042,
        93 => 10043,
        95 => 10045,
        97 => 10047,
        98 => 10048,
        99 => 10049,
        100 => 10050,
        101 => 10051,
        103 => 10053,
        104 | 32 => 10054,
        105 => 10055,
        106 => 10056,
        107 => 10057,
        110 => 10060,
        111 => 10061,
        113 => 10065,
        _ => 10022,
    }
}

fn fail_errno<T>(ret: T) -> T {
    nt::set_last_error(wsa_error(errno()));
    ret
}

fn af_to_linux(af: i32) -> i32 {
    if af == WIN_AF_INET6 as i32 {
        LNX_AF_INET6 as i32
    } else {
        af
    }
}

fn af_to_win(af: i32) -> i32 {
    if af == LNX_AF_INET6 as i32 {
        WIN_AF_INET6 as i32
    } else {
        af
    }
}

/// Copies a Windows sockaddr into a Linux one (only the family number differs).
unsafe fn sockaddr_in(addr: *const u8, len: i32) -> Vec<u8> {
    if addr.is_null() || len <= 0 {
        return Vec::new();
    }
    let mut v = core::slice::from_raw_parts(addr, len as usize).to_vec();
    if v.len() >= 2 {
        let fam = u16::from_le_bytes([v[0], v[1]]);
        v[..2].copy_from_slice(&(af_to_linux(fam as i32) as u16).to_le_bytes());
    }
    v
}

/// Copies a Linux sockaddr out to a Windows buffer.
unsafe fn sockaddr_out(src: &[u8], dst: *mut u8, dst_len: *mut i32) {
    if dst.is_null() || dst_len.is_null() {
        return;
    }
    let n = src.len().min(*dst_len as usize);
    core::ptr::copy_nonoverlapping(src.as_ptr(), dst, n);
    if n >= 2 {
        let fam = u16::from_le_bytes([src[0], src[1]]);
        core::ptr::write_unaligned(dst as *mut u16, af_to_win(fam as i32) as u16);
    }
    *dst_len = src.len() as i32;
}

extern "win64" fn wsa_startup(version: u16, data: *mut u8) -> i32 {
    if !data.is_null() {
        unsafe {
            core::ptr::write_bytes(data, 0, 408);
            core::ptr::write_unaligned(data as *mut u16, version);
            core::ptr::write_unaligned(data.add(2) as *mut u16, 0x0202);
            core::ptr::write_unaligned(data.add(4) as *mut u16, 0);
            core::ptr::write_unaligned(data.add(6) as *mut u16, 0);
            for (i, b) in b"WinSock 2.0 (peloader)".iter().enumerate() {
                *data.add(16 + i) = *b;
            }
            for (i, b) in b"Running".iter().enumerate() {
                *data.add(273 + i) = *b;
            }
        }
    }
    0
}

extern "win64" fn wsa_cleanup() -> i32 {
    0
}

extern "win64" fn wsa_get_last_error() -> u32 {
    nt::last_error()
}

extern "win64" fn wsa_set_last_error(e: u32) {
    nt::set_last_error(e);
}

extern "win64" fn ws_socket(af: i32, ty: i32, proto: i32) -> usize {
    let fd = unsafe { socket(af_to_linux(af), ty, proto) };
    if fd < 0 {
        return fail_errno(INVALID_SOCKET);
    }
    fd as usize
}

extern "win64" fn wsa_socket(
    af: i32,
    ty: i32,
    proto: i32,
    _info: *mut c_void,
    _g: u32,
    _flags: u32,
) -> usize {
    ws_socket(af, ty, proto)
}

extern "win64" fn ws_closesocket(s: usize) -> i32 {
    if unsafe { close(s as c_int) } != 0 {
        return fail_errno(SOCKET_ERROR);
    }
    0
}

extern "win64" fn ws_bind(s: usize, addr: *const u8, len: i32) -> i32 {
    let a = unsafe { sockaddr_in(addr, len) };
    if unsafe { bind(s as c_int, a.as_ptr(), a.len() as u32) } != 0 {
        return fail_errno(SOCKET_ERROR);
    }
    0
}

extern "win64" fn ws_connect(s: usize, addr: *const u8, len: i32) -> i32 {
    let a = unsafe { sockaddr_in(addr, len) };
    if unsafe { connect(s as c_int, a.as_ptr(), a.len() as u32) } != 0 {
        return fail_errno(SOCKET_ERROR);
    }
    0
}

extern "win64" fn ws_listen(s: usize, backlog: i32) -> i32 {
    if unsafe { listen(s as c_int, backlog) } != 0 {
        return fail_errno(SOCKET_ERROR);
    }
    0
}

extern "win64" fn ws_accept(s: usize, addr: *mut u8, len: *mut i32) -> usize {
    let mut buf = [0u8; 128];
    let mut l: u32 = 128;
    let fd = unsafe { accept(s as c_int, buf.as_mut_ptr(), &mut l) };
    if fd < 0 {
        return fail_errno(INVALID_SOCKET);
    }
    unsafe { sockaddr_out(&buf[..l as usize], addr, len) };
    fd as usize
}

const MSG_NOSIGNAL: c_int = 0x4000;

extern "win64" fn ws_send(s: usize, buf: *const u8, len: i32, flags: i32) -> i32 {
    let n = unsafe {
        send(
            s as c_int,
            buf as *const c_void,
            len.max(0) as usize,
            flags | MSG_NOSIGNAL,
        )
    };
    if n < 0 {
        return fail_errno(SOCKET_ERROR);
    }
    n as i32
}

extern "win64" fn ws_recv(s: usize, buf: *mut u8, len: i32, flags: i32) -> i32 {
    let n = unsafe { recv(s as c_int, buf as *mut c_void, len.max(0) as usize, flags) };
    if n < 0 {
        return fail_errno(SOCKET_ERROR);
    }
    n as i32
}

extern "win64" fn ws_sendto(
    s: usize,
    buf: *const u8,
    len: i32,
    flags: i32,
    to: *const u8,
    tolen: i32,
) -> i32 {
    let a = unsafe { sockaddr_in(to, tolen) };
    let (p, l) = if a.is_empty() {
        (core::ptr::null(), 0)
    } else {
        (a.as_ptr(), a.len() as u32)
    };
    let n = unsafe {
        sendto(
            s as c_int,
            buf as *const c_void,
            len.max(0) as usize,
            flags | MSG_NOSIGNAL,
            p,
            l,
        )
    };
    if n < 0 {
        return fail_errno(SOCKET_ERROR);
    }
    n as i32
}

extern "win64" fn ws_recvfrom(
    s: usize,
    buf: *mut u8,
    len: i32,
    flags: i32,
    from: *mut u8,
    fromlen: *mut i32,
) -> i32 {
    let mut abuf = [0u8; 128];
    let mut l: u32 = 128;
    let n = unsafe {
        recvfrom(
            s as c_int,
            buf as *mut c_void,
            len.max(0) as usize,
            flags,
            abuf.as_mut_ptr(),
            &mut l,
        )
    };
    if n < 0 {
        return fail_errno(SOCKET_ERROR);
    }
    unsafe { sockaddr_out(&abuf[..(l as usize).min(128)], from, fromlen) };
    n as i32
}

extern "win64" fn ws_shutdown(s: usize, how: i32) -> i32 {
    if unsafe { shutdown(s as c_int, how) } != 0 {
        return fail_errno(SOCKET_ERROR);
    }
    0
}

fn name_query(s: usize, addr: *mut u8, len: *mut i32, peer: bool) -> i32 {
    let mut buf = [0u8; 128];
    let mut l: u32 = 128;
    let rc = unsafe {
        if peer {
            getpeername(s as c_int, buf.as_mut_ptr(), &mut l)
        } else {
            getsockname(s as c_int, buf.as_mut_ptr(), &mut l)
        }
    };
    if rc != 0 {
        return fail_errno(SOCKET_ERROR);
    }
    unsafe { sockaddr_out(&buf[..(l as usize).min(128)], addr, len) };
    0
}

extern "win64" fn ws_getsockname(s: usize, addr: *mut u8, len: *mut i32) -> i32 {
    name_query(s, addr, len, false)
}

extern "win64" fn ws_getpeername(s: usize, addr: *mut u8, len: *mut i32) -> i32 {
    name_query(s, addr, len, true)
}

/// (level, name) Windows -> Linux; None for unsupported options.
fn map_sockopt(level: i32, name: i32) -> Option<(i32, i32)> {
    if level == 0xFFFF {
        let n = match name {
            0x0004 => 2,  // SO_REUSEADDR
            0x0008 => 9,  // SO_KEEPALIVE
            0x0020 => 6,  // SO_BROADCAST
            0x0080 => 13, // SO_LINGER
            0x1001 => 7,  // SO_SNDBUF
            0x1002 => 8,  // SO_RCVBUF
            0x1005 => 21, // SO_SNDTIMEO
            0x1006 => 20, // SO_RCVTIMEO
            0x1007 => 4,  // SO_ERROR
            0x1008 => 3,  // SO_TYPE
            0x0002 => 30, // SO_ACCEPTCONN
            _ => return None,
        };
        return Some((1, n));
    }
    Some((level, name)) // IPPROTO_TCP / IPPROTO_IP options share their numbers for the common cases
}

extern "win64" fn ws_setsockopt(s: usize, level: i32, name: i32, val: *const u8, len: i32) -> i32 {
    let Some((l, n)) = map_sockopt(level, name) else {
        return 0; // accept and ignore unknown Windows-only options
    };
    let rc = unsafe {
        if l == 1 && (n == 20 || n == 21) && len >= 4 {
            // Windows timeouts are DWORD milliseconds; Linux wants struct timeval.
            let ms = core::ptr::read_unaligned(val as *const u32) as i64;
            let tv = [ms / 1000, (ms % 1000) * 1000];
            setsockopt(s as c_int, l, n, tv.as_ptr() as *const c_void, 16)
        } else {
            setsockopt(s as c_int, l, n, val as *const c_void, len.max(0) as u32)
        }
    };
    if rc != 0 {
        return fail_errno(SOCKET_ERROR);
    }
    0
}

extern "win64" fn ws_getsockopt(
    s: usize,
    level: i32,
    name: i32,
    val: *mut u8,
    len: *mut i32,
) -> i32 {
    let Some((l, n)) = map_sockopt(level, name) else {
        nt::set_last_error(10042);
        return SOCKET_ERROR;
    };
    let mut buf = [0u8; 64];
    let mut bl: u32 = 64;
    if unsafe { getsockopt(s as c_int, l, n, buf.as_mut_ptr() as *mut c_void, &mut bl) } != 0 {
        return fail_errno(SOCKET_ERROR);
    }
    unsafe {
        if l == 1 && n == 4 && bl >= 4 {
            let e = i32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]);
            let w = if e == 0 { 0 } else { wsa_error(e) as i32 };
            buf[..4].copy_from_slice(&w.to_le_bytes());
        }
        let cap = *len as usize;
        let k = (bl as usize).min(cap);
        core::ptr::copy_nonoverlapping(buf.as_ptr(), val, k);
        *len = k as i32;
    }
    0
}

const FIONBIO: u32 = 0x8004_667E;
const FIONREAD: u32 = 0x4004_667F;

extern "win64" fn ws_ioctlsocket(s: usize, cmd: u32, arg: *mut u32) -> i32 {
    unsafe {
        match cmd {
            FIONBIO => {
                let flags = fcntl(s as c_int, 3); // F_GETFL
                let nb = !arg.is_null() && *arg != 0;
                let nf = if nb { flags | 0o4000 } else { flags & !0o4000 };
                if fcntl(s as c_int, 4, nf) != 0 {
                    return fail_errno(SOCKET_ERROR);
                }
                0
            }
            FIONREAD => {
                let mut n: c_int = 0;
                crate::sys::ioctl(s as c_int, 0x541B, &mut n as *mut c_int);
                if !arg.is_null() {
                    *arg = n.max(0) as u32;
                }
                0
            }
            _ => {
                nt::set_last_error(10045);
                SOCKET_ERROR
            }
        }
    }
}

// --- select / poll ------------------------------------------------------------

unsafe fn fdset_list(set: *const u8) -> Vec<usize> {
    if set.is_null() {
        return Vec::new();
    }
    let n = (core::ptr::read_unaligned(set as *const u32) as usize).min(64);
    (0..n)
        .map(|i| core::ptr::read_unaligned(set.add(8 + i * 8) as *const usize))
        .collect()
}

unsafe fn fdset_write(set: *mut u8, fds: &[usize]) {
    if set.is_null() {
        return;
    }
    core::ptr::write_unaligned(set as *mut u32, fds.len() as u32);
    for (i, fd) in fds.iter().enumerate() {
        core::ptr::write_unaligned(set.add(8 + i * 8) as *mut usize, *fd);
    }
}

extern "win64" fn ws_select(_n: i32, rd: *mut u8, wr: *mut u8, ex: *mut u8, tv: *const i32) -> i32 {
    unsafe {
        let r = fdset_list(rd);
        let w = fdset_list(wr);
        let e = fdset_list(ex);
        let mut polls: Vec<PollFd> = Vec::new();
        for (list, ev) in [(&r, 0x1i16), (&w, 0x4), (&e, 0x2)] {
            for fd in list {
                polls.push(PollFd {
                    fd: *fd as c_int,
                    events: ev,
                    revents: 0,
                });
            }
        }
        let timeout = if tv.is_null() {
            -1
        } else {
            (*tv).max(0) * 1000 + (*tv.add(1)).max(0) / 1000
        };
        let rc = poll(polls.as_mut_ptr(), polls.len() as u64, timeout);
        if rc < 0 {
            return fail_errno(SOCKET_ERROR);
        }
        let ready = |fd: usize, mask: i16| {
            polls
                .iter()
                .any(|p| p.fd == fd as c_int && p.revents & mask != 0)
        };
        let rr: Vec<usize> = r
            .iter()
            .copied()
            .filter(|f| ready(*f, 0x1 | 0x10 | 0x8))
            .collect();
        let ww: Vec<usize> = w.iter().copied().filter(|f| ready(*f, 0x4 | 0x8)).collect();
        let ee: Vec<usize> = e.iter().copied().filter(|f| ready(*f, 0x2)).collect();
        fdset_write(rd, &rr);
        fdset_write(wr, &ww);
        fdset_write(ex, &ee);
        (rr.len() + ww.len() + ee.len()) as i32
    }
}

extern "win64" fn ws_fd_is_set(s: usize, set: *const u8) -> i32 {
    unsafe { fdset_list(set).contains(&s) as i32 }
}

fn win_poll_to_linux(ev: i16) -> i16 {
    let e = ev as u16;
    let mut l = 0i16;
    if e & 0x0300 != 0 {
        l |= 0x1;
    }
    if e & 0x0400 != 0 {
        l |= 0x2;
    }
    if e & 0x0030 != 0 {
        l |= 0x4;
    }
    l
}

fn linux_poll_to_win(ev: i16) -> i16 {
    let mut w = 0u16;
    if ev & 0x1 != 0 {
        w |= 0x0100;
    }
    if ev & 0x2 != 0 {
        w |= 0x0400;
    }
    if ev & 0x4 != 0 {
        w |= 0x0010;
    }
    if ev & 0x8 != 0 {
        w |= 0x0001;
    }
    if ev & 0x10 != 0 {
        w |= 0x0002;
    }
    if ev & 0x20 != 0 {
        w |= 0x0004;
    }
    w as i16
}

extern "win64" fn wsa_poll(fds: *mut u8, n: u32, timeout: i32) -> i32 {
    unsafe {
        let mut polls: Vec<PollFd> = (0..n as usize)
            .map(|i| {
                let p = fds.add(i * 16);
                PollFd {
                    fd: core::ptr::read_unaligned(p as *const usize) as c_int,
                    events: win_poll_to_linux(core::ptr::read_unaligned(p.add(8) as *const i16)),
                    revents: 0,
                }
            })
            .collect();
        let rc = poll(polls.as_mut_ptr(), n as u64, timeout);
        if rc < 0 {
            return fail_errno(SOCKET_ERROR);
        }
        for (i, p) in polls.iter().enumerate() {
            core::ptr::write_unaligned(
                fds.add(i * 16 + 10) as *mut i16,
                linux_poll_to_win(p.revents),
            );
        }
        rc
    }
}

// --- WSASend / WSARecv (synchronous) ------------------------------------------------

unsafe fn wsabufs(bufs: *const u8, n: u32) -> Vec<IoVec> {
    (0..n as usize)
        .map(|i| IoVec {
            len: core::ptr::read_unaligned(bufs.add(i * 16) as *const u32) as usize,
            base: core::ptr::read_unaligned(bufs.add(i * 16 + 8) as *const *mut c_void),
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
extern "win64" fn wsa_send(
    s: usize,
    bufs: *const u8,
    n: u32,
    sent: *mut u32,
    _flags: u32,
    ov: *mut c_void,
    _cr: usize,
) -> i32 {
    if !ov.is_null() {
        nt::set_last_error(10045);
        return SOCKET_ERROR;
    }
    let iov = unsafe { wsabufs(bufs, n) };
    let r = unsafe { writev(s as c_int, iov.as_ptr(), n as c_int) };
    if r < 0 {
        return fail_errno(SOCKET_ERROR);
    }
    if !sent.is_null() {
        unsafe { *sent = r as u32 };
    }
    0
}

#[allow(clippy::too_many_arguments)]
extern "win64" fn wsa_recv(
    s: usize,
    bufs: *const u8,
    n: u32,
    got: *mut u32,
    flags: *mut u32,
    ov: *mut c_void,
    _cr: usize,
) -> i32 {
    if !ov.is_null() {
        nt::set_last_error(10045);
        return SOCKET_ERROR;
    }
    let iov = unsafe { wsabufs(bufs, n) };
    let r = unsafe { readv(s as c_int, iov.as_ptr(), n as c_int) };
    if r < 0 {
        return fail_errno(SOCKET_ERROR);
    }
    unsafe {
        if !got.is_null() {
            *got = r as u32;
        }
        if !flags.is_null() {
            *flags = 0;
        }
    }
    0
}

// --- name resolution ------------------------------------------------------------------

extern "win64" fn ws_gethostname(buf: *mut c_char, len: i32) -> i32 {
    if unsafe { crate::sys::gethostname(buf, len.max(0) as usize) } != 0 {
        nt::set_last_error(10014);
        return SOCKET_ERROR;
    }
    0
}

extern "win64" fn ws_get_host_name_w(buf: *mut u16, len: i32) -> i32 {
    let mut b = [0u8; 256];
    unsafe { crate::sys::gethostname(b.as_mut_ptr() as *mut c_char, 256) };
    let end = b.iter().position(|c| *c == 0).unwrap_or(256);
    let name = String::from_utf8_lossy(&b[..end]).into_owned();
    let n = unsafe { copy_out_wide(&name, buf, len.max(0) as u32) };
    if n >= len.max(0) as u32 {
        nt::set_last_error(10014);
        return SOCKET_ERROR;
    }
    0
}

fn eai_to_wsa(rc: c_int) -> u32 {
    match rc {
        -2 | -5 => 11001, // WSAHOST_NOT_FOUND
        -3 => 11002,      // WSATRY_AGAIN
        -4 => 11003,      // WSANO_RECOVERY
        -6 => 10047,
        -7 => 10044,
        -8 => 10109,
        -10 => 8,
        _ => 11003,
    }
}

/// Converts a Linux addrinfo list into one Windows-layout list (each node one heap block).
unsafe fn convert_addrinfo(mut src: *mut LinuxAddrInfo) -> *mut u8 {
    let mut head: *mut u8 = core::ptr::null_mut();
    let mut tail: *mut u8 = core::ptr::null_mut();
    while !src.is_null() {
        let s = &*src;
        let canon = if s.canonname.is_null() {
            Vec::new()
        } else {
            CStr::from_ptr(s.canonname).to_bytes_with_nul().to_vec()
        };
        let size = 48 + s.addrlen as usize + canon.len();
        let node = heap_alloc(0, 8, size) as *mut u8;
        core::ptr::write_unaligned(node as *mut i32, s.flags);
        core::ptr::write_unaligned(node.add(4) as *mut i32, af_to_win(s.family));
        core::ptr::write_unaligned(node.add(8) as *mut i32, s.socktype);
        core::ptr::write_unaligned(node.add(12) as *mut i32, s.protocol);
        core::ptr::write_unaligned(node.add(16) as *mut usize, s.addrlen as usize);
        let addr = node.add(48);
        core::ptr::copy_nonoverlapping(s.addr, addr, s.addrlen as usize);
        if s.addrlen >= 2 {
            let fam = core::ptr::read_unaligned(addr as *const u16);
            core::ptr::write_unaligned(addr as *mut u16, af_to_win(fam as i32) as u16);
        }
        if !canon.is_empty() {
            let c = addr.add(s.addrlen as usize);
            core::ptr::copy_nonoverlapping(canon.as_ptr(), c, canon.len());
            core::ptr::write_unaligned(node.add(24) as *mut *mut u8, c);
        }
        core::ptr::write_unaligned(node.add(32) as *mut *mut u8, addr);
        if head.is_null() {
            head = node;
        } else {
            core::ptr::write_unaligned(tail.add(40) as *mut *mut u8, node);
        }
        tail = node;
        src = s.next;
    }
    head
}

unsafe fn hints_from_win(h: *const u8) -> Option<LinuxAddrInfo> {
    if h.is_null() {
        return None;
    }
    Some(LinuxAddrInfo {
        flags: core::ptr::read_unaligned(h as *const i32) & 0x0F, // AI_PASSIVE/CANONNAME/NUMERICHOST/V4MAPPED subset
        family: af_to_linux(core::ptr::read_unaligned(h.add(4) as *const i32)),
        socktype: core::ptr::read_unaligned(h.add(8) as *const i32),
        protocol: core::ptr::read_unaligned(h.add(12) as *const i32),
        addrlen: 0,
        addr: core::ptr::null_mut(),
        canonname: core::ptr::null_mut(),
        next: core::ptr::null_mut(),
    })
}

fn getaddrinfo_impl(
    node: Option<CString>,
    service: Option<CString>,
    hints: *const u8,
    out: *mut *mut u8,
) -> i32 {
    unsafe {
        let h = hints_from_win(hints);
        let mut res: *mut LinuxAddrInfo = core::ptr::null_mut();
        let rc = getaddrinfo(
            node.as_ref().map_or(core::ptr::null(), |c| c.as_ptr()),
            service.as_ref().map_or(core::ptr::null(), |c| c.as_ptr()),
            h.as_ref()
                .map_or(core::ptr::null(), |x| x as *const LinuxAddrInfo),
            &mut res,
        );
        if rc != 0 {
            let e = eai_to_wsa(rc);
            nt::set_last_error(e);
            return e as i32;
        }
        *out = convert_addrinfo(res);
        freeaddrinfo(res);
    }
    0
}

extern "win64" fn ws_getaddrinfo(
    node: *const c_char,
    service: *const c_char,
    hints: *const u8,
    out: *mut *mut u8,
) -> i32 {
    let n = (!node.is_null()).then(|| unsafe { CStr::from_ptr(node) }.to_owned());
    let s = (!service.is_null()).then(|| unsafe { CStr::from_ptr(service) }.to_owned());
    getaddrinfo_impl(n, s, hints, out)
}

/// GetAddrInfoW returns ADDRINFOW nodes: same layout with a wide canonical name.
extern "win64" fn ws_getaddrinfo_w(
    node: *const u16,
    service: *const u16,
    hints: *const u8,
    out: *mut *mut u8,
) -> i32 {
    let n = (!node.is_null())
        .then(|| CString::new(unsafe { wide_ptr_to_string(node) }).unwrap_or_default());
    let s = (!service.is_null())
        .then(|| CString::new(unsafe { wide_ptr_to_string(service) }).unwrap_or_default());
    let rc = getaddrinfo_impl(n, s, hints, out);
    if rc == 0 {
        // Replace narrow canonical names with wide copies.
        unsafe {
            let mut p = *out;
            while !p.is_null() {
                let c = core::ptr::read_unaligned(p.add(24) as *const *const c_char);
                if !c.is_null() {
                    let w = crate::winpath::to_wide_nul(&CStr::from_ptr(c).to_string_lossy());
                    let buf = heap_alloc(0, 0, w.len() * 2) as *mut u16;
                    core::ptr::copy_nonoverlapping(w.as_ptr(), buf, w.len());
                    core::ptr::write_unaligned(p.add(24) as *mut *mut u16, buf);
                }
                p = core::ptr::read_unaligned(p.add(40) as *const *mut u8);
            }
        }
    }
    rc
}

extern "win64" fn ws_freeaddrinfo(mut p: *mut u8) {
    while !p.is_null() {
        let next = unsafe { core::ptr::read_unaligned(p.add(40) as *const *mut u8) };
        crate::kernel32::heap_free(0, 0, p as *mut c_void);
        p = next;
    }
}

fn ni_flags_to_linux(f: i32) -> i32 {
    let mut l = 0;
    if f & 0x1 != 0 {
        l |= 4; // NI_NOFQDN
    }
    if f & 0x2 != 0 {
        l |= 1; // NI_NUMERICHOST
    }
    if f & 0x4 != 0 {
        l |= 8; // NI_NAMEREQD
    }
    if f & 0x8 != 0 {
        l |= 2; // NI_NUMERICSERV
    }
    if f & 0x10 != 0 {
        l |= 16; // NI_DGRAM
    }
    l
}

#[allow(clippy::too_many_arguments)]
extern "win64" fn ws_getnameinfo(
    sa: *const u8,
    salen: i32,
    host: *mut c_char,
    hostlen: u32,
    serv: *mut c_char,
    servlen: u32,
    flags: i32,
) -> i32 {
    let a = unsafe { sockaddr_in(sa, salen) };
    let rc = unsafe {
        getnameinfo(
            a.as_ptr(),
            a.len() as u32,
            host,
            hostlen,
            serv,
            servlen,
            ni_flags_to_linux(flags),
        )
    };
    if rc != 0 {
        let e = eai_to_wsa(rc);
        nt::set_last_error(e);
        return e as i32;
    }
    0
}

thread_local! {
    static HOSTENT: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
}

extern "win64" fn ws_gethostbyname(name: *const c_char) -> *mut u8 {
    let h = unsafe { gethostbyname(name) };
    if h.is_null() {
        nt::set_last_error(11001);
        return core::ptr::null_mut();
    }
    unsafe {
        let he = &*h;
        let mut addrs: Vec<Vec<u8>> = Vec::new();
        let mut i = 0;
        while !(*he.addr_list.add(i)).is_null() {
            addrs.push(
                core::slice::from_raw_parts(*he.addr_list.add(i) as *const u8, he.length as usize)
                    .to_vec(),
            );
            i += 1;
        }
        let hname = CStr::from_ptr(he.name).to_bytes_with_nul().to_vec();
        // Layout: hostent(32) | alias list [NULL] | addr list [ptrs.., NULL] | addr bytes | name
        let mut buf = vec![0u8; 32 + 8 + (addrs.len() + 1) * 8 + addrs.len() * 16 + hname.len()];
        let base = buf.as_mut_ptr() as usize;
        let aliases = base + 32;
        let list = aliases + 8;
        let data = list + (addrs.len() + 1) * 8;
        let name_at = data + addrs.len() * 16;
        for (k, a) in addrs.iter().enumerate() {
            core::ptr::copy_nonoverlapping(a.as_ptr(), (data + k * 16) as *mut u8, a.len());
            core::ptr::write_unaligned((list + k * 8) as *mut usize, data + k * 16);
        }
        core::ptr::copy_nonoverlapping(hname.as_ptr(), name_at as *mut u8, hname.len());
        core::ptr::write_unaligned(base as *mut usize, name_at);
        core::ptr::write_unaligned((base + 8) as *mut usize, aliases);
        core::ptr::write_unaligned((base + 16) as *mut i16, af_to_win(he.addrtype) as i16);
        core::ptr::write_unaligned((base + 18) as *mut i16, he.length as i16);
        core::ptr::write_unaligned((base + 24) as *mut usize, list);
        HOSTENT.with(|t| {
            *t.borrow_mut() = buf;
            t.borrow_mut().as_mut_ptr()
        })
    }
}

extern "win64" fn ws_inet_addr(cp: *const c_char) -> u32 {
    let s = unsafe { CStr::from_ptr(cp) }.to_string_lossy();
    match s.trim().parse::<std::net::Ipv4Addr>() {
        Ok(ip) => u32::from_ne_bytes(ip.octets()),
        Err(_) => u32::MAX, // INADDR_NONE
    }
}

thread_local! {
    static NTOA: std::cell::RefCell<[u8; 20]> = const { std::cell::RefCell::new([0u8; 20]) };
}

extern "win64" fn ws_inet_ntoa(addr: u32) -> *const c_char {
    let s = std::net::Ipv4Addr::from(addr.to_ne_bytes()).to_string();
    NTOA.with(|b| {
        let mut b = b.borrow_mut();
        let n = s.len().min(19);
        b[..n].copy_from_slice(&s.as_bytes()[..n]);
        b[n] = 0;
        b.as_ptr() as *const c_char
    })
}

extern "win64" fn ws_inet_pton(af: i32, src: *const c_char, dst: *mut c_void) -> i32 {
    unsafe { inet_pton(af_to_linux(af), src, dst) }
}

extern "win64" fn ws_inet_ntop(
    af: i32,
    src: *const c_void,
    dst: *mut c_char,
    size: usize,
) -> *const c_char {
    unsafe { inet_ntop(af_to_linux(af), src, dst, size as u32) }
}

extern "win64" fn ws_htons(v: u16) -> u16 {
    v.to_be()
}

extern "win64" fn ws_htonl(v: u32) -> u32 {
    v.to_be()
}

extern "win64" fn ws_null_ptr() -> usize {
    0
}

pub fn resolve(name: &str) -> Option<usize> {
    Some(match name {
        "WSAStartup" => a!(wsa_startup),
        "WSACleanup" => a!(wsa_cleanup),
        "WSAGetLastError" => a!(wsa_get_last_error),
        "WSASetLastError" => a!(wsa_set_last_error),
        "socket" => a!(ws_socket),
        "WSASocketA" | "WSASocketW" => a!(wsa_socket),
        "closesocket" => a!(ws_closesocket),
        "bind" => a!(ws_bind),
        "connect" | "WSAConnect" => a!(ws_connect),
        "listen" => a!(ws_listen),
        "accept" | "WSAAccept" => a!(ws_accept),
        "send" => a!(ws_send),
        "recv" => a!(ws_recv),
        "sendto" => a!(ws_sendto),
        "recvfrom" => a!(ws_recvfrom),
        "shutdown" => a!(ws_shutdown),
        "getsockname" => a!(ws_getsockname),
        "getpeername" => a!(ws_getpeername),
        "setsockopt" => a!(ws_setsockopt),
        "getsockopt" => a!(ws_getsockopt),
        "ioctlsocket" => a!(ws_ioctlsocket),
        "select" => a!(ws_select),
        "__WSAFDIsSet" => a!(ws_fd_is_set),
        "WSAPoll" => a!(wsa_poll),
        "WSASend" => a!(wsa_send),
        "WSARecv" => a!(wsa_recv),
        "gethostname" => a!(ws_gethostname),
        "GetHostNameW" => a!(ws_get_host_name_w),
        "getaddrinfo" => a!(ws_getaddrinfo),
        "GetAddrInfoW" => a!(ws_getaddrinfo_w),
        "freeaddrinfo" | "FreeAddrInfoW" => a!(ws_freeaddrinfo),
        "getnameinfo" => a!(ws_getnameinfo),
        "gethostbyname" => a!(ws_gethostbyname),
        "inet_addr" => a!(ws_inet_addr),
        "inet_ntoa" => a!(ws_inet_ntoa),
        "inet_pton" | "InetPtonA" => a!(ws_inet_pton),
        "inet_ntop" | "InetNtopA" => a!(ws_inet_ntop),
        "htons" | "ntohs" => a!(ws_htons),
        "htonl" | "ntohl" => a!(ws_htonl),
        "getservbyname" | "getservbyport" | "getprotobyname" | "getprotobynumber"
        | "gethostbyaddr" => a!(ws_null_ptr),
        _ => return None,
    })
}

/// The classic Winsock export ordinals (shared by ws2_32.dll and wsock32.dll); many
/// Windows programs import WSAStartup/WSACleanup by number.
pub fn ordinal_name(ordinal: u16) -> Option<&'static str> {
    Some(match ordinal {
        1 => "accept",
        2 => "bind",
        3 => "closesocket",
        4 => "connect",
        5 => "getpeername",
        6 => "getsockname",
        7 => "getsockopt",
        8 => "htonl",
        9 => "htons",
        10 => "ioctlsocket",
        11 => "inet_addr",
        12 => "inet_ntoa",
        13 => "listen",
        14 => "ntohl",
        15 => "ntohs",
        16 => "recv",
        17 => "recvfrom",
        18 => "select",
        19 => "send",
        20 => "sendto",
        21 => "setsockopt",
        22 => "shutdown",
        23 => "socket",
        51 => "gethostbyaddr",
        52 => "gethostbyname",
        53 => "getprotobyname",
        54 => "getprotobynumber",
        55 => "getservbyname",
        56 => "getservbyport",
        57 => "gethostname",
        111 => "WSAGetLastError",
        112 => "WSASetLastError",
        115 => "WSAStartup",
        116 => "WSACleanup",
        151 => "__WSAFDIsSet",
        _ => return None,
    })
}
