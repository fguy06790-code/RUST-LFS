//! Declarative Seal Linux installation configuration (load/save/validate).

use std::fs;
use std::path::Path;

#[derive(Clone)]
pub struct InstallConfig {
    pub target_mode: String,      // "erase-disk" | "partition" | "image"
    pub target_path: String,      // disk (/dev/sda), root partition (/dev/sda4), or .img path
    pub efi_partition: String,    // existing EFI partition (/dev/sda1) when target_mode="partition"
    pub format_efi: bool,         // false by default in "partition" mode (preserves Windows EFI!)
    pub image_size: String,       // e.g. "20G" (for target_mode="image")
    pub filesystem: String,       // "ext4" | "btrfs" | "xfs"
    pub hostname: String,         // default: "seal-linux"
    pub timezone: String,         // default: "UTC"
    pub locale: String,           // default: "C.UTF-8" (built into glibc, always available)
    pub keyboard: String,         // XKB / console layout, default: "us"
    pub username: String,         // default: "seal"
    pub user_sudo: bool,          // default: true
    pub password: Option<String>, // typed interactively; kept in memory only, never saved
    pub password_hash: String,    // crypt(3) hash for --silent installs (openssl passwd -6)
    pub profile: String,          // "plasma-lite" | "minimal-console" | "plasma-full"
    pub init_system: String,      // "systemd" | "sysv"
    pub bootloader: String,       // "grub-efi" | "systemd-boot"
    pub swap_mode: String,        // "zram" | "swapfile" | "none"
    pub enable_rust_userspace: bool,
    pub enable_peloader: bool,
    pub install_chrome: bool,      // netinstall: Google Chrome
    pub install_windows: bool,     // netinstall: Windows support (peloader stack + LiberNT DLLs)
    pub windows_dlls_from: String, // partition (/dev/sda3) or System32 path to import DLLs from
    pub install_source: String,    // "netinstall" | "live-clone" | "lfs-from-source"
}

impl Default for InstallConfig {
    fn default() -> Self {
        Self {
            target_mode: "erase-disk".to_string(),
            target_path: String::new(),
            efi_partition: String::new(),
            format_efi: false,
            image_size: "20G".to_string(),
            filesystem: "ext4".to_string(),
            hostname: "seal-linux".to_string(),
            timezone: "UTC".to_string(),
            locale: "C.UTF-8".to_string(),
            keyboard: "us".to_string(),
            username: "seal".to_string(),
            user_sudo: true,
            password: None,
            password_hash: String::new(),
            profile: "plasma-lite".to_string(),
            init_system: "systemd".to_string(),
            bootloader: "grub-efi".to_string(),
            swap_mode: "zram".to_string(),
            enable_rust_userspace: true,
            enable_peloader: true,
            install_chrome: true,
            install_windows: true,
            windows_dlls_from: String::new(),
            install_source: "netinstall".to_string(),
        }
    }
}

fn parse_bool(val: &str) -> bool {
    matches!(
        val.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "on"
    )
}

impl InstallConfig {
    pub fn to_conf(&self) -> String {
        let mut out = String::new();
        out.push_str("# Seal Linux sealinstall configuration file\n");
        out.push_str("# target_mode: erase-disk | partition | image\n");
        out.push_str(&format!("target_mode={}\n", self.target_mode));
        out.push_str(&format!("target_path={}\n", self.target_path));
        out.push_str(&format!("efi_partition={}\n", self.efi_partition));
        out.push_str(&format!("format_efi={}\n", self.format_efi));
        out.push_str(&format!("image_size={}\n", self.image_size));
        out.push_str(&format!("filesystem={}\n", self.filesystem));
        out.push_str(&format!("hostname={}\n", self.hostname));
        out.push_str(&format!("timezone={}\n", self.timezone));
        out.push_str(&format!("locale={}\n", self.locale));
        out.push_str(&format!("keyboard={}\n", self.keyboard));
        out.push_str(&format!("username={}\n", self.username));
        out.push_str(&format!("user_sudo={}\n", self.user_sudo));
        out.push_str(
            "# password_hash: crypt(3) hash of the user's password, needed for --silent\n",
        );
        out.push_str(
            "# installs (generate with: openssl passwd -6). Interactive installs ask instead.\n",
        );
        out.push_str(&format!("password_hash={}\n", self.password_hash));
        out.push_str(&format!("profile={}\n", self.profile));
        out.push_str(&format!("init_system={}\n", self.init_system));
        out.push_str(&format!("bootloader={}\n", self.bootloader));
        out.push_str(&format!("swap_mode={}\n", self.swap_mode));
        out.push_str(&format!(
            "enable_rust_userspace={}\n",
            self.enable_rust_userspace
        ));
        out.push_str(&format!("enable_peloader={}\n", self.enable_peloader));
        out.push_str(
            "# netinstall: base system from the ISO, then KDE Plasma, Seal Store, Chrome and\n",
        );
        out.push_str(
            "# Windows support are downloaded. live-clone: copy the running system only.\n",
        );
        out.push_str(&format!("install_source={}\n", self.install_source));
        out.push_str(&format!("install_chrome={}\n", self.install_chrome));
        out.push_str(&format!("install_windows={}\n", self.install_windows));
        out.push_str("# windows_dlls_from: a Windows partition (/dev/sda3) or System32 folder to copy DLLs from\n");
        out.push_str(&format!("windows_dlls_from={}\n", self.windows_dlls_from));
        out
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("failed creating {}: {}", parent.display(), e))?;
            }
        }
        fs::write(path, self.to_conf())
            .map_err(|e| format!("failed saving config {}: {}", path.display(), e))
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        let text = fs::read_to_string(path)
            .map_err(|e| format!("failed reading config {}: {}", path.display(), e))?;
        let mut cfg = Self::default();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some((k, v)) = line.split_once('=') {
                let k = k.trim();
                let v = v.trim();
                match k {
                    "target_mode" => {
                        cfg.target_mode = if v == "disk" {
                            "erase-disk".to_string()
                        } else {
                            v.to_string()
                        };
                    }
                    "target_path" => cfg.target_path = v.to_string(),
                    "efi_partition" => cfg.efi_partition = v.to_string(),
                    "format_efi" => cfg.format_efi = parse_bool(v),
                    "image_size" => cfg.image_size = v.to_string(),
                    "filesystem" => cfg.filesystem = v.to_string(),
                    "hostname" => cfg.hostname = v.to_string(),
                    "timezone" => cfg.timezone = v.to_string(),
                    "locale" => cfg.locale = v.to_string(),
                    "keyboard" => cfg.keyboard = v.to_string(),
                    "install_chrome" => cfg.install_chrome = parse_bool(v),
                    "install_windows" => cfg.install_windows = parse_bool(v),
                    "windows_dlls_from" => cfg.windows_dlls_from = v.to_string(),
                    "username" => cfg.username = v.to_string(),
                    "user_sudo" => cfg.user_sudo = parse_bool(v),
                    "password_hash" => cfg.password_hash = v.to_string(),
                    "profile" => cfg.profile = v.to_string(),
                    "init_system" => cfg.init_system = v.to_string(),
                    "bootloader" => cfg.bootloader = v.to_string(),
                    "swap_mode" => cfg.swap_mode = v.to_string(),
                    "enable_rust_userspace" => cfg.enable_rust_userspace = parse_bool(v),
                    "enable_peloader" => cfg.enable_peloader = parse_bool(v),
                    "install_source" => cfg.install_source = v.to_string(),
                    _ => {}
                }
            }
        }
        Ok(cfg)
    }

    /// True once the installer knows what password to give the user account.
    pub fn has_password(&self) -> bool {
        self.password.as_deref().map_or(false, |p| !p.is_empty()) || !self.password_hash.is_empty()
    }

    /// Copy of this config that is safe to leave on the installed system (no secrets).
    pub fn without_secrets(&self) -> Self {
        let mut c = self.clone();
        c.password = None;
        c.password_hash.clear();
        c
    }

    pub fn profile_description(&self) -> &'static str {
        match self.profile.as_str() {
            "minimal-console" => "Console only: terminal, Seal tools, Flatpak, Windows support",
            "plasma-lite" => "Seal Desktop: lightweight KDE Plasma 6, Konsole, Dolphin, Seal Store",
            "plasma-full" => "Seal Desktop Full: adds Kate, Gwenview, Okular, Ark, Calculator",
            _ => "Custom profile",
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if !matches!(
            self.target_mode.as_str(),
            "erase-disk" | "partition" | "image"
        ) {
            return Err(format!(
                "invalid target_mode '{}' (expected erase-disk, partition, or image)",
                self.target_mode
            ));
        }
        if self.target_path.trim().is_empty() {
            return Err("target_path is not configured (select option [1] first)".into());
        }
        if self.target_mode == "partition" {
            if self.efi_partition.trim().is_empty() {
                return Err(
                    "efi_partition is required when target_mode=partition (select option [1])"
                        .into(),
                );
            }
            if self.efi_partition.trim() == self.target_path.trim() {
                return Err(
                    "target root partition and EFI partition cannot be the same device".into(),
                );
            }
        }
        if !matches!(self.filesystem.as_str(), "ext4" | "btrfs" | "xfs") {
            return Err(format!(
                "invalid filesystem '{}' (expected ext4, btrfs, or xfs)",
                self.filesystem
            ));
        }
        if self.hostname.trim().is_empty()
            || !self
                .hostname
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-')
        {
            return Err(format!("invalid hostname '{}'", self.hostname));
        }
        if self.username.trim().is_empty()
            || !self
                .username
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
        {
            return Err(format!("invalid username '{}'", self.username));
        }
        if !self.password_hash.is_empty()
            && (!self.password_hash.starts_with('$')
                || self
                    .password_hash
                    .chars()
                    .any(|c| c == ':' || c.is_whitespace()))
        {
            return Err(
                "invalid password_hash (expected a crypt(3) hash such as the output of: openssl passwd -6)"
                    .into(),
            );
        }
        if !matches!(
            self.profile.as_str(),
            "minimal-console" | "plasma-lite" | "plasma-full"
        ) {
            return Err(format!("invalid profile '{}'", self.profile));
        }
        if !matches!(self.init_system.as_str(), "systemd" | "sysv") {
            return Err(format!("invalid init_system '{}'", self.init_system));
        }
        if !matches!(
            self.bootloader.as_str(),
            "grub-efi" | "sealboot" | "systemd-boot"
        ) {
            return Err(format!(
                "invalid bootloader '{}' (expected sealboot, grub-efi, or systemd-boot)",
                self.bootloader
            ));
        }
        if !matches!(self.swap_mode.as_str(), "zram" | "swapfile" | "none") {
            return Err(format!("invalid swap_mode '{}'", self.swap_mode));
        }
        if self.keyboard.trim().is_empty()
            || !self
                .keyboard
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            return Err(format!("invalid keyboard layout '{}'", self.keyboard));
        }
        if !matches!(
            self.install_source.as_str(),
            "netinstall" | "live-clone" | "lfs-from-source"
        ) {
            return Err(format!("invalid install_source '{}'", self.install_source));
        }
        Ok(())
    }
}
