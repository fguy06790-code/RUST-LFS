//! Removable USB drive discovery and pre-flash unmounting (Linux + Windows).

#[derive(Debug, Clone)]
pub struct UsbDevice {
    pub path: String,
    pub size_bytes: u64,
    pub model: String,
    #[allow(dead_code)]
    pub removable: bool,
}

impl UsbDevice {
    pub fn size_human(&self) -> String {
        let gb = self.size_bytes as f64 / (1024.0 * 1024.0 * 1024.0);
        if gb >= 1.0 {
            format!("{:.1} GiB", gb)
        } else {
            format!("{:.1} MiB", self.size_bytes as f64 / (1024.0 * 1024.0))
        }
    }
}

#[cfg(target_os = "linux")]
pub fn list_usb_devices() -> Vec<UsbDevice> {
    use std::fs;
    let mut out = Vec::new();
    let entries = match fs::read_dir("/sys/block") {
        Ok(rd) => rd,
        Err(_) => return out,
    };

    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with("loop")
            || name.starts_with("ram")
            || name.starts_with("dm-")
            || name.starts_with("sr")
        {
            continue;
        }
        let sys = entry.path();
        let rem = fs::read_to_string(sys.join("removable"))
            .unwrap_or_default()
            .trim()
            .to_string();
        if rem != "1" {
            continue;
        }
        let sectors: u64 = fs::read_to_string(sys.join("size"))
            .unwrap_or_default()
            .trim()
            .parse()
            .unwrap_or(0);
        if sectors == 0 {
            continue;
        }
        let vendor = fs::read_to_string(sys.join("device/vendor"))
            .unwrap_or_default()
            .trim()
            .to_string();
        let model = fs::read_to_string(sys.join("device/model"))
            .unwrap_or_default()
            .trim()
            .to_string();
        let label = format!("{} {}", vendor, model).trim().to_string();

        out.push(UsbDevice {
            path: format!("/dev/{}", name),
            size_bytes: sectors * 512,
            model: if label.is_empty() {
                "USB Drive".to_string()
            } else {
                label
            },
            removable: true,
        });
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

#[cfg(target_os = "windows")]
pub fn list_usb_devices() -> Vec<UsbDevice> {
    use std::process::Command;
    // USB disks only, and never the disk Windows boots or runs from (e.g. Windows To Go).
    let ps = "Get-Disk | Where-Object { $_.BusType -eq 'USB' -and -not $_.IsBoot -and -not $_.IsSystem } | ForEach-Object { \"$($_.Number)|$($_.Size)|$($_.FriendlyName)\" }";
    let mut out = Vec::new();
    let res = Command::new("powershell")
        .args(["-NoProfile", "-Command", ps])
        .output();
    if let Ok(o) = res {
        if o.status.success() {
            for line in String::from_utf8_lossy(&o.stdout).lines() {
                let parts: Vec<&str> = line.trim().splitn(3, '|').collect();
                if parts.len() == 3 {
                    let num = parts[0].trim();
                    let size: u64 = parts[1].trim().parse().unwrap_or(0);
                    let model = parts[2].trim().to_string();
                    out.push(UsbDevice {
                        path: format!(r"\\.\PhysicalDrive{}", num),
                        size_bytes: size,
                        model,
                        removable: true,
                    });
                }
            }
        }
    }
    out
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub fn list_usb_devices() -> Vec<UsbDevice> {
    Vec::new()
}

#[cfg(target_os = "linux")]
pub fn is_device_removable(dev_path: &str) -> bool {
    let base = dev_path.trim_start_matches("/dev/");
    let sys_rem = format!("/sys/block/{}/removable", base);
    std::fs::read_to_string(sys_rem)
        .map(|s| s.trim() == "1")
        .unwrap_or(false)
}

#[cfg(target_os = "windows")]
pub fn is_device_removable(dev_path: &str) -> bool {
    let list = list_usb_devices();
    list.iter().any(|d| d.path.eq_ignore_ascii_case(dev_path))
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub fn is_device_removable(_dev_path: &str) -> bool {
    false
}

#[cfg(target_os = "linux")]
pub fn prepare_device_for_write(dev_path: &str) -> Result<(), String> {
    use std::fs;
    use std::process::Command;

    if let Ok(mounts) = fs::read_to_string("/proc/mounts") {
        for line in mounts.lines() {
            let mut cols = line.split_whitespace();
            let src = match cols.next() {
                Some(s) => s,
                None => continue,
            };
            let mnt = match cols.next() {
                Some(m) => m,
                None => continue,
            };
            if src == dev_path || src.starts_with(dev_path) {
                println!("  Unmounting {} ({})...", src, mnt);
                let _ = Command::new("umount").arg(mnt).status();
            }
        }
    }
    Ok(())
}

#[cfg(target_os = "windows")]
pub fn prepare_device_for_write(dev_path: &str) -> Result<(), String> {
    use std::process::Command;

    if let Some(num_str) = dev_path
        .to_ascii_lowercase()
        .strip_prefix(r"\\.\physicaldrive")
    {
        if let Ok(num) = num_str.parse::<u32>() {
            // Windows refuses raw writes into a mounted volume: dismount every volume on the
            // drive (removing its drive letter), then delete the partition table.
            println!("  Dismounting and clearing disk {}...", num);
            let ps = format!(
                "Get-Partition -DiskNumber {n} -ErrorAction SilentlyContinue | Where-Object DriveLetter | \
                 ForEach-Object {{ mountvol \"$($_.DriveLetter):\" /p | Out-Null }}; \
                 Clear-Disk -Number {n} -RemoveData -RemoveOEM -Confirm:$false -ErrorAction SilentlyContinue",
                n = num
            );
            let _ = Command::new("powershell")
                .args(["-NoProfile", "-Command", &ps])
                .status();
        }
    }
    Ok(())
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub fn prepare_device_for_write(_dev_path: &str) -> Result<(), String> {
    Ok(())
}
