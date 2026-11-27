//! printf / scanf formatting with Microsoft C runtime semantics (`long` is 32-bit,
//! `%I64d`, `%S` = string of the other width, ...). Arguments come from a Win64
//! `va_list`, which is simply a pointer to consecutive 8-byte slots.

use std::os::raw::c_char;

pub struct VaList {
    p: *const u64,
}

impl VaList {
    pub fn new(p: *const u64) -> Self {
        VaList { p }
    }

    pub unsafe fn next(&mut self) -> u64 {
        let v = core::ptr::read_unaligned(self.p);
        self.p = self.p.add(1);
        v
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Flavor {
    /// msvcrt.dll: three-digit exponents (1.000000e+000)
    Msvcrt,
    /// ucrtbase.dll / C99: two-digit exponents (1.000000e+00)
    Ucrt,
}

#[derive(Default, Clone, Copy)]
struct Spec {
    left: bool,
    plus: bool,
    space: bool,
    alt: bool,
    zero: bool,
    width: usize,
    prec: Option<usize>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Len {
    Default,
    HH,
    H,
    L,
    LL,
    Size,
    I32,
    Wide,
    LongDouble,
}

fn pad(out: &mut Vec<u8>, body: &[u8], prefix: &[u8], spec: &Spec, numeric: bool) {
    let len = body.len() + prefix.len();
    if spec.width <= len {
        out.extend_from_slice(prefix);
        out.extend_from_slice(body);
        return;
    }
    let fill = spec.width - len;
    if spec.left {
        out.extend_from_slice(prefix);
        out.extend_from_slice(body);
        out.extend(std::iter::repeat(b' ').take(fill));
    } else if spec.zero && numeric {
        out.extend_from_slice(prefix);
        out.extend(std::iter::repeat(b'0').take(fill));
        out.extend_from_slice(body);
    } else {
        out.extend(std::iter::repeat(b' ').take(fill));
        out.extend_from_slice(prefix);
        out.extend_from_slice(body);
    }
}

fn int_arg(raw: u64, len: Len, signed: bool) -> (bool, u64) {
    let v = raw;
    let (neg, mag) = match (len, signed) {
        (Len::HH, true) => ((v as i8) < 0, (v as i8).unsigned_abs() as u64),
        (Len::HH, false) => (false, v as u8 as u64),
        (Len::H, true) => ((v as i16) < 0, (v as i16).unsigned_abs() as u64),
        (Len::H, false) => (false, v as u16 as u64),
        (Len::Default | Len::L | Len::I32 | Len::Wide, true) => {
            ((v as i32) < 0, (v as i32).unsigned_abs() as u64)
        }
        (Len::Default | Len::L | Len::I32 | Len::Wide, false) => (false, v as u32 as u64),
        (_, true) => ((v as i64) < 0, (v as i64).unsigned_abs()),
        (_, false) => (false, v),
    };
    (neg, mag)
}

fn format_int(out: &mut Vec<u8>, conv: u8, raw: u64, len: Len, spec: &Spec) {
    let signed = conv == b'd' || conv == b'i';
    let (neg, mag) = int_arg(raw, len, signed);
    let mut digits = match conv {
        b'o' => format!("{:o}", mag),
        b'x' => format!("{:x}", mag),
        b'X' => format!("{:X}", mag),
        _ => mag.to_string(),
    };
    if let Some(p) = spec.prec {
        if p == 0 && mag == 0 {
            digits.clear();
        }
        while digits.len() < p {
            digits.insert(0, '0');
        }
    }
    let mut prefix = String::new();
    if signed {
        if neg {
            prefix.push('-');
        } else if spec.plus {
            prefix.push('+');
        } else if spec.space {
            prefix.push(' ');
        }
    }
    if spec.alt && mag != 0 {
        match conv {
            b'x' => prefix.push_str("0x"),
            b'X' => prefix.push_str("0X"),
            b'o' if !digits.starts_with('0') => digits.insert(0, '0'),
            _ => {}
        }
    }
    let mut s = *spec;
    if spec.prec.is_some() {
        s.zero = false;
    }
    pad(out, digits.as_bytes(), prefix.as_bytes(), &s, true);
}

fn exp_form(v: f64, prec: usize, upper: bool, flavor: Flavor) -> String {
    let s = format!("{:.*e}", prec, v);
    let (mant, exp) = s.split_once('e').unwrap_or((&s, "0"));
    let e: i32 = exp.parse().unwrap_or(0);
    let digits = if flavor == Flavor::Msvcrt { 3 } else { 2 };
    let es = format!(
        "{}{}{:0width$}",
        if upper { 'E' } else { 'e' },
        if e < 0 { '-' } else { '+' },
        e.abs(),
        width = digits
    );
    format!("{}{}", mant, es)
}

fn strip_zeros(s: &str) -> String {
    let (num, exp) = match s.find(['e', 'E']) {
        Some(i) => (&s[..i], &s[i..]),
        None => (s, ""),
    };
    let num = if num.contains('.') {
        num.trim_end_matches('0').trim_end_matches('.')
    } else {
        num
    };
    format!("{}{}", num, exp)
}

fn format_float(out: &mut Vec<u8>, conv: u8, v: f64, spec: &Spec, flavor: Flavor) {
    let upper = conv.is_ascii_uppercase();
    let neg = v.is_sign_negative() && !(v == 0.0 && !v.is_sign_negative());
    let a = v.abs();
    let body = if a.is_infinite() {
        if upper {
            "INF".to_string()
        } else {
            "inf".to_string()
        }
    } else if a.is_nan() {
        if upper {
            "NAN".to_string()
        } else {
            "nan".to_string()
        }
    } else {
        let p = spec.prec.unwrap_or(6);
        match conv {
            b'f' | b'F' => {
                let mut s = format!("{:.*}", p, a);
                if spec.alt && p == 0 {
                    s.push('.');
                }
                s
            }
            b'e' | b'E' => exp_form(a, p, upper, flavor),
            b'g' | b'G' => {
                let p = if p == 0 { 1 } else { p };
                let probe = format!("{:.*e}", p - 1, a);
                let x: i32 = probe
                    .split_once('e')
                    .map(|(_, e)| e.parse().unwrap_or(0))
                    .unwrap_or(0);
                let s = if a == 0.0 || (x >= -4 && (x as i64) < p as i64) {
                    let fp = (p as i64 - 1 - x as i64).max(0) as usize;
                    format!("{:.*}", fp, a)
                } else {
                    exp_form(a, p - 1, upper, flavor)
                };
                if spec.alt {
                    s
                } else {
                    strip_zeros(&s)
                }
            }
            _ => {
                // %a: hexadecimal floating point
                let bits = a.to_bits();
                let exp = ((bits >> 52) & 0x7FF) as i64;
                let mant = bits & ((1u64 << 52) - 1);
                let (lead, e) = if exp == 0 {
                    (0, if mant == 0 { 0 } else { -1022 })
                } else {
                    (1, exp - 1023)
                };
                let mut hex = format!("{:013x}", mant);
                match spec.prec {
                    Some(p) => hex.truncate(p),
                    None => {
                        while hex.ends_with('0') {
                            hex.pop();
                        }
                    }
                }
                let s = format!(
                    "0x{}{}{}p{:+}",
                    lead,
                    if hex.is_empty() { "" } else { "." },
                    hex,
                    e
                );
                if upper {
                    s.to_uppercase()
                } else {
                    s
                }
            }
        }
    };
    let prefix = if neg {
        "-"
    } else if spec.plus {
        "+"
    } else if spec.space {
        " "
    } else {
        ""
    };
    let numeric = a.is_finite();
    pad(out, body.as_bytes(), prefix.as_bytes(), spec, numeric);
}

unsafe fn narrow_str(p: *const u8) -> Vec<u8> {
    if p.is_null() {
        return b"(null)".to_vec();
    }
    std::ffi::CStr::from_ptr(p as *const c_char)
        .to_bytes()
        .to_vec()
}

unsafe fn wide_str(p: *const u16, max_units: Option<usize>) -> Vec<u8> {
    if p.is_null() {
        return b"(null)".to_vec();
    }
    let mut n = 0;
    while *p.add(n) != 0 && max_units.map_or(true, |m| n < m) {
        n += 1;
    }
    String::from_utf16_lossy(core::slice::from_raw_parts(p, n)).into_bytes()
}

/// Core formatter. `wide_fn` selects what plain `%s`/`%c` mean (wide in wprintf).
pub unsafe fn format_bytes(
    fmt: &[u8],
    args: &mut VaList,
    wide_fn: bool,
    flavor: Flavor,
) -> Vec<u8> {
    let mut out = Vec::with_capacity(fmt.len() + 16);
    let mut i = 0;
    while i < fmt.len() {
        let c = fmt[i];
        i += 1;
        if c != b'%' {
            out.push(c);
            continue;
        }
        if i < fmt.len() && fmt[i] == b'%' {
            out.push(b'%');
            i += 1;
            continue;
        }
        let mut spec = Spec::default();
        while i < fmt.len() {
            match fmt[i] {
                b'-' => spec.left = true,
                b'+' => spec.plus = true,
                b' ' => spec.space = true,
                b'#' => spec.alt = true,
                b'0' => spec.zero = true,
                _ => break,
            }
            i += 1;
        }
        if i < fmt.len() && fmt[i] == b'*' {
            let w = args.next() as i32;
            if w < 0 {
                spec.left = true;
            }
            spec.width = w.unsigned_abs() as usize;
            i += 1;
        } else {
            while i < fmt.len() && fmt[i].is_ascii_digit() {
                spec.width = spec.width * 10 + (fmt[i] - b'0') as usize;
                i += 1;
            }
        }
        if i < fmt.len() && fmt[i] == b'.' {
            i += 1;
            if i < fmt.len() && fmt[i] == b'*' {
                let p = args.next() as i32;
                spec.prec = if p < 0 { None } else { Some(p as usize) };
                i += 1;
            } else {
                let mut p = 0;
                while i < fmt.len() && fmt[i].is_ascii_digit() {
                    p = p * 10 + (fmt[i] - b'0') as usize;
                    i += 1;
                }
                spec.prec = Some(p);
            }
        }
        let mut len = Len::Default;
        let rest = &fmt[i..];
        let (l, skip) = if rest.starts_with(b"hh") {
            (Len::HH, 2)
        } else if rest.starts_with(b"h") {
            (Len::H, 1)
        } else if rest.starts_with(b"ll") {
            (Len::LL, 2)
        } else if rest.starts_with(b"l") {
            (Len::L, 1)
        } else if rest.starts_with(b"I64") {
            (Len::LL, 3)
        } else if rest.starts_with(b"I32") {
            (Len::I32, 3)
        } else if rest.starts_with(b"I")
            || rest.starts_with(b"z")
            || rest.starts_with(b"j")
            || rest.starts_with(b"t")
        {
            (Len::Size, 1)
        } else if rest.starts_with(b"L") {
            (Len::LongDouble, 1)
        } else if rest.starts_with(b"w") {
            (Len::Wide, 1)
        } else {
            (Len::Default, 0)
        };
        if skip > 0 {
            len = l;
            i += skip;
        }
        if i >= fmt.len() {
            break;
        }
        let conv = fmt[i];
        i += 1;
        match conv {
            b'd' | b'i' | b'u' | b'o' | b'x' | b'X' => {
                let v = args.next();
                let l = if len == Len::LongDouble { Len::LL } else { len };
                format_int(&mut out, conv, v, l, &spec);
            }
            b'p' => {
                let v = args.next();
                let s = format!("{:016X}", v);
                pad(&mut out, s.as_bytes(), b"", &spec, false);
            }
            b'f' | b'F' | b'e' | b'E' | b'g' | b'G' | b'a' | b'A' => {
                let v = f64::from_bits(args.next());
                format_float(&mut out, conv, v, &spec, flavor);
            }
            b'c' | b'C' => {
                let v = args.next();
                let wide = match len {
                    Len::L | Len::Wide => true,
                    Len::H => false,
                    _ => (conv == b'c') == wide_fn,
                };
                let body = if wide {
                    char::from_u32(v as u16 as u32)
                        .unwrap_or('?')
                        .to_string()
                        .into_bytes()
                } else {
                    vec![v as u8]
                };
                pad(&mut out, &body, b"", &spec, false);
            }
            b's' | b'S' => {
                let p = args.next();
                let wide = match len {
                    Len::L | Len::Wide => true,
                    Len::H => false,
                    _ => (conv == b's') == wide_fn,
                };
                let mut body = if wide {
                    wide_str(p as *const u16, spec.prec)
                } else {
                    narrow_str(p as *const u8)
                };
                if let Some(pr) = spec.prec {
                    if !wide && body.len() > pr {
                        body.truncate(pr);
                    }
                }
                pad(&mut out, &body, b"", &spec, false);
            }
            b'n' => {
                // %n is disabled by default in Microsoft's runtimes; consume the argument.
                let _ = args.next();
            }
            other => {
                out.push(b'%');
                out.push(other);
            }
        }
    }
    out
}

pub unsafe fn format_c(fmt: *const u8, args: &mut VaList, flavor: Flavor) -> Vec<u8> {
    if fmt.is_null() {
        return Vec::new();
    }
    let f = std::ffi::CStr::from_ptr(fmt as *const c_char).to_bytes();
    format_bytes(f, args, false, flavor)
}

pub unsafe fn format_w(fmt: *const u16, args: &mut VaList, flavor: Flavor) -> Vec<u8> {
    if fmt.is_null() {
        return Vec::new();
    }
    let f = wide_str(fmt, None);
    format_bytes(&f, args, true, flavor)
}

// ---------------------------------------------------------------------------
// scanf
// ---------------------------------------------------------------------------

pub trait ByteSource {
    fn peek(&mut self) -> Option<u8>;
    fn bump(&mut self);
}

pub struct StrSource<'a> {
    pub data: &'a [u8],
    pub pos: usize,
}

impl ByteSource for StrSource<'_> {
    fn peek(&mut self) -> Option<u8> {
        self.data.get(self.pos).copied()
    }
    fn bump(&mut self) {
        self.pos += 1;
    }
}

fn skip_ws(src: &mut dyn ByteSource) {
    while let Some(c) = src.peek() {
        if c.is_ascii_whitespace() {
            src.bump();
        } else {
            break;
        }
    }
}

fn take_while(
    src: &mut dyn ByteSource,
    max: usize,
    mut ok: impl FnMut(u8, &[u8]) -> bool,
) -> Vec<u8> {
    let mut v = Vec::new();
    while v.len() < max {
        match src.peek() {
            Some(c) if ok(c, &v) => {
                v.push(c);
                src.bump();
            }
            _ => break,
        }
    }
    v
}

unsafe fn store_int(p: u64, len: Len, v: i64) {
    match len {
        Len::HH => *(p as *mut i8) = v as i8,
        Len::H => *(p as *mut i16) = v as i16,
        Len::LL | Len::Size | Len::LongDouble => *(p as *mut i64) = v,
        _ => *(p as *mut i32) = v as i32,
    }
}

/// Returns the number of assigned fields, or -1 (EOF) if input ended before the first.
pub unsafe fn scan(src: &mut dyn ByteSource, fmt: &[u8], args: &mut VaList) -> i32 {
    let mut assigned = 0;
    let mut consumed_any = false;
    let mut i = 0;
    while i < fmt.len() {
        let c = fmt[i];
        if c.is_ascii_whitespace() {
            skip_ws(src);
            i += 1;
            continue;
        }
        if c != b'%' {
            if src.peek() != Some(c) {
                break;
            }
            src.bump();
            i += 1;
            continue;
        }
        i += 1;
        if i < fmt.len() && fmt[i] == b'%' {
            skip_ws(src);
            if src.peek() != Some(b'%') {
                break;
            }
            src.bump();
            i += 1;
            continue;
        }
        let suppress = i < fmt.len() && fmt[i] == b'*';
        if suppress {
            i += 1;
        }
        let mut width = 0usize;
        while i < fmt.len() && fmt[i].is_ascii_digit() {
            width = width * 10 + (fmt[i] - b'0') as usize;
            i += 1;
        }
        let max = if width == 0 { usize::MAX } else { width };
        let rest = &fmt[i..];
        let (len, skip) = if rest.starts_with(b"hh") {
            (Len::HH, 2)
        } else if rest.starts_with(b"h") {
            (Len::H, 1)
        } else if rest.starts_with(b"ll") || rest.starts_with(b"I64") {
            (Len::LL, if rest[0] == b'I' { 3 } else { 2 })
        } else if rest.starts_with(b"l") {
            (Len::L, 1)
        } else if rest.starts_with(b"L") {
            (Len::LongDouble, 1)
        } else if rest.starts_with(b"z") || rest.starts_with(b"I") {
            (Len::Size, 1)
        } else {
            (Len::Default, 0)
        };
        i += skip;
        if i >= fmt.len() {
            break;
        }
        let conv = fmt[i];
        i += 1;
        match conv {
            b'd' | b'i' | b'u' | b'x' | b'X' | b'o' | b'p' => {
                skip_ws(src);
                let radix = match conv {
                    b'x' | b'X' | b'p' => 16,
                    b'o' => 8,
                    b'i' => 0,
                    _ => 10,
                };
                let text = take_while(src, max, |ch, sofar| {
                    let first = sofar.is_empty()
                        || (sofar.len() == 1 && (sofar[0] == b'-' || sofar[0] == b'+'));
                    (first && (ch == b'-' || ch == b'+') && sofar.is_empty())
                        || ch.is_ascii_hexdigit()
                        || ((ch == b'x' || ch == b'X') && sofar.ends_with(b"0"))
                });
                if text.is_empty() {
                    if src.peek().is_none() && !consumed_any {
                        return -1;
                    }
                    break;
                }
                consumed_any = true;
                let s = String::from_utf8_lossy(&text).to_string();
                let (neg, body) = match s.strip_prefix('-') {
                    Some(b) => (true, b.to_string()),
                    None => (false, s.trim_start_matches('+').to_string()),
                };
                let (r, digits) = if radix == 0 {
                    if let Some(h) = body.strip_prefix("0x").or_else(|| body.strip_prefix("0X")) {
                        (16, h.to_string())
                    } else if body.len() > 1 && body.starts_with('0') {
                        (8, body[1..].to_string())
                    } else {
                        (10, body.clone())
                    }
                } else if radix == 16 {
                    (
                        16,
                        body.trim_start_matches("0x")
                            .trim_start_matches("0X")
                            .to_string(),
                    )
                } else {
                    (radix, body.clone())
                };
                let mag = u64::from_str_radix(&digits, r).unwrap_or(0);
                let v = if neg {
                    (mag as i64).wrapping_neg()
                } else {
                    mag as i64
                };
                if !suppress {
                    let p = args.next();
                    if conv == b'p' {
                        *(p as *mut u64) = v as u64;
                    } else {
                        store_int(p, len, v);
                    }
                    assigned += 1;
                }
            }
            b'f' | b'e' | b'g' | b'E' | b'G' | b'a' => {
                skip_ws(src);
                let text = take_while(src, max, |ch, sofar| {
                    ch.is_ascii_digit()
                        || ch == b'.'
                        || ((ch == b'-' || ch == b'+')
                            && (sofar.is_empty() || sofar.ends_with(b"e") || sofar.ends_with(b"E")))
                        || ((ch == b'e' || ch == b'E') && !sofar.is_empty())
                });
                if text.is_empty() {
                    if src.peek().is_none() && !consumed_any {
                        return -1;
                    }
                    break;
                }
                consumed_any = true;
                let v: f64 = String::from_utf8_lossy(&text).parse().unwrap_or(0.0);
                if !suppress {
                    let p = args.next();
                    match len {
                        Len::L | Len::LL | Len::LongDouble => *(p as *mut f64) = v,
                        _ => *(p as *mut f32) = v as f32,
                    }
                    assigned += 1;
                }
            }
            b's' => {
                skip_ws(src);
                let text = take_while(src, max, |ch, _| !ch.is_ascii_whitespace());
                if text.is_empty() {
                    if !consumed_any {
                        return -1;
                    }
                    break;
                }
                consumed_any = true;
                if !suppress {
                    let p = args.next() as *mut u8;
                    if len == Len::L {
                        let w: Vec<u16> = String::from_utf8_lossy(&text).encode_utf16().collect();
                        core::ptr::copy_nonoverlapping(w.as_ptr(), p as *mut u16, w.len());
                        *(p as *mut u16).add(w.len()) = 0;
                    } else {
                        core::ptr::copy_nonoverlapping(text.as_ptr(), p, text.len());
                        *p.add(text.len()) = 0;
                    }
                    assigned += 1;
                }
            }
            b'c' => {
                let n = if width == 0 { 1 } else { width };
                let text = take_while(src, n, |_, _| true);
                if text.len() < n {
                    if !consumed_any {
                        return -1;
                    }
                    break;
                }
                consumed_any = true;
                if !suppress {
                    let p = args.next() as *mut u8;
                    core::ptr::copy_nonoverlapping(text.as_ptr(), p, text.len());
                    assigned += 1;
                }
            }
            b'[' => {
                let mut negate = false;
                if i < fmt.len() && fmt[i] == b'^' {
                    negate = true;
                    i += 1;
                }
                let start = i;
                if i < fmt.len() && fmt[i] == b']' {
                    i += 1;
                }
                while i < fmt.len() && fmt[i] != b']' {
                    i += 1;
                }
                let set: Vec<u8> = fmt[start..i].to_vec();
                i += 1;
                let in_set = |ch: u8| {
                    let mut k = 0;
                    let mut hit = false;
                    while k < set.len() {
                        if k + 2 < set.len() && set[k + 1] == b'-' {
                            if ch >= set[k] && ch <= set[k + 2] {
                                hit = true;
                            }
                            k += 3;
                        } else {
                            if ch == set[k] {
                                hit = true;
                            }
                            k += 1;
                        }
                    }
                    hit != negate
                };
                let text = take_while(src, max, |ch, _| in_set(ch));
                if text.is_empty() {
                    break;
                }
                consumed_any = true;
                if !suppress {
                    let p = args.next() as *mut u8;
                    core::ptr::copy_nonoverlapping(text.as_ptr(), p, text.len());
                    *p.add(text.len()) = 0;
                    assigned += 1;
                }
            }
            b'n' => {
                if !suppress {
                    let _ = args.next();
                }
            }
            _ => break,
        }
    }
    assigned
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(fmt: &str, args: &[u64]) -> String {
        let mut va = VaList::new(args.as_ptr());
        String::from_utf8(unsafe { format_bytes(fmt.as_bytes(), &mut va, false, Flavor::Ucrt) })
            .unwrap()
    }

    #[test]
    fn integers() {
        assert_eq!(
            f("%d|%5d|%-5d|%05d", &[42, 42, 42, (-42i64) as u64]),
            "42|   42|42   |-0042"
        );
        assert_eq!(f("%x %X %#x %o", &[255, 255, 255, 8]), "ff FF 0xff 10");
        assert_eq!(
            f("%ld %lld %I64u", &[u32::MAX as u64, u64::MAX, u64::MAX]),
            "-1 -1 18446744073709551615"
        );
        assert_eq!(f("%.3d %u", &[7, (-1i32) as u32 as u64]), "007 4294967295");
    }

    #[test]
    fn floats() {
        let b = |v: f64| v.to_bits();
        assert_eq!(
            f("%f %.2f %8.3f", &[b(3.5), b(2.375), b(-1.0)]),
            "3.500000 2.38   -1.000"
        );
        assert_eq!(
            f("%e %G %g %g", &[b(1500.0), b(0.0001), b(100000.0), b(1e-5)]),
            "1.500000e+03 0.0001 100000 1e-05"
        );
    }

    #[test]
    fn strings() {
        let s = b"hi\0";
        assert_eq!(
            f(
                "[%s] [%5s] [%-4s] [%.1s] [%c]",
                &[
                    s.as_ptr() as u64,
                    s.as_ptr() as u64,
                    s.as_ptr() as u64,
                    s.as_ptr() as u64,
                    b'z' as u64
                ]
            ),
            "[hi] [   hi] [hi  ] [h] [z]"
        );
    }

    #[test]
    fn scanning() {
        let mut a: i32 = 0;
        let mut d: f64 = 0.0;
        let mut word = [0u8; 16];
        let args = [
            &mut a as *mut i32 as u64,
            &mut d as *mut f64 as u64,
            word.as_mut_ptr() as u64,
        ];
        let mut va = VaList::new(args.as_ptr());
        let mut src = StrSource {
            data: b"  -12 3.5 seal",
            pos: 0,
        };
        let n = unsafe { scan(&mut src, b"%d %lf %s", &mut va) };
        assert_eq!((n, a, d), (3, -12, 3.5));
        assert_eq!(&word[..5], b"seal\0");
    }
}
