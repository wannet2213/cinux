use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackendKind {
    Auto,
    Avf,
    KvmRustVmm,
    UmlArm64,
    QemuAarch64,
    DiagnosticShell,
}

impl BackendKind {
    pub fn as_str(self) -> &'static str {
        match self {
            BackendKind::Auto => "auto",
            BackendKind::Avf => "avf",
            BackendKind::KvmRustVmm => "kvm_rust_vmm",
            BackendKind::UmlArm64 => "uml_arm64",
            BackendKind::QemuAarch64 => "qemu_aarch64",
            BackendKind::DiagnosticShell => "diagnostic_shell",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            BackendKind::Auto => "Auto (Recommended)",
            BackendKind::Avf => "AVF (crosvm)",
            BackendKind::KvmRustVmm => "Rust KVM VMM",
            BackendKind::UmlArm64 => "UML ARM64",
            BackendKind::QemuAarch64 => "QEMU aarch64 TCG",
            BackendKind::DiagnosticShell => "TerApp Recovery Shell",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "avf" => BackendKind::Avf,
            "kvm" | "kvm_rust_vmm" | "rust_vmm" => BackendKind::KvmRustVmm,
            "uml" | "uml_arm64" => BackendKind::UmlArm64,
            "qemu" | "qemu_aarch64" => BackendKind::QemuAarch64,
            "diag" | "diagnostic" | "diagnostic_shell" | "shell" => BackendKind::DiagnosticShell,
            _ => BackendKind::Auto,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DistroCatalogEntry {
    pub id: String,
    pub name: String,
    pub family: String,
    pub arch: String,
    pub version: String,
    pub download_url: Option<String>,
    pub file_name: String,
    pub default_cmdline: String,
    pub default_memory_mb: u64,
    pub default_disk_mb: u64,
    pub notes: String,
    #[serde(default)]
    pub downloaded: bool,
    #[serde(default)]
    pub local_path: Option<String>,
}

pub fn builtin_distro_catalog() -> Vec<DistroCatalogEntry> {
    vec![
        DistroCatalogEntry {
            id: "alpine-uml-instant".into(),
            name: "Alpine Linux ARM64 (Instant Bundled Kernel 7.2)".into(),
            family: "Alpine / UML ARM64".into(),
            arch: "arm64".into(),
            version: "initramfs".into(),
            download_url: None,
            file_name: "initramfs-alpine.cpio.gz".into(),
            default_cmdline: "rdinit=/bin/sh".into(),
            default_memory_mb: 512,
            default_disk_mb: 64,
            notes: "Boot instan offline dengan kernel Linux 7.2 ARM64 asli tanpa root atau KVM.".into(),
            downloaded: false,
            local_path: None,
        },
        DistroCatalogEntry {
            id: "debian-12-uml-docker".into(),
            name: "Debian 12 Bookworm + Docker (ARM64 UML)".into(),
            family: "Debian 12 / UML ARM64".into(),
            arch: "arm64".into(),
            version: "12 (bookworm)".into(),
            download_url: Some(
                "https://github.com/zalexdev/linux-um-arm64/releases/download/prebuilt-20260816/debian-docker.ext4.gz"
                    .into(),
            ),
            file_name: "debian-docker.ext4.gz".into(),
            default_cmdline: "init=/umarm-init".into(),
            default_memory_mb: 1024,
            default_disk_mb: 2048,
            notes: "Image Debian 12 ARM64 siap pakai dengan Docker untuk kernel UML ARM64 (234 MiB terkompresi, diekstrak otomatis via Rust flate2).".into(),
            downloaded: false,
            local_path: None,
        },
        DistroCatalogEntry {
            id: "armbian-bookworm-minimal".into(),
            name: "Armbian Bookworm Minimal (ARM64 VM)".into(),
            family: "Armbian / Debian 12".into(),
            arch: "arm64".into(),
            version: "bookworm".into(),
            download_url: None,
            file_name: "armbian-bookworm-arm64-virt.raw".into(),
            default_cmdline: "console=ttyAMA0,115200 root=/dev/vda1 rw rootwait".into(),
            default_memory_mb: 1024,
            default_disk_mb: 4096,
            notes: "Base Debian 12 dengan optimasi Armbian (uefi-arm64 / cloud). Siapkan via scripts/build-armbian-vm-image.sh atau impor file .img/.raw ext4 lokal.".into(),
            downloaded: false,
            local_path: None,
        },
        DistroCatalogEntry {
            id: "debian-12-nocloud-arm64".into(),
            name: "Debian 12 Bookworm NoCloud (ARM64 RAW)".into(),
            family: "Debian 12".into(),
            arch: "arm64".into(),
            version: "12 (bookworm)".into(),
            download_url: Some(
                "https://cloud.debian.org/images/cloud/bookworm/latest/debian-12-nocloud-arm64.raw"
                    .into(),
            ),
            file_name: "debian-12-nocloud-arm64.raw".into(),
            default_cmdline: "console=ttyAMA0,115200 root=/dev/vda1 rw rootwait".into(),
            default_memory_mb: 1024,
            default_disk_mb: 4096,
            notes: "Image resmi Debian Bookworm ARM64 nocloud (login root tanpa cloud-init eksternal).".into(),
            downloaded: false,
            local_path: None,
        },
        DistroCatalogEntry {
            id: "debian-13-nocloud-arm64".into(),
            name: "Debian 13 Trixie NoCloud (ARM64 RAW)".into(),
            family: "Debian 13".into(),
            arch: "arm64".into(),
            version: "13 (trixie)".into(),
            download_url: Some(
                "https://cloud.debian.org/images/cloud/trixie/latest/debian-13-nocloud-arm64.raw"
                    .into(),
            ),
            file_name: "debian-13-nocloud-arm64.raw".into(),
            default_cmdline: "console=ttyAMA0,115200 root=/dev/vda1 rw rootwait".into(),
            default_memory_mb: 1024,
            default_disk_mb: 4096,
            notes: "Image resmi Debian Trixie ARM64 nocloud dengan paket terbaru.".into(),
            downloaded: false,
            local_path: None,
        },
        DistroCatalogEntry {
            id: "custom-arm64".into(),
            name: "Custom Armbian / Debian ARM64 Image".into(),
            family: "Custom".into(),
            arch: "arm64".into(),
            version: "local".into(),
            download_url: None,
            file_name: "custom-arm64.raw".into(),
            default_cmdline: "console=ttyAMA0,115200 root=/dev/vda rw rootwait".into(),
            default_memory_mb: 768,
            default_disk_mb: 2048,
            notes: "Impor image .img/.raw rootfs dan kernel Linux ARM64 virt buatan sendiri.".into(),
            downloaded: false,
            local_path: None,
        },
    ]
}

pub const DEFAULT_PORT_FORWARDS: &str = "3000,5173,8000,8080";

pub fn default_port_forwards() -> String {
    DEFAULT_PORT_FORWARDS.to_string()
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortForwardRule {
    pub host_start: u16,
    pub host_end: u16,
    pub guest_start: u16,
    pub guest_end: u16,
}

impl PortForwardRule {
    pub fn to_passt_token(&self) -> String {
        if self.host_start == self.host_end {
            if self.host_start == self.guest_start {
                self.host_start.to_string()
            } else {
                format!("{}:{}", self.host_start, self.guest_start)
            }
        } else if self.host_start == self.guest_start && self.host_end == self.guest_end {
            format!("{}-{}", self.host_start, self.host_end)
        } else {
            format!(
                "{}-{}:{}-{}",
                self.host_start, self.host_end, self.guest_start, self.guest_end
            )
        }
    }
}

fn parse_port_span(part: &str, token: &str) -> Result<(u16, u16), String> {
    if part.is_empty() {
        return Err(format!("Format port tidak valid: '{token}'."));
    }
    if let Some((a, b)) = part.split_once('-') {
        if b.contains('-') {
            return Err(format!("Rentang port tidak valid: '{token}'."));
        }
        let start = a
            .trim()
            .parse::<u16>()
            .map_err(|_| format!("Port tidak valid pada '{token}'."))?;
        let end = b
            .trim()
            .parse::<u16>()
            .map_err(|_| format!("Port tidak valid pada '{token}'."))?;
        if start > end {
            return Err(format!(
                "Rentang port terbalik pada '{token}' (mulai harus <= akhir)."
            ));
        }
        if (end - start) > 256 {
            return Err(format!(
                "Rentang port '{token}' terlalu besar (maksimal 256 port per rentang)."
            ));
        }
        Ok((start, end))
    } else {
        let p = part
            .trim()
            .parse::<u16>()
            .map_err(|_| format!("Port tidak valid pada '{token}'."))?;
        Ok((p, p))
    }
}

pub fn parse_port_forward_rules(raw: &str) -> Result<Vec<PortForwardRule>, String> {
    let mut rules = Vec::new();
    for piece in raw.split(',') {
        let token = piece.trim();
        if token.is_empty() {
            continue;
        }
        let (host_part, guest_part) = if let Some((h, g)) = token.split_once(':') {
            if g.contains(':') {
                return Err(format!("Format port tidak valid: '{token}'."));
            }
            (h.trim(), g.trim())
        } else {
            (token, token)
        };

        let (host_start, host_end) = parse_port_span(host_part, token)?;
        let (guest_start, guest_end) = parse_port_span(guest_part, token)?;

        if (host_end - host_start) != (guest_end - guest_start) {
            return Err(format!(
                "Jumlah port host dan guest tidak sama pada '{token}'."
            ));
        }
        if host_start < 1024 {
            return Err(format!(
                "Port host {host_start} tidak diizinkan (< 1024 butuh root di Android). Gunakan format host:guest, mis. 8080:{host_start}."
            ));
        }
        if guest_start == 0 {
            return Err(format!("Port guest tidak boleh 0 pada '{token}'."));
        }

        let rule = PortForwardRule {
            host_start,
            host_end,
            guest_start,
            guest_end,
        };
        if !rules.contains(&rule) {
            rules.push(rule);
        }
    }
    Ok(rules)
}

pub fn normalize_port_forwards(raw: &str) -> Result<String, String> {
    let rules = parse_port_forward_rules(raw)?;
    Ok(rules
        .iter()
        .map(PortForwardRule::to_passt_token)
        .collect::<Vec<_>>()
        .join(","))
}

pub fn build_umnet_fwd_spec(port_forwards: &str, lan_expose: bool) -> Option<String> {
    let normalized = normalize_port_forwards(port_forwards).ok()?;
    if normalized.is_empty() {
        return None;
    }
    let bind = if lan_expose { "0.0.0.0" } else { "127.0.0.1" };
    Some(format!("{bind}/{normalized}"))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VmProfile {
    pub id: String,
    pub name: String,
    pub distro_id: String,
    pub backend: BackendKind,
    pub vcpus: u32,
    pub memory_mb: u64,
    pub disk_size_mb: u64,
    pub disk_path: String,
    pub kernel_path: Option<String>,
    pub initrd_path: Option<String>,
    pub cmdline: String,
    #[serde(default = "default_true")]
    pub net_enabled: bool,
    #[serde(default = "default_port_forwards")]
    pub port_forwards: String,
    #[serde(default)]
    pub lan_expose: bool,
    pub created_at_epoch: u64,
    pub status: String,
}

impl VmProfile {
    pub fn store_path(data_dir: &Path) -> PathBuf {
        data_dir.join("vms.json")
    }

    pub fn load_all(data_dir: &Path) -> Vec<VmProfile> {
        let path = Self::store_path(data_dir);
        let Ok(raw) = std::fs::read_to_string(&path) else {
            return Vec::new();
        };
        serde_json::from_str::<Vec<VmProfile>>(&raw).unwrap_or_default()
    }

    pub fn save_all(data_dir: &Path, vms: &[VmProfile]) -> std::io::Result<()> {
        std::fs::create_dir_all(data_dir)?;
        let path = Self::store_path(data_dir);
        let tmp = data_dir.join("vms.json.tmp");
        let data = serde_json::to_string_pretty(vms)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        std::fs::write(&tmp, data)?;
        std::fs::rename(tmp, path)?;
        Ok(())
    }
}
