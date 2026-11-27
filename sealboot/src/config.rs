//! Fixed-capacity `#![no_std]` parser for `\EFI\SealBoot\sealboot.conf`.

pub const MAX_ENTRIES: usize = 8;
pub const MAX_STR: usize = 160;

#[derive(Clone, Copy)]
pub struct FixedStr {
    buf: [u8; MAX_STR],
    len: usize,
}

impl FixedStr {
    pub const fn empty() -> Self {
        Self {
            buf: [0; MAX_STR],
            len: 0,
        }
    }

    pub fn from_str(s: &str) -> Self {
        let mut out = Self::empty();
        out.set(s);
        out
    }

    pub fn set(&mut self, s: &str) {
        let bytes = s.as_bytes();
        let n = bytes.len().min(MAX_STR);
        self.buf[..n].copy_from_slice(&bytes[..n]);
        self.len = n;
    }

    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.buf[..self.len]).unwrap_or("")
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    EfiImage, // Linux EFI Stub kernel OR Windows bootmgfw.efi OR GRUB
    Reboot,
    Shutdown,
}

#[derive(Clone, Copy)]
pub struct BootEntry {
    pub title: FixedStr,
    pub path: FixedStr,
    pub options: FixedStr,
    pub kind: EntryKind,
}

impl BootEntry {
    pub const fn empty() -> Self {
        Self {
            title: FixedStr::empty(),
            path: FixedStr::empty(),
            options: FixedStr::empty(),
            kind: EntryKind::EfiImage,
        }
    }

    pub fn image(title: &str, path: &str, options: &str) -> Self {
        Self {
            title: FixedStr::from_str(title),
            path: FixedStr::from_str(path),
            options: FixedStr::from_str(options),
            kind: EntryKind::EfiImage,
        }
    }
}

pub struct BootConfig {
    pub timeout_secs: u32,
    pub entries: [BootEntry; MAX_ENTRIES],
    pub count: usize,
}

impl BootConfig {
    pub const fn new() -> Self {
        Self {
            timeout_secs: 5,
            entries: [BootEntry::empty(); MAX_ENTRIES],
            count: 0,
        }
    }

    pub fn push(&mut self, entry: BootEntry) {
        if self.count < MAX_ENTRIES {
            self.entries[self.count] = entry;
            self.count += 1;
        }
    }

    pub fn parse_into(&mut self, text: &str) {
        let mut cur: Option<BootEntry> = None;

        for raw_line in text.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if line == "[entry]" {
                if let Some(e) = cur.take() {
                    if !e.title.is_empty() && !e.path.is_empty() {
                        self.push(e);
                    }
                }
                cur = Some(BootEntry::empty());
                continue;
            }

            if let Some((k, v)) = split_kv(line) {
                if let Some(ref mut e) = cur {
                    match k {
                        "title" => e.title.set(v),
                        "path" | "linux" | "efi" => e.path.set(v),
                        "options" | "cmdline" => e.options.set(v),
                        _ => {}
                    }
                } else if k == "timeout" {
                    if let Some(t) = parse_u32(v) {
                        self.timeout_secs = t;
                    }
                }
            }
        }

        if let Some(e) = cur {
            if !e.title.is_empty() && !e.path.is_empty() {
                self.push(e);
            }
        }
    }
}

fn split_kv(line: &str) -> Option<(&str, &str)> {
    let bytes = line.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'=' {
            return Some((line[..i].trim(), line[i + 1..].trim()));
        }
    }
    None
}

fn parse_u32(s: &str) -> Option<u32> {
    let mut val = 0u32;
    let mut any = false;
    for b in s.bytes() {
        if b.is_ascii_digit() {
            any = true;
            val = val.saturating_mul(10).saturating_add((b - b'0') as u32);
        } else {
            return None;
        }
    }
    if any {
        Some(val)
    } else {
        None
    }
}
