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
    RemoteSsh,
    RemoteMosh,
    RemoteTelnet,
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
            BackendKind::RemoteSsh => "remote_ssh",
            BackendKind::RemoteMosh => "remote_mosh",
            BackendKind::RemoteTelnet => "remote_telnet",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            BackendKind::Auto => "Auto (Recommended)",
            BackendKind::Avf => "AVF (crosvm)",
            BackendKind::KvmRustVmm => "Rust KVM VMM",
            BackendKind::UmlArm64 => "UML ARM64",
            BackendKind::QemuAarch64 => "QEMU aarch64 TCG",
            BackendKind::DiagnosticShell => "Android Terminal",
            BackendKind::RemoteSsh => "SSH",
            BackendKind::RemoteMosh => "Mosh",
            BackendKind::RemoteTelnet => "Telnet",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "avf" => BackendKind::Avf,
            "kvm" | "kvm_rust_vmm" | "rust_vmm" => BackendKind::KvmRustVmm,
            "uml" | "uml_arm64" => BackendKind::UmlArm64,
            "qemu" | "qemu_aarch64" => BackendKind::QemuAarch64,
            "diag" | "diagnostic" | "diagnostic_shell" | "shell" => BackendKind::DiagnosticShell,
            "ssh" | "remote_ssh" => BackendKind::RemoteSsh,
            "mosh" | "remote_mosh" => BackendKind::RemoteMosh,
            "telnet" | "remote_telnet" => BackendKind::RemoteTelnet,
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
    #[serde(default)]
    pub size_bytes: u64,
    #[serde(default)]
    pub allocated_bytes: u64,
    #[serde(default)]
    pub disk_format: String,
    #[serde(default)]
    pub builtin: bool,
    #[serde(default)]
    pub custom: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CustomBaseEntry {
    pub id: String,
    pub name: String,
    pub file_name: String,
    pub created_at_epoch: u64,
}

impl CustomBaseEntry {
    pub fn store_path(images_dir: &Path) -> PathBuf {
        images_dir.join("custom_bases.json")
    }

    pub fn load_all(images_dir: &Path) -> Vec<CustomBaseEntry> {
        let path = Self::store_path(images_dir);
        let Ok(raw) = std::fs::read_to_string(&path) else {
            return Vec::new();
        };
        serde_json::from_str::<Vec<CustomBaseEntry>>(&raw).unwrap_or_default()
    }

    pub fn save_all(images_dir: &Path, items: &[CustomBaseEntry]) -> std::io::Result<()> {
        std::fs::create_dir_all(images_dir)?;
        let path = Self::store_path(images_dir);
        let tmp = images_dir.join("custom_bases.json.tmp");
        let data = serde_json::to_string_pretty(items)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        std::fs::write(&tmp, data)?;
        std::fs::rename(tmp, path)?;
        Ok(())
    }
}

pub fn builtin_distro_catalog() -> Vec<DistroCatalogEntry> {
    vec![
        DistroCatalogEntry {
            id: "alpine-openrc-arm64".into(),
            name: "Alpine Linux 3.25 ARM64 (OpenRC Disk Bawaan)".into(),
            family: "Alpine 3.25 / OpenRC".into(),
            arch: "arm64".into(),
            version: "3.25.1 (ext4)".into(),
            download_url: None,
            file_name: "alpine-openrc-arm64.ext4".into(),
            default_cmdline: "init=/bin/sh".into(),
            default_memory_mb: 512,
            default_disk_mb: 1024,
            notes: "Disk ext4 persisten bawaan (offline) dengan OpenRC (rc-service), apk, iproute2 & iptables di kernel Linux 7.2 ARM64.".into(),
            downloaded: false,
            local_path: None,
            size_bytes: 0,
            allocated_bytes: 0,
            disk_format: "ext4".into(),
            builtin: true,
            custom: false,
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
            size_bytes: 0,
            allocated_bytes: 0,
            disk_format: String::new(),
            builtin: false,
            custom: false,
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
            size_bytes: 0,
            allocated_bytes: 0,
            disk_format: String::new(),
            builtin: false,
            custom: false,
        },
        DistroCatalogEntry {
            id: "debian-sid-nocloud-arm64".into(),
            name: "Debian Sid Unstable NoCloud (ARM64 RAW)".into(),
            family: "Debian Sid".into(),
            arch: "arm64".into(),
            version: "sid (daily)".into(),
            download_url: Some(
                "https://cloud.debian.org/images/cloud/sid/daily/latest/debian-sid-nocloud-arm64-daily.raw"
                    .into(),
            ),
            file_name: "debian-sid-nocloud-arm64-daily.raw".into(),
            default_cmdline: "console=ttyAMA0,115200 root=/dev/vda1 rw rootwait".into(),
            default_memory_mb: 1024,
            default_disk_mb: 4096,
            notes: "Build harian resmi Debian Sid (unstable) ARM64 dengan versi paket paling mutakhir.".into(),
            downloaded: false,
            local_path: None,
            size_bytes: 0,
            allocated_bytes: 0,
            disk_format: String::new(),
            builtin: false,
            custom: false,
        },
        DistroCatalogEntry {
            id: "debian-11-nocloud-arm64".into(),
            name: "Debian 11 Bullseye NoCloud (ARM64 RAW)".into(),
            family: "Debian 11".into(),
            arch: "arm64".into(),
            version: "11 (bullseye)".into(),
            download_url: Some(
                "https://cloud.debian.org/images/cloud/bullseye/latest/debian-11-nocloud-arm64.raw"
                    .into(),
            ),
            file_name: "debian-11-nocloud-arm64.raw".into(),
            default_cmdline: "console=ttyAMA0,115200 root=/dev/vda1 rw rootwait".into(),
            default_memory_mb: 1024,
            default_disk_mb: 4096,
            notes: "Image resmi Debian Bullseye ARM64 untuk kompatibilitas paket lawas.".into(),
            downloaded: false,
            local_path: None,
            size_bytes: 0,
            allocated_bytes: 0,
            disk_format: String::new(),
            builtin: false,
            custom: false,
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
            size_bytes: 0,
            allocated_bytes: 0,
            disk_format: String::new(),
            builtin: false,
            custom: false,
        },
    ]
}

pub const DEFAULT_PORT_FORWARDS: &str = "3000,5173,8000,8080";
pub const DEFAULT_HOSTNAME: &str = "cinux";
pub const DEFAULT_GUEST_IP: &str = "10.0.2.15";
pub const DEFAULT_GATEWAY_IP: &str = "10.0.2.2";
pub const DEFAULT_DNS_SERVERS: &str = "1.1.1.1,8.8.8.8";
pub const DEFAULT_MAC_ADDRESS: &str = "02:00:00:00:00:01";
pub const DEFAULT_INIT_MODE: &str = "fast_shell";

pub fn default_init_mode() -> String {
    DEFAULT_INIT_MODE.to_string()
}

pub fn normalize_init_mode(raw: &str) -> Result<String, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "" | "fast_shell" | "shell" | "bash" => Ok("fast_shell".to_string()),
        "systemd_fast" | "systemd" => Ok("systemd_fast".to_string()),
        "openrc" | "openrc_fast" | "rc" => Ok("openrc".to_string()),
        other => Err(format!(
            "Mode init tidak valid: '{other}' (pilih 'fast_shell', 'systemd_fast', atau 'openrc')."
        )),
    }
}

pub fn default_init_mode_for_distro(distro_id: &str) -> String {
    if distro_id == "alpine-openrc-arm64"
        || (distro_id.starts_with("alpine-") && distro_id != "alpine-uml-instant")
    {
        "openrc".to_string()
    } else {
        default_init_mode()
    }
}

pub fn default_port_forwards() -> String {
    DEFAULT_PORT_FORWARDS.to_string()
}

pub fn default_hostname() -> String {
    DEFAULT_HOSTNAME.to_string()
}

pub fn default_guest_ip() -> String {
    DEFAULT_GUEST_IP.to_string()
}

pub fn default_gateway_ip() -> String {
    DEFAULT_GATEWAY_IP.to_string()
}

pub fn default_dns_servers() -> String {
    DEFAULT_DNS_SERVERS.to_string()
}

pub fn default_mac_address() -> String {
    DEFAULT_MAC_ADDRESS.to_string()
}

fn default_true() -> bool {
    true
}

pub fn validate_hostname(raw: &str) -> Result<String, String> {
    let h = raw.trim();
    if h.is_empty() || h.len() > 63 {
        return Err("Hostname harus 1–63 karakter.".into());
    }
    if h.starts_with('-') || h.ends_with('-') {
        return Err("Hostname tidak boleh diawali atau diakhiri tanda '-'.".into());
    }
    if !h.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
        return Err("Hostname hanya boleh berisi huruf ASCII, angka, atau '-'.".into());
    }
    Ok(h.to_string())
}

pub fn validate_ipv4(raw: &str, label: &str) -> Result<String, String> {
    let s = raw.trim();
    let ip: std::net::Ipv4Addr = s
        .parse()
        .map_err(|_| format!("{label} tidak valid: '{s}' (gunakan format IPv4, mis. 10.0.2.15)."))?;
    if ip.is_unspecified() {
        return Err(format!("{label} tidak boleh 0.0.0.0."));
    }
    Ok(ip.to_string())
}

pub fn normalize_dns_servers(raw: &str) -> Result<String, String> {
    let mut out = Vec::new();
    for piece in raw.split(',') {
        let token = piece.trim();
        if token.is_empty() {
            continue;
        }
        let ip = validate_ipv4(token, "DNS Server")?;
        if !out.contains(&ip) {
            out.push(ip);
        }
    }
    if out.is_empty() {
        Ok(default_dns_servers())
    } else {
        Ok(out.join(","))
    }
}

pub fn validate_mac_address(raw: &str) -> Result<String, String> {
    let s = raw.trim();
    let parts: Vec<&str> = s.split(':').collect();
    if parts.len() != 6 {
        return Err("MAC address harus 6 oktet dipisah ':' (mis. 02:00:00:00:00:01).".into());
    }
    let mut bytes = [0u8; 6];
    for (i, part) in parts.iter().enumerate() {
        if part.len() != 2 || !part.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(format!("Oktet MAC tidak valid: '{part}'."));
        }
        bytes[i] = u8::from_str_radix(part, 16)
            .map_err(|_| format!("Oktet MAC tidak valid: '{part}'."))?;
    }
    if bytes == [0; 6] {
        return Err("MAC address tidak boleh semua nol.".into());
    }
    if (bytes[0] & 1) != 0 {
        return Err("MAC address tidak boleh multicast/broadcast (digit hex ke-2 harus genap).".into());
    }
    Ok(format!(
        "{:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}",
        bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5]
    ))
}

pub fn normalize_extra_env(raw: &str) -> Result<String, String> {
    let mut out = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Some((k, v)) = trimmed.split_once('=') else {
            return Err(format!(
                "Extra Env harus berformat KEY=VALUE (baris tidak valid: '{trimmed}')."
            ));
        };
        let key = k.trim();
        let mut chars = key.bytes();
        let valid_first = chars
            .next()
            .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_');
        let valid_rest = chars.all(|b| b.is_ascii_alphanumeric() || b == b'_');
        if !valid_first || !valid_rest {
            return Err(format!("Nama variabel env tidak valid: '{key}'."));
        }
        out.push(format!("{key}={v}"));
    }
    Ok(out.join("\n"))
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct VmSettingsUpdate {
    pub name: Option<String>,
    pub hostname: Option<String>,
    pub backend: Option<String>,
    pub vcpus: Option<u32>,
    pub memory_mb: Option<u64>,
    pub cmdline: Option<String>,
    pub net_enabled: Option<bool>,
    pub guest_ip: Option<String>,
    pub gateway_ip: Option<String>,
    pub dns_servers: Option<String>,
    pub mac_address: Option<String>,
    pub isolate_host_loopback: Option<bool>,
    pub port_forwards: Option<String>,
    pub lan_expose: Option<bool>,
    pub disk_readonly: Option<bool>,
    pub shared_folder_enabled: Option<bool>,
    pub auto_bootstrap: Option<bool>,
    pub init_mode: Option<String>,
    pub extra_env: Option<String>,
    pub startup_cmd: Option<String>,
    pub clear_kernel: Option<bool>,
    pub clear_initrd: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortForwardRule {
    pub host_start: u16,
    pub host_end: u16,
    pub target_ip: Option<std::net::Ipv4Addr>,
    pub guest_start: u16,
    pub guest_end: u16,
}

impl PortForwardRule {
    pub fn to_passt_token(&self) -> String {
        if let Some(ip) = self.target_ip {
            return format!("{}:{}:{}", self.host_start, ip, self.guest_start);
        }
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
    let mut rules: Vec<PortForwardRule> = Vec::new();
    let mut used_host_ports: std::collections::HashSet<u16> = std::collections::HashSet::new();
    for piece in raw.split(',') {
        let token = piece.trim();
        if token.is_empty() {
            continue;
        }
        let parts: Vec<&str> = token.split(':').map(str::trim).collect();
        let rule = match parts.as_slice() {
            [single] => {
                let (host_start, host_end) = parse_port_span(single, token)?;
                if host_start < 1024 {
                    return Err(format!(
                        "Port host {host_start} tidak diizinkan (< 1024 butuh root di Android). Gunakan format host:guest, mis. 8080:{host_start}."
                    ));
                }
                PortForwardRule {
                    host_start,
                    host_end,
                    target_ip: None,
                    guest_start: host_start,
                    guest_end: host_end,
                }
            }
            [host_part, guest_part] => {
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
                PortForwardRule {
                    host_start,
                    host_end,
                    target_ip: None,
                    guest_start,
                    guest_end,
                }
            }
            [host_part, ip_part, target_part] => {
                if host_part.contains('-') || target_part.contains('-') {
                    return Err(format!(
                        "Rentang port tidak didukung untuk pengalihan IP:Port pada '{token}'."
                    ));
                }
                let host_port = host_part
                    .parse::<u16>()
                    .map_err(|_| format!("Port host tidak valid pada '{token}'."))?;
                if host_port < 1024 {
                    return Err(format!(
                        "Port host {host_port} tidak diizinkan (< 1024 butuh root di Android). Gunakan format host:IP:port, mis. 8081:{ip_part}:{target_part}."
                    ));
                }
                let ip_str = validate_ipv4(ip_part, "Target IP")?;
                let ip: std::net::Ipv4Addr = ip_str
                    .parse()
                    .map_err(|_| format!("Target IP tidak valid pada '{token}'."))?;
                if ip.is_multicast() || ip.is_broadcast() {
                    return Err(format!(
                        "Target IP tidak boleh multicast atau broadcast pada '{token}'."
                    ));
                }
                let target_port = target_part
                    .parse::<u16>()
                    .map_err(|_| format!("Port target tidak valid pada '{token}'."))?;
                if target_port == 0 {
                    return Err(format!("Port target tidak boleh 0 pada '{token}'."));
                }
                PortForwardRule {
                    host_start: host_port,
                    host_end: host_port,
                    target_ip: Some(ip),
                    guest_start: target_port,
                    guest_end: target_port,
                }
            }
            _ => return Err(format!("Format port tidak valid: '{token}'.")),
        };

        if rules.contains(&rule) {
            continue;
        }
        for p in rule.host_start..=rule.host_end {
            if used_host_ports.contains(&p) {
                return Err(format!(
                    "Port host {p} duplikat — setiap aturan harus memakai port lokal berbeda."
                ));
            }
        }
        for p in rule.host_start..=rule.host_end {
            used_host_ports.insert(p);
        }
        rules.push(rule);
    }
    Ok(rules)
}

pub fn expand_port_forward_entries(raw: &str) -> Vec<(u16, Option<std::net::Ipv4Addr>, u16)> {
    let Ok(rules) = parse_port_forward_rules(raw) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for rule in rules {
        let count = rule.host_end.saturating_sub(rule.host_start);
        for offset in 0..=count {
            out.push((
                rule.host_start + offset,
                rule.target_ip,
                rule.guest_start + offset,
            ));
        }
    }
    out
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
    #[serde(default = "default_hostname")]
    pub hostname: String,
    #[serde(default = "default_guest_ip")]
    pub guest_ip: String,
    #[serde(default = "default_gateway_ip")]
    pub gateway_ip: String,
    #[serde(default = "default_dns_servers")]
    pub dns_servers: String,
    #[serde(default = "default_mac_address")]
    pub mac_address: String,
    #[serde(default)]
    pub isolate_host_loopback: bool,
    #[serde(default)]
    pub disk_readonly: bool,
    #[serde(default = "default_true")]
    pub shared_folder_enabled: bool,
    #[serde(default = "default_true")]
    pub auto_bootstrap: bool,
    #[serde(default = "default_init_mode")]
    pub init_mode: String,
    #[serde(default)]
    pub extra_env: String,
    #[serde(default)]
    pub startup_cmd: String,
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
