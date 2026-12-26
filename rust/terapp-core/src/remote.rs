use russh::keys::ssh_key::{self, LineEnding};
use russh::keys::{Algorithm, EcdsaCurve, HashAlg, PrivateKey};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use zeroize::{Zeroize, Zeroizing};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemoteHostProfile {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub group: String,
    #[serde(default = "default_protocol")]
    pub protocol: String,
    pub host: String,
    #[serde(default = "default_ssh_port")]
    pub port: u16,
    #[serde(default = "default_username")]
    pub username: String,
    #[serde(default = "default_auth_type")]
    pub auth_type: String,
    #[serde(default)]
    pub ssh_key_id: Option<String>,
    #[serde(default)]
    pub startup_snippet_id: Option<String>,
    #[serde(default = "default_keepalive_secs")]
    pub keepalive_secs: u32,
    #[serde(default)]
    pub mosh_server_path: String,
    #[serde(default)]
    pub mosh_udp_port: String,
    #[serde(default = "default_true")]
    pub mosh_fallback_ssh: bool,
    #[serde(default)]
    pub created_at_epoch: u64,
}

fn default_protocol() -> String {
    "ssh".into()
}

fn default_ssh_port() -> u16 {
    22
}

fn default_username() -> String {
    "root".into()
}

fn default_auth_type() -> String {
    "password".into()
}

fn default_keepalive_secs() -> u32 {
    20
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SshKeyMeta {
    pub id: String,
    pub name: String,
    pub algorithm: String,
    pub public_key: String,
    pub fingerprint: String,
    #[serde(default)]
    pub has_passphrase: bool,
    #[serde(default)]
    pub created_at_epoch: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SnippetEntry {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub category: String,
    pub command: String,
    #[serde(default = "default_true")]
    pub auto_enter: bool,
    #[serde(default)]
    pub created_at_epoch: u64,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KnownHostEntry {
    pub host_port: String,
    pub algorithm: String,
    pub fingerprint_sha256: String,
    #[serde(default)]
    pub first_seen_epoch: u64,
    #[serde(default)]
    pub last_seen_epoch: u64,
}

/// Sensitive SSH credentials held only in memory and wiped on drop.
#[derive(Default)]
pub struct SshSecrets {
    pub password: Option<Zeroizing<String>>,
    pub private_key_pem: Option<Zeroizing<String>>,
    pub passphrase: Option<Zeroizing<String>>,
}

impl SshSecrets {
    pub fn from_raw(password: &str, private_key_pem: &str, passphrase: &str) -> Self {
        Self {
            password: if password.is_empty() {
                None
            } else {
                Some(Zeroizing::new(password.to_owned()))
            },
            private_key_pem: if private_key_pem.is_empty() {
                None
            } else {
                Some(Zeroizing::new(private_key_pem.to_owned()))
            },
            passphrase: if passphrase.is_empty() {
                None
            } else {
                Some(Zeroizing::new(passphrase.to_owned()))
            },
        }
    }
}

pub fn now_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn remote_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("remote")
}

fn ensure_remote_dir(data_dir: &Path) -> std::io::Result<PathBuf> {
    let dir = remote_dir(data_dir);
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

fn write_json_atomic<T: Serialize + ?Sized>(path: &Path, value: &T) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("Gagal membuat folder remote: {e}"))?;
    }
    let data = serde_json::to_vec_pretty(value)
        .map_err(|e| format!("Gagal serialisasi JSON: {e}"))?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, &data).map_err(|e| format!("Gagal menulis file sementara: {e}"))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("Gagal menyimpan file: {e}"))?;
    Ok(())
}

pub fn normalize_protocol(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "mosh" => "mosh".into(),
        "telnet" => "telnet".into(),
        _ => "ssh".into(),
    }
}

pub fn normalize_auth_type(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "key" => "key".into(),
        "key_and_password" | "key+password" => "key_and_password".into(),
        "prompt" => "prompt".into(),
        _ => "password".into(),
    }
}

pub fn host_port_key(host: &str, port: u16) -> String {
    format!("{}:{}", host.trim().to_ascii_lowercase(), port)
}

pub fn generate_id(prefix: &str) -> String {
    let mut rand_bytes = [0u8; 4];
    rand::Rng::fill_bytes(&mut rand::rng(), &mut rand_bytes);
    format!("{prefix}-{}-{}", now_epoch_secs(), hex::encode(rand_bytes))
}

// --- Hosts ---

pub fn hosts_path(data_dir: &Path) -> PathBuf {
    remote_dir(data_dir).join("hosts.json")
}

pub fn load_hosts(data_dir: &Path) -> Vec<RemoteHostProfile> {
    let Ok(raw) = std::fs::read_to_string(hosts_path(data_dir)) else {
        return Vec::new();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

pub fn save_host(data_dir: &Path, mut profile: RemoteHostProfile) -> Result<RemoteHostProfile, String> {
    let host = profile.host.trim().to_owned();
    if host.is_empty() {
        return Err("Hostname atau IP wajib diisi.".into());
    }
    if host.chars().any(|c| c.is_whitespace()) {
        return Err("Hostname atau IP tidak boleh mengandung spasi.".into());
    }
    profile.host = host;
    profile.name = if profile.name.trim().is_empty() {
        profile.host.clone()
    } else {
        profile.name.trim().to_owned()
    };
    profile.group = profile.group.trim().to_owned();
    profile.protocol = normalize_protocol(&profile.protocol);
    if profile.port == 0 {
        profile.port = if profile.protocol == "telnet" { 23 } else { 22 };
    }
    profile.username = if profile.username.trim().is_empty() {
        "root".into()
    } else {
        profile.username.trim().to_owned()
    };
    profile.auth_type = normalize_auth_type(&profile.auth_type);
    profile.keepalive_secs = profile.keepalive_secs.clamp(5, 300);
    profile.mosh_server_path = profile.mosh_server_path.trim().to_owned();
    profile.mosh_udp_port = profile.mosh_udp_port.trim().to_owned();
    if profile.id.trim().is_empty() {
        profile.id = generate_id("host");
    }
    if profile.created_at_epoch == 0 {
        profile.created_at_epoch = now_epoch_secs();
    }
    profile.ssh_key_id = profile.ssh_key_id.filter(|s| !s.trim().is_empty());
    profile.startup_snippet_id = profile.startup_snippet_id.filter(|s| !s.trim().is_empty());

    let _ = ensure_remote_dir(data_dir).map_err(|e| e.to_string())?;
    let mut hosts = load_hosts(data_dir);
    if let Some(existing) = hosts.iter_mut().find(|h| h.id == profile.id) {
        *existing = profile.clone();
    } else {
        hosts.push(profile.clone());
    }
    write_json_atomic(&hosts_path(data_dir), &hosts)?;
    Ok(profile)
}

pub fn delete_host(data_dir: &Path, host_id: &str) -> Result<(), String> {
    let mut hosts = load_hosts(data_dir);
    let before = hosts.len();
    hosts.retain(|h| h.id != host_id);
    if hosts.len() == before {
        return Err("Host tidak ditemukan.".into());
    }
    write_json_atomic(&hosts_path(data_dir), &hosts)
}

// --- SSH Keys Metadata & Generation ---

pub fn keys_path(data_dir: &Path) -> PathBuf {
    remote_dir(data_dir).join("keys.json")
}

pub fn load_keys(data_dir: &Path) -> Vec<SshKeyMeta> {
    let Ok(raw) = std::fs::read_to_string(keys_path(data_dir)) else {
        return Vec::new();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

pub fn save_key_meta(data_dir: &Path, meta: SshKeyMeta) -> Result<SshKeyMeta, String> {
    let _ = ensure_remote_dir(data_dir).map_err(|e| e.to_string())?;
    let mut keys = load_keys(data_dir);
    if let Some(existing) = keys.iter_mut().find(|k| k.id == meta.id) {
        *existing = meta.clone();
    } else {
        keys.push(meta.clone());
    }
    write_json_atomic(&keys_path(data_dir), &keys)?;
    Ok(meta)
}

pub fn delete_key_meta(data_dir: &Path, key_id: &str) -> Result<(), String> {
    let mut keys = load_keys(data_dir);
    let before = keys.len();
    keys.retain(|k| k.id != key_id);
    if keys.len() == before {
        return Err("SSH Key tidak ditemukan.".into());
    }
    write_json_atomic(&keys_path(data_dir), &keys)
}

fn friendly_alg_label(alg: &Algorithm) -> String {
    match alg {
        Algorithm::Ed25519 => "ED25519".into(),
        Algorithm::Ecdsa { curve } => format!("ECDSA-{}", curve.as_str().to_ascii_uppercase()),
        Algorithm::Rsa { .. } => "RSA".into(),
        other => other.as_str().to_owned(),
    }
}

pub fn generate_ssh_key(
    name: &str,
    algorithm: &str,
    passphrase: &str,
) -> Result<(SshKeyMeta, Zeroizing<String>), String> {
    let clean_name = name.trim();
    if clean_name.is_empty() {
        return Err("Nama SSH Key wajib diisi.".into());
    }
    let mut rng = rand::rng();
    let alg_lower = algorithm.trim().to_ascii_lowercase();
    let mut key = match alg_lower.as_str() {
        "ed25519" | "" => PrivateKey::random(&mut rng, Algorithm::Ed25519)
            .map_err(|e| format!("Gagal membuat key Ed25519: {e}"))?,
        "ecdsa" | "ecdsa_p256" | "ecdsa-sha2-nistp256" => PrivateKey::random(
            &mut rng,
            Algorithm::Ecdsa {
                curve: EcdsaCurve::NistP256,
            },
        )
        .map_err(|e| format!("Gagal membuat key ECDSA P-256: {e}"))?,
        "rsa" | "rsa_4096" | "rsa-4096" => {
            PrivateKey::random(&mut rng, Algorithm::Rsa { hash: None })
                .map_err(|e| format!("Gagal membuat key RSA-4096: {e}"))?
        }
        other => {
            return Err(format!(
                "Algoritma key tidak didukung: {other}. Pilih ed25519, ecdsa_p256, atau rsa_4096."
            ))
        }
    };
    key.set_comment(clean_name);

    let alg_label = match alg_lower.as_str() {
        "rsa" | "rsa_4096" | "rsa-4096" => "RSA-4096".into(),
        _ => friendly_alg_label(&key.algorithm()),
    };
    let public_key = key
        .public_key()
        .to_openssh()
        .map_err(|e| format!("Gagal mengekspor public key: {e}"))?;
    let fingerprint = key.public_key().fingerprint(HashAlg::Sha256).to_string();

    let mut pass_buf = passphrase.to_owned();
    let (private_pem, has_passphrase) = if !pass_buf.is_empty() {
        let encrypted = key
            .encrypt(&mut rng, pass_buf.as_bytes())
            .map_err(|e| format!("Gagal mengenkripsi private key dengan passphrase: {e}"))?;
        let pem = encrypted
            .to_openssh(LineEnding::LF)
            .map_err(|e| format!("Gagal encoding private key: {e}"))?;
        pass_buf.zeroize();
        (pem, true)
    } else {
        let pem = key
            .to_openssh(LineEnding::LF)
            .map_err(|e| format!("Gagal encoding private key: {e}"))?;
        (pem, false)
    };

    let meta = SshKeyMeta {
        id: generate_id("key"),
        name: clean_name.to_owned(),
        algorithm: alg_label,
        public_key,
        fingerprint,
        has_passphrase,
        created_at_epoch: now_epoch_secs(),
    };
    Ok((meta, private_pem))
}

pub fn inspect_private_key(
    name: &str,
    private_key_pem: &str,
    passphrase: &str,
) -> Result<(SshKeyMeta, Zeroizing<String>), String> {
    let clean_name = name.trim();
    if clean_name.is_empty() {
        return Err("Nama SSH Key wajib diisi.".into());
    }
    let trimmed = private_key_pem.trim();
    if trimmed.is_empty() {
        return Err("Isi private key kosong.".into());
    }
    let opt_pass = if passphrase.is_empty() {
        None
    } else {
        Some(passphrase)
    };
    let mut key = russh::keys::decode_secret_key(trimmed, opt_pass).map_err(|e| {
        if matches!(e, russh::keys::Error::KeyIsEncrypted) {
            "Private key terenkripsi passphrase. Masukkan passphrase yang benar.".to_owned()
        } else {
            format!("Private key tidak valid: {e}")
        }
    })?;
    let has_passphrase = !passphrase.is_empty()
        || ssh_key::PrivateKey::from_openssh(trimmed)
            .map(|k| k.is_encrypted())
            .unwrap_or(false);
    if key.public_key().comment().is_empty() {
        key.set_comment(clean_name);
    }
    let alg_label = friendly_alg_label(&key.algorithm());
    let public_key = key
        .public_key()
        .to_openssh()
        .map_err(|e| format!("Gagal membaca public key dari private key: {e}"))?;
    let fingerprint = key.public_key().fingerprint(HashAlg::Sha256).to_string();
    let meta = SshKeyMeta {
        id: generate_id("key"),
        name: clean_name.to_owned(),
        algorithm: alg_label,
        public_key,
        fingerprint,
        has_passphrase,
        created_at_epoch: now_epoch_secs(),
    };
    Ok((meta, Zeroizing::new(format!("{trimmed}\n"))))
}

// --- Known Hosts ---

pub fn known_hosts_path(data_dir: &Path) -> PathBuf {
    remote_dir(data_dir).join("known_hosts.json")
}

pub fn list_known_hosts(data_dir: &Path) -> Vec<KnownHostEntry> {
    let Ok(raw) = std::fs::read_to_string(known_hosts_path(data_dir)) else {
        return Vec::new();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

pub fn lookup_known_host(data_dir: &Path, host_port: &str) -> Option<KnownHostEntry> {
    let key = host_port.trim().to_ascii_lowercase();
    list_known_hosts(data_dir)
        .into_iter()
        .find(|e| e.host_port == key)
}

pub fn trust_known_host(
    data_dir: &Path,
    host_port: &str,
    algorithm: &str,
    fingerprint_sha256: &str,
) -> Result<KnownHostEntry, String> {
    let _ = ensure_remote_dir(data_dir).map_err(|e| e.to_string())?;
    let key = host_port.trim().to_ascii_lowercase();
    let now = now_epoch_secs();
    let mut entries = list_known_hosts(data_dir);
    let saved = if let Some(existing) = entries.iter_mut().find(|e| e.host_port == key) {
        existing.algorithm = algorithm.trim().to_owned();
        existing.fingerprint_sha256 = fingerprint_sha256.trim().to_owned();
        existing.last_seen_epoch = now;
        existing.clone()
    } else {
        let entry = KnownHostEntry {
            host_port: key,
            algorithm: algorithm.trim().to_owned(),
            fingerprint_sha256: fingerprint_sha256.trim().to_owned(),
            first_seen_epoch: now,
            last_seen_epoch: now,
        };
        entries.push(entry.clone());
        entry
    };
    write_json_atomic(&known_hosts_path(data_dir), &entries)?;
    Ok(saved)
}

pub fn touch_known_host(data_dir: &Path, host_port: &str) {
    let key = host_port.trim().to_ascii_lowercase();
    let mut entries = list_known_hosts(data_dir);
    if let Some(existing) = entries.iter_mut().find(|e| e.host_port == key) {
        existing.last_seen_epoch = now_epoch_secs();
        let _ = write_json_atomic(&known_hosts_path(data_dir), &entries);
    }
}

pub fn delete_known_host(data_dir: &Path, host_port: &str) -> Result<(), String> {
    let key = host_port.trim().to_ascii_lowercase();
    let mut entries = list_known_hosts(data_dir);
    let before = entries.len();
    entries.retain(|e| e.host_port != key);
    if entries.len() == before {
        return Err("Entri known_hosts tidak ditemukan.".into());
    }
    write_json_atomic(&known_hosts_path(data_dir), &entries)
}

// --- Snippets ---

pub fn snippets_path(data_dir: &Path) -> PathBuf {
    remote_dir(data_dir).join("snippets.json")
}

fn default_snippets() -> Vec<SnippetEntry> {
    let now = now_epoch_secs();
    vec![
        SnippetEntry {
            id: "snip-sysinfo".into(),
            name: "System Info".into(),
            category: "System".into(),
            command: "uname -a && uptime".into(),
            auto_enter: true,
            created_at_epoch: now,
        },
        SnippetEntry {
            id: "snip-disk-ram".into(),
            name: "Disk & RAM".into(),
            category: "System".into(),
            command: "df -h && free -h".into(),
            auto_enter: true,
            created_at_epoch: now,
        },
        SnippetEntry {
            id: "snip-docker-ps".into(),
            name: "Docker Containers".into(),
            category: "Docker".into(),
            command: "docker ps --format \"table {{.Names}}\\t{{.Status}}\\t{{.Ports}}\"".into(),
            auto_enter: true,
            created_at_epoch: now,
        },
        SnippetEntry {
            id: "snip-journal-tail".into(),
            name: "Journalctl Tail".into(),
            category: "Systemd".into(),
            command: "journalctl -u {{service}} -n 100 -f".into(),
            auto_enter: true,
            created_at_epoch: now,
        },
        SnippetEntry {
            id: "snip-ports".into(),
            name: "Listening Ports".into(),
            category: "Network".into(),
            command: "ss -tulpn".into(),
            auto_enter: true,
            created_at_epoch: now,
        },
    ]
}

pub fn load_snippets(data_dir: &Path) -> Vec<SnippetEntry> {
    let path = snippets_path(data_dir);
    if !path.exists() {
        let seeded = default_snippets();
        let _ = write_json_atomic(&path, &seeded);
        return seeded;
    }
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

pub fn save_snippet(data_dir: &Path, mut snippet: SnippetEntry) -> Result<SnippetEntry, String> {
    let name = snippet.name.trim().to_owned();
    if name.is_empty() {
        return Err("Nama snippet wajib diisi.".into());
    }
    if snippet.command.is_empty() {
        return Err("Perintah snippet tidak boleh kosong.".into());
    }
    snippet.name = name;
    snippet.category = if snippet.category.trim().is_empty() {
        "General".into()
    } else {
        snippet.category.trim().to_owned()
    };
    if snippet.id.trim().is_empty() {
        snippet.id = generate_id("snip");
    }
    if snippet.created_at_epoch == 0 {
        snippet.created_at_epoch = now_epoch_secs();
    }

    let _ = ensure_remote_dir(data_dir).map_err(|e| e.to_string())?;
    let mut list = load_snippets(data_dir);
    if let Some(existing) = list.iter_mut().find(|s| s.id == snippet.id) {
        *existing = snippet.clone();
    } else {
        list.push(snippet.clone());
    }
    write_json_atomic(&snippets_path(data_dir), &list)?;
    Ok(snippet)
}

pub fn delete_snippet(data_dir: &Path, snippet_id: &str) -> Result<(), String> {
    let mut list = load_snippets(data_dir);
    let before = list.len();
    list.retain(|s| s.id != snippet_id);
    if list.len() == before {
        return Err("Snippet tidak ditemukan.".into());
    }
    write_json_atomic(&snippets_path(data_dir), &list)
}
