//! Raw ISO/IMG block writer with live MB/s progress bar and SHA-256 readback verification.

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::time::Instant;

use crate::devices;
use crate::sha256::{self, Sha256};

const CHUNK_SIZE: usize = 4 * 1024 * 1024; // 4 MiB aligned writes
/// Raw disk writes must be whole sectors; 4096 covers both 512-byte and 4K-sector drives.
const SECTOR: usize = 4096;

fn print_progress(done: u64, total: u64, start: Instant) {
    let pct = if total > 0 {
        (done as f64 * 100.0) / (total as f64)
    } else {
        100.0
    };
    let secs = start.elapsed().as_secs_f64().max(0.001);
    let mb_s = (done as f64 / (1024.0 * 1024.0)) / secs;
    let filled = ((pct / 100.0) * 28.0).round() as usize;
    let bar: String = (0..28)
        .map(|i| if i < filled { '#' } else { '-' })
        .collect();
    print!(
        "\r  [{}] {:5.1}%  {:.1} / {:.1} MiB  ({:.1} MiB/s)   ",
        bar,
        pct,
        done as f64 / (1024.0 * 1024.0),
        total as f64 / (1024.0 * 1024.0),
        mb_s
    );
    let _ = io::stdout().flush();
}

/// Reads up to `buf.len()` bytes, retrying short reads, so every chunk but the last is full.
fn read_full(src: &mut File, buf: &mut [u8]) -> io::Result<usize> {
    let mut got = 0;
    while got < buf.len() {
        match src.read(&mut buf[got..])? {
            0 => break,
            n => got += n,
        }
    }
    Ok(got)
}

/// Zero-pads `buf[..n]` up to a whole number of sectors and returns the padded length.
fn pad_to_sector(buf: &mut [u8], n: usize) -> usize {
    let aligned = n.div_ceil(SECTOR) * SECTOR;
    buf[n..aligned].fill(0);
    aligned
}

pub fn write_image(
    image_path: &Path,
    device_path: &str,
    verify: bool,
    allow_non_removable: bool,
    dry_run: bool,
) -> Result<(), String> {
    let meta = std::fs::metadata(image_path)
        .map_err(|e| format!("cannot read image '{}': {}", image_path.display(), e))?;
    if !meta.is_file() {
        return Err(format!("'{}' is not a regular file", image_path.display()));
    }
    let total_bytes = meta.len();
    if total_bytes == 0 {
        return Err("image file is empty (0 bytes)".into());
    }

    if !allow_non_removable && !dry_run && !devices::is_device_removable(device_path) {
        return Err(format!(
            "REFUSED: '{}' is NOT detected as a removable USB drive! \
             (Pass --allow-non-removable only if writing to a test file or explicit disk.)",
            device_path
        ));
    }

    // Fail fast if a detected USB drive is smaller than the image
    if !dry_run {
        if let Some(usb) = devices::list_usb_devices()
            .into_iter()
            .find(|d| d.path.eq_ignore_ascii_case(device_path))
        {
            if usb.size_bytes > 0 && usb.size_bytes < total_bytes {
                return Err(format!(
                    "target USB '{}' ({}) is smaller than image ({:.1} MiB)",
                    device_path,
                    usb.size_human(),
                    total_bytes as f64 / (1024.0 * 1024.0)
                ));
            }
        }
    }

    println!(
        "==> [sealflash] Image:  {} ({:.1} MiB)",
        image_path.display(),
        total_bytes as f64 / (1024.0 * 1024.0)
    );
    println!("==> [sealflash] Target: {}", device_path);

    if dry_run {
        println!("[dry-run] unmount partitions on {}", device_path);
        println!(
            "[dry-run] stream {} bytes in 4 MiB chunks -> {} (first 4 MiB last) + fsync",
            total_bytes, device_path
        );
        if verify {
            println!(
                "[dry-run] read back {} bytes from {} and verify SHA-256",
                total_bytes, device_path
            );
        }
        return Ok(());
    }

    devices::prepare_device_for_write(device_path)?;

    let mut src = File::open(image_path)
        .map_err(|e| format!("failed opening {}: {}", image_path.display(), e))?;

    let mut dst = OpenOptions::new()
        .write(true)
        .create(allow_non_removable)
        .open(device_path)
        .map_err(|e| {
            format!(
                "failed opening '{}' for raw write (run as root / Administrator): {}",
                device_path, e
            )
        })?;
    let write_err = |e: io::Error| format!("write error on {}: {}", device_path, e);

    let mut hasher = Sha256::new();
    let start = Instant::now();
    println!("==> [sealflash] Flashing image...");

    // The first chunk holds the partition table. It is written last, so the drive has no
    // readable partitions while flashing: the OS cannot mount (and then lock) part of it
    // halfway through, which is what makes raw writes fail on Windows.
    let mut head = vec![0u8; CHUNK_SIZE];
    let head_len = read_full(&mut src, &mut head).map_err(|e| format!("read error: {}", e))?;
    hasher.update(&head[..head_len]);
    let mut written = head_len as u64;

    if head_len == CHUNK_SIZE {
        dst.seek(SeekFrom::Start(CHUNK_SIZE as u64))
            .map_err(write_err)?;
        let mut buf = vec![0u8; CHUNK_SIZE];
        loop {
            let n = read_full(&mut src, &mut buf).map_err(|e| format!("read error: {}", e))?;
            if n == 0 {
                break;
            }
            let write_len = pad_to_sector(&mut buf, n);
            dst.write_all(&buf[..write_len]).map_err(write_err)?;
            hasher.update(&buf[..n]);
            written += n as u64;
            print_progress(written, total_bytes, start);
        }
        dst.seek(SeekFrom::Start(0)).map_err(write_err)?;
    }
    let head_write = pad_to_sector(&mut head, head_len);
    dst.write_all(&head[..head_write]).map_err(write_err)?;
    if head_len < CHUNK_SIZE {
        print_progress(written, total_bytes, start); // small image: the loop never ran
    }
    println!();

    println!("==> [sealflash] Flushing buffers (sync)...");
    dst.sync_all()
        .map_err(|e| format!("sync failed on {}: {}", device_path, e))?;
    drop(dst);

    let src_hash = hasher.finalize_hex();
    println!("  Source SHA-256: {}", src_hash);

    if verify {
        println!(
            "==> [sealflash] Verifying written bytes on {}...",
            device_path
        );
        let mut dev_in = File::open(device_path)
            .map_err(|e| format!("failed reopening {} for verification: {}", device_path, e))?;
        let dev_hash = sha256::hash_device_prefix(&mut dev_in, total_bytes)
            .map_err(|e| format!("verification read failed: {}", e))?;
        println!("  USB    SHA-256: {}", dev_hash);
        if src_hash != dev_hash {
            return Err(
                "SHA-256 MISMATCH! USB write may be corrupted - re-flash or try another drive."
                    .into(),
            );
        }
        println!("==> [sealflash] VERIFIED OK! Bootable USB is ready.");
    } else {
        println!("==> [sealflash] Flash complete! Safely eject before rebooting.");
    }

    Ok(())
}

pub fn verify_image(image_path: &Path, device_path: &str) -> Result<(), String> {
    let meta = std::fs::metadata(image_path)
        .map_err(|e| format!("cannot read image '{}': {}", image_path.display(), e))?;
    let total = meta.len();

    println!(
        "==> [sealflash] Hashing source image {}...",
        image_path.display()
    );
    let mut src = File::open(image_path).map_err(|e| format!("open image failed: {}", e))?;
    let src_hash = sha256::hash_exact_bytes(&mut src, total)
        .map_err(|e| format!("source hash failed: {}", e))?;
    println!("  Source SHA-256: {}", src_hash);

    println!(
        "==> [sealflash] Hashing first {} bytes of {}...",
        total, device_path
    );
    let mut dev = File::open(device_path).map_err(|e| {
        format!(
            "open device '{}' failed (run as root/Admin): {}",
            device_path, e
        )
    })?;
    let dev_hash = sha256::hash_device_prefix(&mut dev, total)
        .map_err(|e| format!("device hash failed: {}", e))?;
    println!("  Target SHA-256: {}", dev_hash);

    if src_hash == dev_hash {
        println!("==> [sealflash] MATCH - USB matches source image byte-for-byte!");
        Ok(())
    } else {
        Err("SHA-256 MISMATCH between image and target device.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("sealflash-{}-{}", std::process::id(), name))
    }

    /// Writing to a plain file exercises the head-last path; the result must match exactly
    /// (plus sector padding) and verify.
    #[test]
    fn writes_head_last_and_verifies() {
        for size in [1000usize, CHUNK_SIZE, CHUNK_SIZE * 2 + 12345] {
            let img = temp(&format!("img-{}", size));
            let out = temp(&format!("out-{}", size));
            let data: Vec<u8> = (0..size).map(|i| (i * 31 % 251) as u8).collect();
            std::fs::write(&img, &data).unwrap();
            let _ = std::fs::remove_file(&out);
            write_image(&img, out.to_str().unwrap(), true, true, false).unwrap();
            let got = std::fs::read(&out).unwrap();
            assert_eq!(&got[..size], &data[..], "size {}", size);
            assert_eq!(got.len() % SECTOR, 0);
            assert!(got[size..].iter().all(|b| *b == 0));
            let _ = std::fs::remove_file(&img);
            let _ = std::fs::remove_file(&out);
        }
    }
}
