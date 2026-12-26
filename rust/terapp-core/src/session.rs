use crate::backend::android_shell::{
    refresh_home_storage_symlink, AndroidShellBackend, AndroidShellContext,
};
use crate::backend::avf::AvfBackend;
use crate::backend::kvm::KvmBackend;
use crate::backend::local_diag::{LocalDiagBackend, LocalDiagContext};
use crate::backend::mosh::{MoshBackend, MoshBootstrapError};
use crate::backend::qemu::QemuBackend;
use crate::backend::sftp::{SftpEntryInfo, SftpManager, SftpTransferSnapshot};
use crate::backend::ssh::{
    deploy_ssh_public_key as ssh_deploy_pubkey, HostKeyCheckOutcome, HostKeyPolicy, SshBackend,
    SshConnectError,
};
use crate::backend::telnet::TelnetBackend;
use crate::backend::uml::UmlBackend;
use crate::backend::{VmBackend, VmState};
use crate::remote::{
    self, KnownHostEntry, RemoteHostProfile, SnippetEntry, SshKeyMeta, SshSecrets,
};
use crate::config::{
    builtin_distro_catalog, default_dns_servers, default_gateway_ip, default_guest_ip,
    default_hostname, default_init_mode, default_init_mode_for_distro, default_mac_address,
    default_port_forwards, expand_port_forward_entries, normalize_dns_servers, normalize_extra_env,
    normalize_init_mode, normalize_port_forwards, validate_hostname, validate_ipv4,
    validate_mac_address, BackendKind, CustomBaseEntry, DistroCatalogEntry, VmProfile,
    VmSettingsUpdate,
};
use crate::disk::{
    create_sparse_disk, detect_magic_kind, extract_gzip_disk, extract_xz_disk, inspect_disk,
    resize_disk, sparse_copy_file, ArchiveKind,
};
use crate::probe::{probe_device, DeviceProbe, ProbeInput};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use terapp_term::{ClipboardEvent, TerminalEmulator};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StartVmResponse {
    pub ok: bool,
    pub vm_id: String,
    pub active_backend: BackendKind,
    pub message: String,
    pub avf_launch_spec: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActiveStateSnapshot {
    pub vm_id: Option<String>,
    pub vm_name: Option<String>,
    pub backend: BackendKind,
    pub state: VmState,
    pub terminal_cols: usize,
    pub terminal_rows: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalSessionInfo {
    pub id: u32,
    pub title: String,
    pub running: bool,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TerminalTabInfo {
    pub key: String,
    pub kind: String,
    pub id: String,
    pub title: String,
    pub backend: String,
    pub running: bool,
    pub active: bool,
    #[serde(default)]
    pub host_id: Option<String>,
}

const MAX_LOCAL_SESSIONS: usize = 8;
const MAX_RUNNING_VMS: usize = 4;
const MAX_REMOTE_SESSIONS: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq)]
enum ActiveTab {
    Local(u32),
    Vm(String),
    Remote(String),
}

enum PumpTarget {
    Local(u32),
    Vm(String),
    Remote(String),
}

struct LocalTerminalSession {
    id: u32,
    title: String,
    term: Arc<Mutex<TerminalEmulator>>,
    backend: Arc<Mutex<Box<dyn VmBackend>>>,
}

struct RunningVmSession {
    vm_id: String,
    vm_name: String,
    backend_kind: BackendKind,
    term: Arc<Mutex<TerminalEmulator>>,
    backend: Arc<Mutex<Box<dyn VmBackend>>>,
}

struct RunningRemoteSession {
    session_id: String,
    host_id: String,
    title: String,
    backend_kind: BackendKind,
    term: Arc<Mutex<TerminalEmulator>>,
    backend: Arc<Mutex<Box<dyn VmBackend>>>,
}

enum InputCmd {
    UserBytes(Vec<u8>),
    RawBytesVm(String, Vec<u8>),
    RawBytesLocal(u32, Vec<u8>),
    RawBytesRemote(String, Vec<u8>),
}

fn cleanup_all_stale_uml_tmp(uml_tmp: &Path) {
    let Ok(entries) = std::fs::read_dir(uml_tmp) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if let Ok(sub_entries) = std::fs::read_dir(&path) {
                for sub in sub_entries.flatten() {
                    if sub.file_name().to_string_lossy().starts_with("vm_file-") {
                        let _ = std::fs::remove_file(sub.path());
                    }
                }
            }
        } else if entry.file_name().to_string_lossy().starts_with("vm_file-") {
            let _ = std::fs::remove_file(path);
        }
    }
}

fn notify_term_signal(signal: &(Mutex<u64>, Condvar)) {
    if let Ok(mut seq) = signal.0.lock() {
        *seq = seq.wrapping_add(1);
        signal.1.notify_all();
    }
}

pub struct TerAppRuntime {
    data_dir: PathBuf,
    native_lib_dir: String,
    probe: DeviceProbe,
    vms: Arc<Mutex<Vec<VmProfile>>>,
    term: Arc<Mutex<TerminalEmulator>>,
    term_signal: Arc<(Mutex<u64>, Condvar)>,
    tx_input: mpsc::Sender<InputCmd>,
    running_vms: Arc<Mutex<Vec<RunningVmSession>>>,
    running_remotes: Arc<Mutex<Vec<RunningRemoteSession>>>,
    local_sessions: Arc<Mutex<Vec<LocalTerminalSession>>>,
    active_tab: Arc<Mutex<Option<ActiveTab>>>,
    next_local_id: AtomicU32,
    view_rev: Arc<AtomicU64>,
    last_size: Arc<Mutex<(usize, usize)>>,
    shared_storage_dir: Arc<Mutex<Option<PathBuf>>>,
    tokio_rt: Arc<tokio::runtime::Runtime>,
    sftp: Arc<SftpManager>,
}

impl TerAppRuntime {
    pub fn init(data_dir: PathBuf, input: ProbeInput, bundled_initrd_path: Option<String>) -> Self {
        let _ = std::fs::create_dir_all(data_dir.join("disks"));
        let _ = std::fs::create_dir_all(data_dir.join("images"));
        let _ = std::fs::create_dir_all(data_dir.join("kernels"));
        let _ = std::fs::create_dir_all(data_dir.join("cache"));
        let _ = std::fs::create_dir_all(data_dir.join("uml_home"));
        let _ = std::fs::create_dir_all(data_dir.join("uml_tmp"));
        crate::backend::cleanup_orphan_uml_processes();
        cleanup_all_stale_uml_tmp(&data_dir.join("uml_tmp"));

        let images_dir = data_dir.join("images");
        let bundled_alpine_disk = images_dir.join("alpine-openrc-arm64.ext4");
        let mut legacy_initrd: Option<String> = None;

        if let Some(asset_raw) = bundled_initrd_path
            .as_deref()
            .filter(|p| !p.is_empty() && Path::new(p).is_file())
        {
            let asset_path = Path::new(asset_raw);
            if detect_magic_kind(asset_path) == ArchiveKind::Xz {
                if extract_xz_disk(asset_path, &bundled_alpine_disk).is_ok() {
                    let cache_dir = data_dir.join("cache");
                    if is_path_inside_dir(asset_path, &cache_dir) {
                        let _ = std::fs::remove_file(asset_path);
                    }
                }
            } else if is_valid_disk_file(asset_path) {
                if asset_path != bundled_alpine_disk.as_path()
                    && !is_valid_disk_file(&bundled_alpine_disk)
                {
                    let _ = sparse_copy_file(asset_path, &bundled_alpine_disk);
                }
            } else {
                legacy_initrd = Some(asset_raw.to_owned());
            }
        }

        let probe = probe_device(&input);
        let store_exists = VmProfile::store_path(&data_dir).exists();
        let mut loaded = VmProfile::load_all(&data_dir);
        let mut changed = false;

        if !store_exists {
            if is_valid_disk_file(&bundled_alpine_disk) {
                let dst = data_dir.join("disks").join("alpine-openrc-default.raw");
                if let Ok(mut info) = sparse_copy_file(&bundled_alpine_disk, &dst) {
                    if info.size_mb < 1024 {
                        if let Ok(resized) = resize_disk(&dst, 1024) {
                            info = resized;
                        }
                    }
                    loaded.push(make_alpine_openrc_profile(
                        &dst.to_string_lossy(),
                        info.size_mb,
                    ));
                }
            } else if let Some(initrd) = legacy_initrd.as_deref() {
                loaded.push(make_alpine_instant_profile(initrd));
            }
            // Always persist vms.json on first launch so deleting all VMs later never re-seeds.
            changed = true;
        } else if let Some(initrd) = legacy_initrd.as_deref() {
            for vm in &mut loaded {
                if vm.distro_id == "alpine-uml-instant"
                    && vm.initrd_path.as_deref() != Some(initrd)
                {
                    vm.initrd_path = Some(initrd.to_owned());
                    changed = true;
                }
            }
        }

        migrate_pending_downloads_to_images(&data_dir);

        if changed {
            let _ = VmProfile::save_all(&data_dir, &loaded);
        }

        let tokio_rt = Arc::new(
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .thread_name("cinux-async")
                .enable_all()
                .build()
                .expect("failed to start tokio runtime"),
        );
        let sftp = Arc::new(SftpManager::new());

        let term = Arc::new(Mutex::new(TerminalEmulator::new(60, 24)));
        let term_signal = Arc::new((Mutex::new(0u64), Condvar::new()));
        let running_vms: Arc<Mutex<Vec<RunningVmSession>>> = Arc::new(Mutex::new(Vec::new()));
        let running_remotes: Arc<Mutex<Vec<RunningRemoteSession>>> =
            Arc::new(Mutex::new(Vec::new()));
        let local_sessions: Arc<Mutex<Vec<LocalTerminalSession>>> =
            Arc::new(Mutex::new(Vec::new()));
        let active_tab: Arc<Mutex<Option<ActiveTab>>> = Arc::new(Mutex::new(None));
        let (tx_input, rx_input) = mpsc::channel::<InputCmd>();

        {
            let signal_w = Arc::clone(&term_signal);
            let running_vms_w = Arc::clone(&running_vms);
            let running_remotes_w = Arc::clone(&running_remotes);
            let local_sessions_w = Arc::clone(&local_sessions);
            let active_tab_w = Arc::clone(&active_tab);
            let _ = std::thread::Builder::new()
                .name("terapp-input-writer".into())
                .spawn(move || {
                    while let Ok(cmd) = rx_input.recv() {
                        match cmd {
                            InputCmd::UserBytes(bytes) => {
                                let cur = active_tab_w.lock().ok().and_then(|g| g.clone());
                                let target = match cur {
                                    Some(ActiveTab::Vm(ref vm_id)) => {
                                        running_vms_w.lock().ok().and_then(|list| {
                                            list.iter()
                                                .find(|v| &v.vm_id == vm_id)
                                                .map(|v| (Arc::clone(&v.term), Arc::clone(&v.backend)))
                                        })
                                    }
                                    Some(ActiveTab::Local(id)) => {
                                        local_sessions_w.lock().ok().and_then(|list| {
                                            list.iter()
                                                .find(|s| s.id == id)
                                                .map(|s| (Arc::clone(&s.term), Arc::clone(&s.backend)))
                                        })
                                    }
                                    Some(ActiveTab::Remote(ref sess_id)) => {
                                        running_remotes_w.lock().ok().and_then(|list| {
                                            list.iter()
                                                .find(|r| &r.session_id == sess_id)
                                                .map(|r| (Arc::clone(&r.term), Arc::clone(&r.backend)))
                                        })
                                    }
                                    None => None,
                                };
                                if let Some((target_term, target_backend)) = target {
                                    let scrolled = target_term
                                        .lock()
                                        .map(|mut t| t.reset_scroll())
                                        .unwrap_or(false);
                                    if scrolled {
                                        notify_term_signal(&signal_w);
                                    }
                                    if let Ok(mut guard) = target_backend.lock() {
                                        let _ = guard.write_input(&bytes);
                                    }
                                }
                            }
                            InputCmd::RawBytesVm(vm_id, bytes) => {
                                let vm_backend = running_vms_w.lock().ok().and_then(|list| {
                                    list.iter()
                                        .find(|v| v.vm_id == vm_id)
                                        .map(|v| Arc::clone(&v.backend))
                                });
                                if let Some(b_arc) = vm_backend {
                                    if let Ok(mut guard) = b_arc.lock() {
                                        let _ = guard.write_input(&bytes);
                                    }
                                }
                            }
                            InputCmd::RawBytesLocal(id, bytes) => {
                                let local_backend = local_sessions_w.lock().ok().and_then(|list| {
                                    list.iter()
                                        .find(|s| s.id == id)
                                        .map(|s| Arc::clone(&s.backend))
                                });
                                if let Some(b_arc) = local_backend {
                                    if let Ok(mut guard) = b_arc.lock() {
                                        let _ = guard.write_input(&bytes);
                                    }
                                }
                            }
                            InputCmd::RawBytesRemote(sess_id, bytes) => {
                                let remote_backend = running_remotes_w.lock().ok().and_then(|list| {
                                    list.iter()
                                        .find(|r| r.session_id == sess_id)
                                        .map(|r| Arc::clone(&r.backend))
                                });
                                if let Some(b_arc) = remote_backend {
                                    if let Ok(mut guard) = b_arc.lock() {
                                        let _ = guard.write_input(&bytes);
                                    }
                                }
                            }
                        }
                    }
                });
        }

        let runtime = Self {
            data_dir,
            native_lib_dir: input.native_lib_dir,
            probe,
            vms: Arc::new(Mutex::new(loaded)),
            term,
            term_signal,
            tx_input,
            running_vms,
            running_remotes,
            local_sessions,
            active_tab,
            next_local_id: AtomicU32::new(1),
            view_rev: Arc::new(AtomicU64::new(1)),
            last_size: Arc::new(Mutex::new((60, 24))),
            shared_storage_dir: Arc::new(Mutex::new(None)),
            tokio_rt,
            sftp,
        };

        // Start a real Termux-style local Android shell session immediately on launch.
        let _ = runtime.new_local_session();
        runtime
    }

    pub fn probe(&self) -> &DeviceProbe {
        &self.probe
    }

    pub fn set_shared_storage_dir(&self, dir: Option<PathBuf>) {
        let cleaned = dir.filter(|p| !p.as_os_str().is_empty());
        if let Ok(mut guard) = self.shared_storage_dir.lock() {
            *guard = cleaned.clone();
        }
        refresh_home_storage_symlink(&self.data_dir, cleaned.as_deref());
    }

    pub fn notify_network_changed(&self) {
        let mut backends: Vec<Arc<Mutex<Box<dyn VmBackend>>>> = self
            .running_vms
            .lock()
            .map(|list| list.iter().map(|v| Arc::clone(&v.backend)).collect())
            .unwrap_or_default();
        if let Ok(list) = self.running_remotes.lock() {
            backends.extend(list.iter().map(|r| Arc::clone(&r.backend)));
        }
        for b_arc in backends {
            if let Ok(mut b) = b_arc.lock() {
                b.notify_network_changed();
            }
        }
    }

    fn apply_live_port_forwards_if_active(
        &self,
        vm_id: &str,
        port_forwards: &str,
        lan_expose: bool,
    ) {
        let vm_backend = self.running_vms.lock().ok().and_then(|list| {
            list.iter()
                .find(|v| v.vm_id == vm_id)
                .map(|v| Arc::clone(&v.backend))
        });
        let Some(b_arc) = vm_backend else {
            return;
        };
        let targets = expand_port_forward_entries(port_forwards)
            .into_iter()
            .map(|(host_port, target_ip, target_port)| crate::backend::uml_net::ForwardTarget {
                host_port,
                target_ip,
                target_port,
            })
            .collect();
        if let Ok(mut b) = b_arc.lock() {
            b.update_port_forwards(targets, lan_expose);
        };
    }

    pub fn distro_catalog(&self) -> Vec<DistroCatalogEntry> {
        let mut catalog = builtin_distro_catalog();
        let vms = self.vms.lock().unwrap();
        let images_dir = self.data_dir.join("images");

        for entry in &mut catalog {
            if entry.id == "alpine-openrc-arm64" {
                let bundled = images_dir.join("alpine-openrc-arm64.ext4");
                if is_valid_disk_file(&bundled) {
                    let info = inspect_disk(&bundled);
                    entry.downloaded = true;
                    entry.builtin = true;
                    entry.disk_format = info.format;
                    entry.size_bytes = info.size_bytes;
                    entry.allocated_bytes = info.allocated_bytes;
                    entry.local_path = Some(bundled.to_string_lossy().into_owned());
                }
                continue;
            }
            if entry.id == "alpine-uml-instant" {
                let mut found_initrd: Option<String> = None;
                let bundled = self.data_dir.join("initramfs").join("initramfs-alpine.cpio");
                if bundled.exists() {
                    found_initrd = Some(bundled.to_string_lossy().into_owned());
                } else if let Some(vm) = vms.iter().find(|v| v.distro_id == "alpine-uml-instant") {
                    if let Some(initrd) = vm.initrd_path.as_deref() {
                        if !initrd.is_empty() && Path::new(initrd).exists() {
                            found_initrd = Some(initrd.to_owned());
                        }
                    }
                }
                if let Some(initrd) = found_initrd {
                    let info = inspect_disk(Path::new(&initrd));
                    entry.downloaded = true;
                    entry.builtin = true;
                    entry.disk_format = "initramfs".into();
                    entry.size_bytes = info.size_bytes;
                    entry.allocated_bytes = info.allocated_bytes;
                    entry.local_path = Some(initrd);
                }
                continue;
            }

            let disk_name = entry.file_name.trim_end_matches(".gz");
            let base_candidate = images_dir.join(disk_name);
            if is_valid_disk_file(&base_candidate) {
                let info = inspect_disk(&base_candidate);
                if info.format != "Missing" && info.format != "Empty/Sparse" {
                    entry.downloaded = true;
                    entry.disk_format = info.format;
                    entry.size_bytes = info.size_bytes;
                    entry.allocated_bytes = info.allocated_bytes;
                    entry.local_path = Some(base_candidate.to_string_lossy().into_owned());
                }
            }
        }

        for custom in CustomBaseEntry::load_all(&images_dir) {
            let path = images_dir.join(&custom.file_name);
            if !path.is_file() {
                continue;
            }
            let info = inspect_disk(&path);
            let default_disk_mb = info.size_mb.max(512);
            catalog.push(DistroCatalogEntry {
                id: custom.id,
                name: custom.name,
                family: "Custom / Armbian".into(),
                arch: "arm64".into(),
                version: "lokal".into(),
                download_url: None,
                file_name: custom.file_name,
                default_cmdline: "console=ttyAMA0,115200 root=/dev/vda1 rw rootwait".into(),
                default_memory_mb: 1024,
                default_disk_mb,
                notes: "Base image lokal hasil impor. Setiap VM dibuat sebagai salinan disk mandiri.".into(),
                downloaded: true,
                local_path: Some(path.to_string_lossy().into_owned()),
                size_bytes: info.size_bytes,
                allocated_bytes: info.allocated_bytes,
                disk_format: info.format,
                builtin: false,
                custom: true,
            });
        }

        catalog
    }

    pub fn list_vms(&self) -> Vec<VmProfile> {
        self.vms.lock().unwrap().clone()
    }

    pub fn create_vm(
        &self,
        name: &str,
        distro_id: &str,
        backend: BackendKind,
        vcpus: u32,
        memory_mb: u64,
        disk_mb: u64,
        _clone_base_image: bool,
    ) -> Result<VmProfile, String> {
        let catalog = self.distro_catalog();
        let Some(entry) = catalog.iter().find(|e| e.id == distro_id) else {
            return Err("Base image belum tersedia. Unduh atau impor terlebih dahulu di tab Base.".into());
        };
        if !entry.downloaded {
            return Err("Base image belum tersedia. Unduh atau impor terlebih dahulu di tab Base.".into());
        }
        let id = format!(
            "vm-{}-{}",
            now_epoch(),
            self.vms.lock().unwrap().len() + 1
        );
        let alloc_mb = disk_mb.max(64);

        let (disk_path, disk_size_mb, initrd_path) = if entry.id == "alpine-uml-instant" {
            let initrd = entry
                .local_path
                .clone()
                .ok_or_else(|| "File initramfs Alpine bawaan tidak ditemukan.".to_string())?;
            (String::new(), 0u64, Some(initrd))
        } else {
            let src = entry
                .local_path
                .as_deref()
                .filter(|p| !p.is_empty() && Path::new(p).is_file())
                .ok_or_else(|| "File base image tidak ditemukan di images/.".to_string())?;
            let dst = self.data_dir.join("disks").join(format!("{id}.raw"));
            if let Some(parent) = dst.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let mut info = sparse_copy_file(Path::new(src), &dst)
                .map_err(|e| format!("gagal menyalin base image: {e}"))?;
            if alloc_mb > info.size_mb {
                info = resize_disk(&dst, alloc_mb)
                    .map_err(|e| format!("gagal memperbesar disk VM: {e}"))?;
            }
            (dst.to_string_lossy().into_owned(), info.size_mb, None)
        };

        let profile = VmProfile {
            id,
            name: if name.trim().is_empty() {
                entry.name.clone()
            } else {
                name.trim().to_owned()
            },
            distro_id: entry.id.clone(),
            backend,
            vcpus: vcpus.clamp(1, 8),
            memory_mb: memory_mb.clamp(256, 8192),
            disk_size_mb,
            disk_path,
            kernel_path: None,
            initrd_path,
            cmdline: entry.default_cmdline.clone(),
            net_enabled: entry.id != "alpine-uml-instant",
            port_forwards: default_port_forwards(),
            lan_expose: false,
            hostname: default_hostname(),
            guest_ip: default_guest_ip(),
            gateway_ip: default_gateway_ip(),
            dns_servers: default_dns_servers(),
            mac_address: default_mac_address(),
            isolate_host_loopback: false,
            disk_readonly: false,
            shared_folder_enabled: true,
            auto_bootstrap: true,
            init_mode: default_init_mode_for_distro(&entry.id),
            extra_env: String::new(),
            startup_cmd: String::new(),
            created_at_epoch: now_epoch(),
            status: "stopped".into(),
        };

        let mut guard = self.vms.lock().unwrap();
        guard.push(profile.clone());
        VmProfile::save_all(&self.data_dir, &guard).map_err(|e| e.to_string())?;
        Ok(profile)
    }

    pub fn delete_vm(&self, vm_id: &str) -> Result<(), String> {
        let _ = self.stop_vm_by_id(vm_id);
        let mut guard = self.vms.lock().unwrap();
        if let Some(pos) = guard.iter().position(|v| v.id == vm_id) {
            let removed = guard.remove(pos);
            let disk_str = removed.disk_path.trim();
            if !disk_str.is_empty() {
                let disk_path = Path::new(disk_str);
                let disks_dir = self.data_dir.join("disks");
                let images_dir = self.data_dir.join("images");
                let initramfs_dir = self.data_dir.join("initramfs");
                if is_path_inside_dir(disk_path, &disks_dir)
                    && !is_path_inside_dir(disk_path, &images_dir)
                    && !is_path_inside_dir(disk_path, &initramfs_dir)
                {
                    let _ = std::fs::remove_file(disk_path);
                }
            }
            VmProfile::save_all(&self.data_dir, &guard).map_err(|e| e.to_string())?;
            Ok(())
        } else {
            Err(format!("VM '{vm_id}' tidak ditemukan"))
        }
    }

    pub fn attach_image(
        &self,
        vm_id: &str,
        disk_path: &str,
        kernel_path: &str,
    ) -> Result<VmProfile, String> {
        let mut guard = self.vms.lock().unwrap();
        let Some(vm) = guard.iter_mut().find(|v| v.id == vm_id) else {
            return Err(format!("VM '{vm_id}' tidak ditemukan"));
        };
        if !disk_path.trim().is_empty() {
            let p = Path::new(disk_path.trim());
            if !p.exists() {
                return Err(format!("file disk tidak ditemukan: {}", disk_path.trim()));
            }
            vm.disk_path = disk_path.trim().to_owned();
            if let Ok(meta) = std::fs::metadata(p) {
                vm.disk_size_mb = meta.len() / (1024 * 1024);
            }
        }
        if !kernel_path.trim().is_empty() {
            let p = Path::new(kernel_path.trim());
            if !p.exists() {
                return Err(format!("file kernel tidak ditemukan: {}", kernel_path.trim()));
            }
            vm.kernel_path = Some(kernel_path.trim().to_owned());
        }
        let cloned = vm.clone();
        VmProfile::save_all(&self.data_dir, &guard).map_err(|e| e.to_string())?;
        Ok(cloned)
    }

    pub fn attach_initrd(&self, vm_id: &str, initrd_path: &str) -> Result<VmProfile, String> {
        let p = Path::new(initrd_path.trim());
        if !p.exists() {
            return Err(format!("file initrd tidak ditemukan: {}", initrd_path.trim()));
        }
        let mut guard = self.vms.lock().unwrap();
        let Some(vm) = guard.iter_mut().find(|v| v.id == vm_id) else {
            return Err(format!("VM '{vm_id}' tidak ditemukan"));
        };
        vm.initrd_path = Some(initrd_path.trim().to_owned());
        let cloned = vm.clone();
        VmProfile::save_all(&self.data_dir, &guard).map_err(|e| e.to_string())?;
        Ok(cloned)
    }

    pub fn set_vm_networking(&self, vm_id: &str, enabled: bool) -> Result<VmProfile, String> {
        let mut guard = self.vms.lock().unwrap();
        let Some(vm) = guard.iter_mut().find(|v| v.id == vm_id) else {
            return Err(format!("VM '{vm_id}' tidak ditemukan"));
        };
        vm.net_enabled = enabled;
        let cloned = vm.clone();
        VmProfile::save_all(&self.data_dir, &guard).map_err(|e| e.to_string())?;
        Ok(cloned)
    }

    pub fn set_vm_port_forwards(
        &self,
        vm_id: &str,
        port_forwards: &str,
        lan_expose: bool,
    ) -> Result<VmProfile, String> {
        let normalized = normalize_port_forwards(port_forwards)?;
        let cloned = {
            let mut guard = self.vms.lock().unwrap();
            let Some(vm) = guard.iter_mut().find(|v| v.id == vm_id) else {
                return Err(format!("VM '{vm_id}' tidak ditemukan"));
            };
            vm.port_forwards = normalized;
            vm.lan_expose = lan_expose;
            let cloned = vm.clone();
            VmProfile::save_all(&self.data_dir, &guard).map_err(|e| e.to_string())?;
            cloned
        };
        self.apply_live_port_forwards_if_active(vm_id, &cloned.port_forwards, cloned.lan_expose);
        Ok(cloned)
    }

    pub fn update_vm_settings(
        &self,
        vm_id: &str,
        update: VmSettingsUpdate,
    ) -> Result<VmProfile, String> {
        let mut guard = self.vms.lock().unwrap();
        let Some(vm) = guard.iter_mut().find(|v| v.id == vm_id) else {
            return Err(format!("VM '{vm_id}' tidak ditemukan"));
        };

        let next_guest_ip = match &update.guest_ip {
            Some(v) => validate_ipv4(v, "Guest IP")?,
            None => vm.guest_ip.clone(),
        };
        let next_gw_ip = match &update.gateway_ip {
            Some(v) => validate_ipv4(v, "Gateway IP")?,
            None => vm.gateway_ip.clone(),
        };
        if next_guest_ip == next_gw_ip {
            return Err("Guest IP dan Gateway IP tidak boleh sama.".into());
        }

        if let Some(name) = update.name {
            let trimmed = name.trim();
            if trimmed.is_empty() {
                return Err("Nama VM tidak boleh kosong.".into());
            }
            vm.name = trimmed.to_string();
        }
        if let Some(hostname) = update.hostname {
            vm.hostname = validate_hostname(&hostname)?;
        }
        if let Some(backend) = update.backend {
            vm.backend = BackendKind::from_str_lossy(&backend);
        }
        if let Some(vcpus) = update.vcpus {
            vm.vcpus = vcpus.clamp(1, 8);
        }
        if let Some(memory_mb) = update.memory_mb {
            vm.memory_mb = memory_mb.clamp(256, 8192);
        }
        if let Some(cmdline) = update.cmdline {
            vm.cmdline = cmdline.trim().to_string();
        }
        if let Some(net_enabled) = update.net_enabled {
            vm.net_enabled = net_enabled;
        }
        vm.guest_ip = next_guest_ip;
        vm.gateway_ip = next_gw_ip;
        if let Some(dns) = update.dns_servers {
            vm.dns_servers = normalize_dns_servers(&dns)?;
        }
        if let Some(mac) = update.mac_address {
            vm.mac_address = validate_mac_address(&mac)?;
        }
        if let Some(iso) = update.isolate_host_loopback {
            vm.isolate_host_loopback = iso;
        }
        if let Some(fwd) = update.port_forwards {
            vm.port_forwards = normalize_port_forwards(&fwd)?;
        }
        if let Some(lan) = update.lan_expose {
            vm.lan_expose = lan;
        }
        if let Some(ro) = update.disk_readonly {
            vm.disk_readonly = ro;
        }
        if let Some(shared) = update.shared_folder_enabled {
            vm.shared_folder_enabled = shared;
            if shared {
                if let Some(dir) = self.shared_storage_dir.lock().ok().and_then(|g| g.clone()) {
                    let _ = std::fs::create_dir_all(dir);
                }
            }
        }
        if let Some(auto_boot) = update.auto_bootstrap {
            vm.auto_bootstrap = auto_boot;
        }
        if let Some(init_mode) = update.init_mode {
            vm.init_mode = normalize_init_mode(&init_mode)?;
        }
        if let Some(extra_env) = update.extra_env {
            vm.extra_env = normalize_extra_env(&extra_env)?;
        }
        if let Some(startup_cmd) = update.startup_cmd {
            vm.startup_cmd = startup_cmd.trim().to_string();
        }
        if update.clear_kernel == Some(true) {
            vm.kernel_path = None;
        }
        if update.clear_initrd == Some(true) {
            vm.initrd_path = None;
        }

        let cloned = vm.clone();
        VmProfile::save_all(&self.data_dir, &guard).map_err(|e| e.to_string())?;
        drop(guard);
        self.apply_live_port_forwards_if_active(vm_id, &cloned.port_forwards, cloned.lan_expose);
        Ok(cloned)
    }

    pub fn resize_vm_disk(&self, vm_id: &str, new_size_mb: u64) -> Result<VmProfile, String> {
        let is_running = self
            .running_vms
            .lock()
            .ok()
            .and_then(|list| {
                list.iter()
                    .find(|v| v.vm_id == vm_id)
                    .map(|v| Arc::clone(&v.backend))
            })
            .is_some_and(|b_arc| {
                b_arc
                    .lock()
                    .map(|b| b.state() == VmState::Running)
                    .unwrap_or(false)
            });
        if is_running {
            return Err("Hentikan VM terlebih dahulu sebelum mengubah ukuran disk.".into());
        }

        let mut guard = self.vms.lock().unwrap();
        let Some(vm) = guard.iter_mut().find(|v| v.id == vm_id) else {
            return Err(format!("VM '{vm_id}' tidak ditemukan"));
        };
        if vm.disk_path.trim().is_empty() || !Path::new(&vm.disk_path).exists() {
            return Err("VM ini tidak memiliki file disk lokal (mode initramfs RAM).".into());
        }
        let info = inspect_disk(Path::new(&vm.disk_path));
        let target_mb = new_size_mb.min(65536);
        if target_mb <= info.size_mb {
            return Err(format!(
                "Ukuran disk baru harus lebih besar dari ukuran saat ini ({} MiB).",
                info.size_mb
            ));
        }
        let resized = resize_disk(Path::new(&vm.disk_path), target_mb)
            .map_err(|e| format!("gagal memperbesar disk: {e}"))?;
        vm.disk_size_mb = resized.size_mb;
        let cloned = vm.clone();
        VmProfile::save_all(&self.data_dir, &guard).map_err(|e| e.to_string())?;
        Ok(cloned)
    }

    pub fn register_base_image(
        &self,
        distro_id: &str,
        file_path: &str,
    ) -> Result<DistroCatalogEntry, String> {
        let catalog = builtin_distro_catalog();
        let entry = catalog
            .iter()
            .find(|e| e.id == distro_id)
            .ok_or_else(|| format!("distro '{distro_id}' tidak ditemukan di katalog"))?;

        let src = Path::new(file_path.trim());
        if !src.exists() {
            return Err(format!("file image tidak ditemukan: {}", file_path.trim()));
        }

        let images_dir = self.data_dir.join("images");
        std::fs::create_dir_all(&images_dir).map_err(|e| e.to_string())?;
        let dest_name = entry.file_name.trim_end_matches(".gz");
        let dest = images_dir.join(dest_name);
        let downloads_dir = self.data_dir.join("downloads");
        let src_in_downloads = is_path_inside_dir(src, &downloads_dir);

        if src != dest {
            if src_in_downloads {
                if std::fs::rename(src, &dest).is_err() {
                    sparse_copy_file(src, &dest).map_err(|e| e.to_string())?;
                    let _ = std::fs::remove_file(src);
                }
            } else {
                sparse_copy_file(src, &dest).map_err(|e| e.to_string())?;
            }
        }

        self.distro_catalog()
            .into_iter()
            .find(|c| c.id == entry.id)
            .ok_or_else(|| "Gagal membaca ulang base image.".into())
    }

    pub fn extract_base_gzip(
        &self,
        distro_id: &str,
        gz_path: &str,
    ) -> Result<DistroCatalogEntry, String> {
        let catalog = builtin_distro_catalog();
        let entry = catalog
            .iter()
            .find(|e| e.id == distro_id)
            .ok_or_else(|| format!("distro '{distro_id}' tidak ditemukan di katalog"))?;

        let src = Path::new(gz_path.trim());
        if !src.exists() {
            return Err(format!("file arsip tidak ditemukan: {}", gz_path.trim()));
        }

        let images_dir = self.data_dir.join("images");
        std::fs::create_dir_all(&images_dir).map_err(|e| e.to_string())?;
        let out_name = entry.file_name.trim_end_matches(".gz");
        let out_path = images_dir.join(out_name);
        extract_gzip_disk(src, &out_path)
            .map_err(|e| format!("gagal mengekstrak gzip base image: {e}"))?;
        let _ = std::fs::remove_file(src);

        self.distro_catalog()
            .into_iter()
            .find(|c| c.id == entry.id)
            .ok_or_else(|| "Gagal membaca ulang base image.".into())
    }

    pub fn import_custom_base(
        &self,
        name: &str,
        src_path: &str,
    ) -> Result<DistroCatalogEntry, String> {
        let src = Path::new(src_path.trim());
        let meta = std::fs::metadata(src)
            .map_err(|_| format!("file base image tidak ditemukan: {}", src_path.trim()))?;
        if !meta.is_file() {
            return Err("Path base image bukan file reguler.".into());
        }

        let downloads_dir = self.data_dir.join("downloads");
        let src_in_downloads = is_path_inside_dir(src, &downloads_dir);
        let magic = detect_magic_kind(src);

        if magic == ArchiveKind::Qcow2 {
            if src_in_downloads {
                let _ = std::fs::remove_file(src);
            }
            return Err("Format QCOW2 belum didukung langsung oleh UML. Pilih image format RAW/IMG/EXT4 (mis. Armbian .img.xz, Debian nocloud .raw, atau Alpine RAW).".into());
        }
        let min_bytes = match magic {
            ArchiveKind::Xz | ArchiveKind::Gzip => 32,
            _ => 1024 * 1024,
        };
        if meta.len() < min_bytes {
            return Err("File base image tidak valid atau ukurannya terlalu kecil.".into());
        }

        let images_dir = self.data_dir.join("images");
        std::fs::create_dir_all(&images_dir).map_err(|e| e.to_string())?;
        let mut custom_list = CustomBaseEntry::load_all(&images_dir);
        let id = format!("custom-{}-{}", now_epoch(), custom_list.len() + 1);
        let file_name = format!("{id}.raw");
        let dest = images_dir.join(&file_name);

        let info = match magic {
            ArchiveKind::Xz => {
                let res = extract_xz_disk(src, &dest)
                    .map_err(|e| format!("gagal mengekstrak arsip .xz: {e}"))?;
                if src_in_downloads {
                    let _ = std::fs::remove_file(src);
                }
                res
            }
            ArchiveKind::Gzip => {
                let res = extract_gzip_disk(src, &dest)
                    .map_err(|e| format!("gagal mengekstrak arsip .gz: {e}"))?;
                if src_in_downloads {
                    let _ = std::fs::remove_file(src);
                }
                res
            }
            _ => {
                if src_in_downloads {
                    if std::fs::rename(src, &dest).is_err() {
                        sparse_copy_file(src, &dest).map_err(|e| e.to_string())?;
                        let _ = std::fs::remove_file(src);
                    }
                } else {
                    sparse_copy_file(src, &dest).map_err(|e| e.to_string())?;
                }
                inspect_disk(&dest)
            }
        };

        if info.format == "QCOW2" {
            let _ = std::fs::remove_file(&dest);
            return Err("Format QCOW2 belum didukung langsung oleh UML. Pilih image format RAW/IMG/EXT4 (mis. Armbian .img.xz, Debian nocloud .raw, atau Alpine RAW).".into());
        }
        if info.size_bytes < 1024 * 1024 {
            let _ = std::fs::remove_file(&dest);
            return Err("Hasil ekstrak image terlalu kecil (< 1 MiB).".into());
        }

        let clean_name = name.trim();
        let display_name = if clean_name.is_empty() {
            src.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| id.clone())
        } else {
            clean_name.to_owned()
        };

        custom_list.push(CustomBaseEntry {
            id: id.clone(),
            name: display_name,
            file_name,
            created_at_epoch: now_epoch(),
        });
        CustomBaseEntry::save_all(&images_dir, &custom_list).map_err(|e| e.to_string())?;

        self.distro_catalog()
            .into_iter()
            .find(|c| c.id == id)
            .ok_or_else(|| "Gagal membaca ulang base image impor.".into())
    }

    pub fn delete_base_image(&self, base_id: &str) -> Result<(), String> {
        if base_id == "alpine-openrc-arm64" || base_id == "alpine-uml-instant" {
            return Err("Base bawaan Alpine Linux tidak dapat dihapus.".into());
        }
        let images_dir = self.data_dir.join("images");
        if let Some(entry) = builtin_distro_catalog().into_iter().find(|e| e.id == base_id) {
            let disk_name = entry.file_name.trim_end_matches(".gz");
            let path = images_dir.join(disk_name);
            if path.exists() && is_path_inside_dir(&path, &images_dir) {
                std::fs::remove_file(&path).map_err(|e| e.to_string())?;
            }
            return Ok(());
        }

        let mut custom_list = CustomBaseEntry::load_all(&images_dir);
        if let Some(pos) = custom_list.iter().position(|c| c.id == base_id) {
            let removed = custom_list.remove(pos);
            let path = images_dir.join(&removed.file_name);
            if path.exists() && is_path_inside_dir(&path, &images_dir) {
                let _ = std::fs::remove_file(&path);
            }
            CustomBaseEntry::save_all(&images_dir, &custom_list).map_err(|e| e.to_string())?;
            Ok(())
        } else {
            Err(format!("Base image '{base_id}' tidak ditemukan."))
        }
    }

    fn resolve_backend(&self, requested: BackendKind) -> BackendKind {
        if requested != BackendKind::Auto {
            return requested;
        }
        self.probe.recommended_backend
    }

    fn make_local_diag_backend(&self) -> Box<dyn VmBackend> {
        let data_dir = self.data_dir.clone();
        let vms_arc = Arc::clone(&self.vms);
        let create_hook = Arc::new(move |name: &str| -> Result<VmProfile, String> {
            let id = format!("vm-{}-{}", now_epoch(), vms_arc.lock().unwrap().len() + 1);
            let disk_path = data_dir.join("disks").join(format!("{id}.raw"));
            create_sparse_disk(&disk_path, 2048).map_err(|e| e.to_string())?;
            let vm = VmProfile {
                id,
                name: name.to_owned(),
                distro_id: "armbian-bookworm-minimal".into(),
                backend: BackendKind::Auto,
                vcpus: 2,
                memory_mb: 1024,
                disk_size_mb: 2048,
                disk_path: disk_path.to_string_lossy().into_owned(),
                kernel_path: None,
                initrd_path: None,
                cmdline: "console=ttyAMA0,115200 root=/dev/vda1 rw rootwait".into(),
                net_enabled: true,
                port_forwards: default_port_forwards(),
                lan_expose: false,
                hostname: default_hostname(),
                guest_ip: default_guest_ip(),
                gateway_ip: default_gateway_ip(),
                dns_servers: default_dns_servers(),
                mac_address: default_mac_address(),
                isolate_host_loopback: false,
                disk_readonly: false,
                shared_folder_enabled: true,
                auto_bootstrap: true,
                init_mode: default_init_mode(),
                extra_env: String::new(),
                startup_cmd: String::new(),
                created_at_epoch: now_epoch(),
                status: "stopped".into(),
            };
            let mut guard = vms_arc.lock().unwrap();
            guard.push(vm.clone());
            VmProfile::save_all(&data_dir, &guard).map_err(|e| e.to_string())?;
            Ok(vm)
        });
        Box::new(LocalDiagBackend::new(LocalDiagContext {
            probe: self.probe.clone(),
            vms: Arc::clone(&self.vms),
            create_vm: create_hook,
        }))
    }

    fn make_backend(&self, kind: BackendKind) -> Box<dyn VmBackend> {
        match kind {
            BackendKind::Avf => Box::new(AvfBackend::new()),
            BackendKind::KvmRustVmm => Box::new(KvmBackend::new()),
            BackendKind::UmlArm64 => {
                let shared_dir = self.shared_storage_dir.lock().ok().and_then(|g| g.clone());
                Box::new(UmlBackend::new(
                    self.native_lib_dir.clone(),
                    self.data_dir.to_string_lossy().into_owned(),
                    shared_dir,
                ))
            }
            BackendKind::QemuAarch64 => Box::new(QemuBackend::new(self.native_lib_dir.clone())),
            BackendKind::Auto
            | BackendKind::DiagnosticShell
            | BackendKind::RemoteSsh
            | BackendKind::RemoteMosh
            | BackendKind::RemoteTelnet => self.make_local_diag_backend(),
        }
    }

    fn current_size(&self) -> (usize, usize) {
        self.last_size.lock().map(|g| *g).unwrap_or((60, 24))
    }

    fn active_terminal_arc(&self) -> Arc<Mutex<TerminalEmulator>> {
        let cur = self.active_tab.lock().ok().and_then(|g| g.clone());
        match cur {
            Some(ActiveTab::Vm(vm_id)) => {
                if let Ok(list) = self.running_vms.lock() {
                    if let Some(v) = list.iter().find(|v| v.vm_id == vm_id) {
                        return Arc::clone(&v.term);
                    }
                }
            }
            Some(ActiveTab::Local(id)) => {
                if let Ok(list) = self.local_sessions.lock() {
                    if let Some(sess) = list.iter().find(|s| s.id == id) {
                        return Arc::clone(&sess.term);
                    }
                }
            }
            Some(ActiveTab::Remote(sess_id)) => {
                if let Ok(list) = self.running_remotes.lock() {
                    if let Some(rem) = list.iter().find(|r| r.session_id == sess_id) {
                        return Arc::clone(&rem.term);
                    }
                }
            }
            None => {}
        }
        Arc::clone(&self.term)
    }

    fn bump_term_revision(&self, target: &Arc<Mutex<TerminalEmulator>>) {
        let mut max_rev = self.view_rev.load(Ordering::Acquire);
        if let Ok(t) = self.term.lock() {
            max_rev = max_rev.max(t.revision());
        }
        let local_terms: Vec<Arc<Mutex<TerminalEmulator>>> = self
            .local_sessions
            .lock()
            .map(|list| list.iter().map(|s| Arc::clone(&s.term)).collect())
            .unwrap_or_default();
        for lt in local_terms {
            if let Ok(t) = lt.lock() {
                max_rev = max_rev.max(t.revision());
            }
        }
        let vm_terms: Vec<Arc<Mutex<TerminalEmulator>>> = self
            .running_vms
            .lock()
            .map(|list| list.iter().map(|v| Arc::clone(&v.term)).collect())
            .unwrap_or_default();
        for vt in vm_terms {
            if let Ok(t) = vt.lock() {
                max_rev = max_rev.max(t.revision());
            }
        }
        let remote_terms: Vec<Arc<Mutex<TerminalEmulator>>> = self
            .running_remotes
            .lock()
            .map(|list| list.iter().map(|r| Arc::clone(&r.term)).collect())
            .unwrap_or_default();
        for rt in remote_terms {
            if let Ok(t) = rt.lock() {
                max_rev = max_rev.max(t.revision());
            }
        }
        let next_min = max_rev.max(self.view_rev.load(Ordering::Acquire));
        let updated = target
            .lock()
            .map(|mut t| t.force_revision(next_min))
            .unwrap_or(next_min.wrapping_add(1));
        self.view_rev.fetch_max(updated, Ordering::AcqRel);
        notify_term_signal(&self.term_signal);
    }

    fn spawn_output_pump_for(
        &self,
        target_term: Arc<Mutex<TerminalEmulator>>,
        target: PumpTarget,
        rx_out: mpsc::Receiver<Vec<u8>>,
    ) {
        const MAX_COALESCE_BYTES: usize = 128 * 1024;
        const MAX_SYNC_HOLD: Duration = Duration::from_millis(50);
        let signal = Arc::clone(&self.term_signal);
        let tx_input = self.tx_input.clone();
        let _ = std::thread::Builder::new()
            .name("terapp-term-pump".into())
            .spawn(move || {
                let mut sync_deadline: Option<std::time::Instant> = None;
                let mut pending_notify = false;
                loop {
                    let first = if let Some(dl) = sync_deadline {
                        let remain = dl.saturating_duration_since(std::time::Instant::now());
                        if remain.is_zero() {
                            sync_deadline = None;
                            if pending_notify {
                                pending_notify = false;
                                notify_term_signal(&signal);
                            }
                            match rx_out.recv() {
                                Ok(b) => b,
                                Err(_) => break,
                            }
                        } else {
                            match rx_out.recv_timeout(remain) {
                                Ok(b) => b,
                                Err(mpsc::RecvTimeoutError::Timeout) => {
                                    sync_deadline = None;
                                    if pending_notify {
                                        pending_notify = false;
                                        notify_term_signal(&signal);
                                    }
                                    continue;
                                }
                                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                            }
                        }
                    } else {
                        match rx_out.recv() {
                            Ok(b) => b,
                            Err(_) => break,
                        }
                    };

                    let (changed, sync_hold, replies) = if let Ok(mut t) = target_term.lock() {
                        let rev_before = t.revision();
                        let mut fed_bytes = first.len();
                        t.feed(&first);
                        while fed_bytes < MAX_COALESCE_BYTES {
                            match rx_out.try_recv() {
                                Ok(more) => {
                                    fed_bytes += more.len();
                                    t.feed(&more);
                                }
                                Err(_) => break,
                            }
                        }
                        let ch = t.revision() != rev_before || t.has_clipboard_event();
                        (ch, t.is_sync_output(), t.take_replies())
                    } else {
                        (false, false, Vec::new())
                    };

                    for r in replies {
                        let cmd = match &target {
                            PumpTarget::Local(id) => InputCmd::RawBytesLocal(*id, r),
                            PumpTarget::Vm(vm_id) => InputCmd::RawBytesVm(vm_id.clone(), r),
                            PumpTarget::Remote(sess_id) => {
                                InputCmd::RawBytesRemote(sess_id.clone(), r)
                            }
                        };
                        let _ = tx_input.send(cmd);
                    }

                    if changed {
                        if sync_hold {
                            pending_notify = true;
                            if sync_deadline.is_none() {
                                sync_deadline = Some(std::time::Instant::now() + MAX_SYNC_HOLD);
                            }
                        } else {
                            sync_deadline = None;
                            pending_notify = false;
                            notify_term_signal(&signal);
                        }
                    } else if !sync_hold && pending_notify {
                        sync_deadline = None;
                        pending_notify = false;
                        notify_term_signal(&signal);
                    }
                }
                if pending_notify {
                    notify_term_signal(&signal);
                }
            });
    }

    fn make_local_dummy_profile(id: u32) -> VmProfile {
        VmProfile {
            id: format!("local:{id}"),
            name: "Android Terminal".into(),
            distro_id: "local".into(),
            backend: BackendKind::DiagnosticShell,
            vcpus: 1,
            memory_mb: 0,
            disk_size_mb: 0,
            disk_path: String::new(),
            kernel_path: None,
            initrd_path: None,
            cmdline: String::new(),
            net_enabled: false,
            port_forwards: String::new(),
            lan_expose: false,
            hostname: default_hostname(),
            guest_ip: default_guest_ip(),
            gateway_ip: default_gateway_ip(),
            dns_servers: default_dns_servers(),
            mac_address: default_mac_address(),
            isolate_host_loopback: false,
            disk_readonly: false,
            shared_folder_enabled: false,
            auto_bootstrap: false,
            init_mode: default_init_mode(),
            extra_env: String::new(),
            startup_cmd: String::new(),
            created_at_epoch: now_epoch(),
            status: "running".into(),
        }
    }

    pub fn list_local_sessions(&self) -> Vec<LocalSessionInfo> {
        let cur = self.active_tab.lock().ok().and_then(|g| g.clone());
        let Ok(list) = self.local_sessions.lock() else {
            return Vec::new();
        };
        list.iter()
            .map(|s| {
                let running = s
                    .backend
                    .lock()
                    .map(|b| b.state() == VmState::Running)
                    .unwrap_or(false);
                LocalSessionInfo {
                    id: s.id,
                    title: s.title.clone(),
                    running,
                    active: cur == Some(ActiveTab::Local(s.id)),
                }
            })
            .collect()
    }

    pub fn list_terminal_tabs(&self) -> Vec<TerminalTabInfo> {
        let cur = self.active_tab.lock().ok().and_then(|g| g.clone());
        let mut out = Vec::new();
        if let Ok(list) = self.local_sessions.lock() {
            for s in list.iter() {
                let running = s
                    .backend
                    .lock()
                    .map(|b| b.state() == VmState::Running)
                    .unwrap_or(false);
                out.push(TerminalTabInfo {
                    key: format!("local:{}", s.id),
                    kind: "local".into(),
                    id: s.id.to_string(),
                    title: s.title.clone(),
                    backend: BackendKind::DiagnosticShell.as_str().into(),
                    running,
                    active: cur == Some(ActiveTab::Local(s.id)),
                    host_id: None,
                });
            }
        }
        if let Ok(list) = self.running_vms.lock() {
            for v in list.iter() {
                let running = v
                    .backend
                    .lock()
                    .map(|b| b.state() == VmState::Running)
                    .unwrap_or(false);
                out.push(TerminalTabInfo {
                    key: format!("vm:{}", v.vm_id),
                    kind: "vm".into(),
                    id: v.vm_id.clone(),
                    title: v.vm_name.clone(),
                    backend: v.backend_kind.as_str().into(),
                    running,
                    active: matches!(cur, Some(ActiveTab::Vm(ref id)) if id == &v.vm_id),
                    host_id: None,
                });
            }
        }
        if let Ok(list) = self.running_remotes.lock() {
            for r in list.iter() {
                let running = r
                    .backend
                    .lock()
                    .map(|b| b.state() == VmState::Running)
                    .unwrap_or(false);
                out.push(TerminalTabInfo {
                    key: format!("remote:{}", r.session_id),
                    kind: "remote".into(),
                    id: r.session_id.clone(),
                    title: r.title.clone(),
                    backend: r.backend_kind.as_str().into(),
                    running,
                    active: matches!(cur, Some(ActiveTab::Remote(ref id)) if id == &r.session_id),
                    host_id: Some(r.host_id.clone()),
                });
            }
        }
        out
    }

    pub fn select_terminal_tab(&self, key: &str) -> Result<TerminalTabInfo, String> {
        if let Some(id_str) = key.strip_prefix("local:") {
            let id = id_str
                .parse::<u32>()
                .map_err(|_| format!("ID sesi lokal tidak valid: '{key}'"))?;
            let info = self.select_local_session(id)?;
            return Ok(TerminalTabInfo {
                key: format!("local:{}", info.id),
                kind: "local".into(),
                id: info.id.to_string(),
                title: info.title,
                backend: BackendKind::DiagnosticShell.as_str().into(),
                running: info.running,
                active: true,
                host_id: None,
            });
        }
        if let Some(vm_id) = key.strip_prefix("vm:") {
            let found = self.running_vms.lock().ok().and_then(|list| {
                list.iter().find(|v| v.vm_id == vm_id).map(|v| {
                    let running = v
                        .backend
                        .lock()
                        .map(|b| b.state() == VmState::Running)
                        .unwrap_or(false);
                    (
                        v.vm_name.clone(),
                        v.backend_kind,
                        running,
                        Arc::clone(&v.term),
                    )
                })
            });
            let Some((vm_name, backend_kind, running, term_arc)) = found else {
                return Err(format!("Tab VM '{vm_id}' tidak sedang berjalan."));
            };
            if let Ok(mut active) = self.active_tab.lock() {
                *active = Some(ActiveTab::Vm(vm_id.to_owned()));
            }
            self.bump_term_revision(&term_arc);
            return Ok(TerminalTabInfo {
                key: format!("vm:{vm_id}"),
                kind: "vm".into(),
                id: vm_id.to_owned(),
                title: vm_name,
                backend: backend_kind.as_str().into(),
                running,
                active: true,
                host_id: None,
            });
        }
        if let Some(sess_id) = key.strip_prefix("remote:") {
            let found = self.running_remotes.lock().ok().and_then(|list| {
                list.iter().find(|r| r.session_id == sess_id).map(|r| {
                    let running = r
                        .backend
                        .lock()
                        .map(|b| b.state() == VmState::Running)
                        .unwrap_or(false);
                    (
                        r.host_id.clone(),
                        r.title.clone(),
                        r.backend_kind,
                        running,
                        Arc::clone(&r.term),
                    )
                })
            });
            let Some((host_id, title, backend_kind, running, term_arc)) = found else {
                return Err(format!("Tab remote '{sess_id}' tidak ditemukan."));
            };
            if let Ok(mut active) = self.active_tab.lock() {
                *active = Some(ActiveTab::Remote(sess_id.to_owned()));
            }
            self.bump_term_revision(&term_arc);
            return Ok(TerminalTabInfo {
                key: format!("remote:{sess_id}"),
                kind: "remote".into(),
                id: sess_id.to_owned(),
                title,
                backend: backend_kind.as_str().into(),
                running,
                active: true,
                host_id: Some(host_id),
            });
        }
        Err(format!("Key tab tidak valid: '{key}'"))
    }

    pub fn new_local_session(&self) -> Result<LocalSessionInfo, String> {
        let count = self.local_sessions.lock().map(|l| l.len()).unwrap_or(0);
        if count >= MAX_LOCAL_SESSIONS {
            return Err(format!("Maksimal {MAX_LOCAL_SESSIONS} sesi terminal lokal."));
        }
        let id = self.next_local_id.fetch_add(1, Ordering::AcqRel);
        let title = format!("#{id} sh");
        let (cols, rows) = self.current_size();
        let sess_term = Arc::new(Mutex::new(TerminalEmulator::new(cols, rows)));
        let (tx_out, rx_out) = mpsc::channel::<Vec<u8>>();
        self.spawn_output_pump_for(Arc::clone(&sess_term), PumpTarget::Local(id), rx_out);

        let dummy = Self::make_local_dummy_profile(id);
        let mut backend: Box<dyn VmBackend> = Box::new(AndroidShellBackend::new(
            AndroidShellContext {
                data_dir: self.data_dir.clone(),
                native_lib_dir: self.native_lib_dir.clone(),
                probe: self.probe.clone(),
                vms: Arc::clone(&self.vms),
                shared_storage_dir: Arc::clone(&self.shared_storage_dir),
            },
        ));
        if backend.start(&dummy, tx_out.clone(), cols, rows).is_err() {
            let mut fallback = self.make_local_diag_backend();
            let _ = fallback.start(&dummy, tx_out, cols, rows);
            backend = fallback;
        }
        let running = backend.state() == VmState::Running;
        let backend_arc = Arc::new(Mutex::new(backend));

        if let Ok(mut list) = self.local_sessions.lock() {
            list.push(LocalTerminalSession {
                id,
                title: title.clone(),
                term: Arc::clone(&sess_term),
                backend: backend_arc,
            });
        }
        if let Ok(mut active) = self.active_tab.lock() {
            *active = Some(ActiveTab::Local(id));
        }
        self.bump_term_revision(&sess_term);

        Ok(LocalSessionInfo {
            id,
            title,
            running,
            active: true,
        })
    }

    pub fn select_local_session(&self, id: u32) -> Result<LocalSessionInfo, String> {
        let found = self.local_sessions.lock().ok().and_then(|list| {
            list.iter().find(|s| s.id == id).map(|s| {
                let running = s
                    .backend
                    .lock()
                    .map(|b| b.state() == VmState::Running)
                    .unwrap_or(false);
                (s.title.clone(), running, Arc::clone(&s.term))
            })
        });
        let Some((title, running, term_arc)) = found else {
            return Err(format!("Sesi terminal #{id} tidak ditemukan."));
        };
        if let Ok(mut active) = self.active_tab.lock() {
            *active = Some(ActiveTab::Local(id));
        }
        self.bump_term_revision(&term_arc);
        Ok(LocalSessionInfo {
            id,
            title,
            running,
            active: true,
        })
    }

    fn fallback_after_tab_removed(&self) {
        let next_local = self
            .local_sessions
            .lock()
            .ok()
            .and_then(|list| list.last().map(|s| (s.id, Arc::clone(&s.term))));
        if let Some((next_id, next_term)) = next_local {
            if let Ok(mut active) = self.active_tab.lock() {
                *active = Some(ActiveTab::Local(next_id));
            }
            self.bump_term_revision(&next_term);
            return;
        }
        let next_vm = self
            .running_vms
            .lock()
            .ok()
            .and_then(|list| list.last().map(|v| (v.vm_id.clone(), Arc::clone(&v.term))));
        if let Some((vm_id, vm_term)) = next_vm {
            if let Ok(mut active) = self.active_tab.lock() {
                *active = Some(ActiveTab::Vm(vm_id));
            }
            self.bump_term_revision(&vm_term);
            return;
        }
        let next_remote = self
            .running_remotes
            .lock()
            .ok()
            .and_then(|list| list.last().map(|r| (r.session_id.clone(), Arc::clone(&r.term))));
        if let Some((sess_id, rem_term)) = next_remote {
            if let Ok(mut active) = self.active_tab.lock() {
                *active = Some(ActiveTab::Remote(sess_id));
            }
            self.bump_term_revision(&rem_term);
            return;
        }
        if let Ok(mut active) = self.active_tab.lock() {
            *active = None;
        }
        let _ = self.new_local_session();
    }

    pub fn close_local_session(&self, id: u32) -> Result<(), String> {
        let removed = {
            let Ok(mut list) = self.local_sessions.lock() else {
                return Err("Gagal mengunci daftar sesi.".into());
            };
            let Some(pos) = list.iter().position(|s| s.id == id) else {
                return Err(format!("Sesi terminal #{id} tidak ditemukan."));
            };
            list.remove(pos)
        };
        if let Ok(mut b) = removed.backend.lock() {
            b.stop();
        }
        let was_active = self
            .active_tab
            .lock()
            .ok()
            .map(|g| *g == Some(ActiveTab::Local(id)))
            .unwrap_or(false);
        let no_tabs_left = self.local_sessions.lock().map(|l| l.is_empty()).unwrap_or(true)
            && self.running_vms.lock().map(|l| l.is_empty()).unwrap_or(true)
            && self.running_remotes.lock().map(|l| l.is_empty()).unwrap_or(true);
        if was_active || no_tabs_left {
            self.fallback_after_tab_removed();
        }
        Ok(())
    }

    pub fn start_diagnostic_shell(&self) -> StartVmResponse {
        let existing = {
            let cur = self.active_tab.lock().ok().and_then(|g| g.clone());
            let preferred_id = match cur {
                Some(ActiveTab::Local(id)) => Some(id),
                _ => None,
            };
            self.local_sessions.lock().ok().and_then(|list| {
                preferred_id
                    .and_then(|id| list.iter().find(|s| s.id == id))
                    .or_else(|| list.first())
                    .map(|s| (s.id, Arc::clone(&s.term)))
            })
        };
        let target_id = if let Some((id, term_arc)) = existing {
            if let Ok(mut active) = self.active_tab.lock() {
                *active = Some(ActiveTab::Local(id));
            }
            self.bump_term_revision(&term_arc);
            id
        } else {
            self.new_local_session().map(|s| s.id).unwrap_or(1)
        };
        StartVmResponse {
            ok: true,
            vm_id: format!("local:{target_id}"),
            active_backend: BackendKind::DiagnosticShell,
            message: "Android Terminal aktif.".into(),
            avf_launch_spec: None,
        }
    }

    pub fn start_vm(&self, vm_id: &str, backend_override: BackendKind) -> StartVmResponse {
        let profile = {
            let guard = self.vms.lock().unwrap();
            guard.iter().find(|v| v.id == vm_id).cloned()
        };
        let Some(profile) = profile else {
            return StartVmResponse {
                ok: false,
                vm_id: vm_id.into(),
                active_backend: BackendKind::DiagnosticShell,
                message: format!("VM '{vm_id}' tidak ditemukan."),
                avf_launch_spec: None,
            };
        };

        // Never double-mount the same VM disk: focus it if running, else clear stale entry.
        let existing_running = {
            let mut list = self.running_vms.lock().unwrap();
            if let Some(pos) = list.iter().position(|v| v.vm_id == vm_id) {
                let is_alive = list[pos]
                    .backend
                    .lock()
                    .map(|b| b.state() == VmState::Running)
                    .unwrap_or(false);
                if is_alive {
                    Some((list[pos].backend_kind, Arc::clone(&list[pos].term)))
                } else {
                    let stale = list.remove(pos);
                    drop(list);
                    if let Ok(mut b) = stale.backend.lock() {
                        b.stop();
                    }
                    None
                }
            } else {
                None
            }
        };
        if let Some((kind, term_arc)) = existing_running {
            if let Ok(mut active) = self.active_tab.lock() {
                *active = Some(ActiveTab::Vm(vm_id.to_owned()));
            }
            self.bump_term_revision(&term_arc);
            return StartVmResponse {
                ok: true,
                vm_id: vm_id.to_owned(),
                active_backend: kind,
                message: "Beralih ke VM yang sudah berjalan.".into(),
                avf_launch_spec: None,
            };
        }

        let running_count = self.running_vms.lock().map(|l| l.len()).unwrap_or(0);
        if running_count >= MAX_RUNNING_VMS {
            return StartVmResponse {
                ok: false,
                vm_id: vm_id.into(),
                active_backend: BackendKind::DiagnosticShell,
                message: format!("Maksimal {MAX_RUNNING_VMS} VM berjalan bersamaan."),
                avf_launch_spec: None,
            };
        }

        let chosen = if backend_override != BackendKind::Auto {
            backend_override
        } else {
            self.resolve_backend(profile.backend)
        };

        let (cols, rows) = self.current_size();
        let vm_term = Arc::new(Mutex::new(TerminalEmulator::new(cols, rows)));
        let (tx_out, rx_out) = mpsc::channel::<Vec<u8>>();
        self.spawn_output_pump_for(
            Arc::clone(&vm_term),
            PumpTarget::Vm(profile.id.clone()),
            rx_out,
        );

        let mut backend = self.make_backend(chosen);
        match backend.start(&profile, tx_out, cols, rows) {
            Ok(()) => {
                let avf_spec = backend.avf_launch_spec_json();
                let backend_arc = Arc::new(Mutex::new(backend));
                if let Ok(mut list) = self.running_vms.lock() {
                    list.push(RunningVmSession {
                        vm_id: profile.id.clone(),
                        vm_name: profile.name.clone(),
                        backend_kind: chosen,
                        term: Arc::clone(&vm_term),
                        backend: backend_arc,
                    });
                }
                if let Ok(mut active) = self.active_tab.lock() {
                    *active = Some(ActiveTab::Vm(profile.id.clone()));
                }
                self.bump_term_revision(&vm_term);
                StartVmResponse {
                    ok: true,
                    vm_id: profile.id,
                    active_backend: chosen,
                    message: format!("Backend {} aktif.", chosen.display_name()),
                    avf_launch_spec: avf_spec,
                }
            }
            Err(e) => {
                let err_msg = e.to_string();
                let mut diag = self.start_diagnostic_shell();
                let term_arc = self.active_terminal_arc();
                if let Ok(mut t) = term_arc.lock() {
                    t.feed_str(&format!(
                        "\r\n\x1b[1;33m[Fallback]\x1b[0m Backend {} gagal: {}\r\n",
                        chosen.display_name(),
                        err_msg
                    ));
                }
                self.bump_term_revision(&term_arc);
                diag.ok = false;
                diag.message = err_msg;
                diag
            }
        }
    }

    pub fn stop_vm_by_id(&self, vm_id: &str) -> bool {
        let removed = {
            let Ok(mut list) = self.running_vms.lock() else {
                return false;
            };
            let Some(pos) = list.iter().position(|v| v.vm_id == vm_id) else {
                return false;
            };
            list.remove(pos)
        };
        if let Ok(mut b) = removed.backend.lock() {
            b.stop();
        }
        let was_active = self
            .active_tab
            .lock()
            .ok()
            .map(|g| matches!(g.as_ref(), Some(ActiveTab::Vm(id)) if id == vm_id))
            .unwrap_or(false);
        if was_active {
            let next_vm = self
                .running_vms
                .lock()
                .ok()
                .and_then(|list| list.last().map(|v| (v.vm_id.clone(), Arc::clone(&v.term))));
            if let Some((next_id, next_term)) = next_vm {
                if let Ok(mut active) = self.active_tab.lock() {
                    *active = Some(ActiveTab::Vm(next_id));
                }
                self.bump_term_revision(&next_term);
            } else {
                self.fallback_after_tab_removed();
            }
        }
        true
    }

    pub fn stop_vm(&self) {
        let cur = self.active_tab.lock().ok().and_then(|g| g.clone());
        match cur {
            Some(ActiveTab::Vm(vm_id)) => {
                let _ = self.stop_vm_by_id(&vm_id);
            }
            Some(ActiveTab::Remote(sess_id)) => {
                let _ = self.disconnect_remote_session(&sess_id);
            }
            _ => {
                self.stop_all_vms();
            }
        }
    }

    pub fn stop_all_vms(&self) {
        let drained: Vec<RunningVmSession> = self
            .running_vms
            .lock()
            .map(|mut list| list.drain(..).collect())
            .unwrap_or_default();
        for vm in drained {
            if let Ok(mut b) = vm.backend.lock() {
                b.stop();
            }
        }
        let was_vm_active = self
            .active_tab
            .lock()
            .ok()
            .map(|g| matches!(g.as_ref(), Some(ActiveTab::Vm(_))))
            .unwrap_or(false);
        if was_vm_active {
            self.fallback_after_tab_removed();
        }
    }

    pub fn active_state(&self) -> ActiveStateSnapshot {
        let cur = self.active_tab.lock().ok().and_then(|g| g.clone());
        let (terminal_cols, terminal_rows) = self.active_terminal_arc().lock().unwrap().size();
        match cur {
            Some(ActiveTab::Vm(vm_id)) => {
                if let Some((name, kind, state)) = self.running_vms.lock().ok().and_then(|list| {
                    list.iter().find(|v| v.vm_id == vm_id).map(|v| {
                        let st = v
                            .backend
                            .lock()
                            .map(|b| b.state())
                            .unwrap_or(VmState::Stopped);
                        (v.vm_name.clone(), v.backend_kind, st)
                    })
                }) {
                    return ActiveStateSnapshot {
                        vm_id: Some(vm_id),
                        vm_name: Some(name),
                        backend: kind,
                        state,
                        terminal_cols,
                        terminal_rows,
                    };
                }
            }
            Some(ActiveTab::Local(id)) => {
                let state = self
                    .local_sessions
                    .lock()
                    .ok()
                    .and_then(|list| {
                        list.iter()
                            .find(|s| s.id == id)
                            .and_then(|s| s.backend.lock().ok().map(|b| b.state()))
                    })
                    .unwrap_or(VmState::Stopped);
                return ActiveStateSnapshot {
                    vm_id: Some(format!("local:{id}")),
                    vm_name: Some("Android Terminal".into()),
                    backend: BackendKind::DiagnosticShell,
                    state,
                    terminal_cols,
                    terminal_rows,
                };
            }
            Some(ActiveTab::Remote(sess_id)) => {
                if let Some((title, kind, state)) = self.running_remotes.lock().ok().and_then(|list| {
                    list.iter().find(|r| r.session_id == sess_id).map(|r| {
                        let st = r
                            .backend
                            .lock()
                            .map(|b| b.state())
                            .unwrap_or(VmState::Stopped);
                        (r.title.clone(), r.backend_kind, st)
                    })
                }) {
                    return ActiveStateSnapshot {
                        vm_id: Some(format!("remote:{sess_id}")),
                        vm_name: Some(title),
                        backend: kind,
                        state,
                        terminal_cols,
                        terminal_rows,
                    };
                }
            }
            None => {}
        }
        ActiveStateSnapshot {
            vm_id: None,
            vm_name: Some("Android Terminal".into()),
            backend: BackendKind::DiagnosticShell,
            state: VmState::Stopped,
            terminal_cols,
            terminal_rows,
        }
    }

    pub fn write_input(&self, bytes: &[u8]) {
        let _ = self.tx_input.send(InputCmd::UserBytes(bytes.to_vec()));
    }

    pub fn resize_terminal(&self, cols: usize, rows: usize) {
        if let Ok(mut sz) = self.last_size.lock() {
            *sz = (cols, rows);
        }
        let mut changed = self
            .term
            .lock()
            .map(|mut t| t.resize(cols, rows))
            .unwrap_or(false);
        let vm_items: Vec<(Arc<Mutex<TerminalEmulator>>, Arc<Mutex<Box<dyn VmBackend>>>)> = self
            .running_vms
            .lock()
            .map(|list| {
                list.iter()
                    .map(|v| (Arc::clone(&v.term), Arc::clone(&v.backend)))
                    .collect()
            })
            .unwrap_or_default();
        for (vt, vb) in vm_items {
            if vt.lock().map(|mut t| t.resize(cols, rows)).unwrap_or(false) {
                changed = true;
            }
            if let Ok(mut b) = vb.lock() {
                b.resize(cols, rows);
            }
        }
        let locals: Vec<(Arc<Mutex<TerminalEmulator>>, Arc<Mutex<Box<dyn VmBackend>>>)> = self
            .local_sessions
            .lock()
            .map(|list| {
                list.iter()
                    .map(|s| (Arc::clone(&s.term), Arc::clone(&s.backend)))
                    .collect()
            })
            .unwrap_or_default();
        for (lt, lb) in locals {
            if lt.lock().map(|mut t| t.resize(cols, rows)).unwrap_or(false) {
                changed = true;
            }
            if let Ok(mut b) = lb.lock() {
                b.resize(cols, rows);
            }
        }
        let remotes: Vec<(Arc<Mutex<TerminalEmulator>>, Arc<Mutex<Box<dyn VmBackend>>>)> = self
            .running_remotes
            .lock()
            .map(|list| {
                list.iter()
                    .map(|r| (Arc::clone(&r.term), Arc::clone(&r.backend)))
                    .collect()
            })
            .unwrap_or_default();
        for (rt, rb) in remotes {
            if rt.lock().map(|mut t| t.resize(cols, rows)).unwrap_or(false) {
                changed = true;
            }
            if let Ok(mut b) = rb.lock() {
                b.resize(cols, rows);
            }
        }
        if changed {
            notify_term_signal(&self.term_signal);
        }
    }

    pub fn scroll_viewport(&self, delta_lines: isize) {
        let term_arc = self.active_terminal_arc();
        let changed = term_arc
            .lock()
            .map(|mut t| t.scroll_viewport(delta_lines))
            .unwrap_or(false);
        if changed {
            notify_term_signal(&self.term_signal);
        }
    }

    pub fn poll_snapshot(&self, last_revision: u64) -> Option<Vec<u8>> {
        let term_arc = self.active_terminal_arc();
        let t = term_arc.lock().ok()?;
        if t.revision() == last_revision {
            return None;
        }
        Some(t.snapshot_bytes())
    }

    pub fn wait_for_update(&self, last_revision: u64, timeout_ms: u64) -> bool {
        let term_arc = self.active_terminal_arc();
        if let Ok(t) = term_arc.lock() {
            if t.revision() != last_revision || t.has_clipboard_event() {
                return true;
            }
        }
        let (lock, cvar) = &*self.term_signal;
        let Ok(guard) = lock.lock() else {
            return false;
        };
        let seq = *guard;
        // Re-check active term under signal lock (strict order: term_signal -> term) to prevent lost wakeups.
        if let Ok(t) = term_arc.lock() {
            if t.revision() != last_revision || t.has_clipboard_event() {
                return true;
            }
        }
        let timeout = Duration::from_millis(timeout_ms.clamp(1, 5000));
        match cvar.wait_timeout_while(guard, timeout, |cur| *cur == seq) {
            Ok((guard, _)) => *guard != seq,
            Err(_) => false,
        }
    }

    pub fn wake_waiter(&self) {
        notify_term_signal(&self.term_signal);
    }

    fn active_or_first_avf_backend(&self) -> Option<Arc<Mutex<Box<dyn VmBackend>>>> {
        let cur = self.active_tab.lock().ok().and_then(|g| g.clone());
        let list = self.running_vms.lock().ok()?;
        if let Some(ActiveTab::Vm(vm_id)) = cur {
            if let Some(v) = list
                .iter()
                .find(|v| v.vm_id == vm_id && v.backend_kind == BackendKind::Avf)
            {
                return Some(Arc::clone(&v.backend));
            }
        }
        list.iter()
            .find(|v| v.backend_kind == BackendKind::Avf)
            .map(|v| Arc::clone(&v.backend))
    }

    pub fn avf_push_output(&self, bytes: &[u8]) {
        if let Some(b_arc) = self.active_or_first_avf_backend() {
            if let Ok(mut b) = b_arc.lock() {
                b.push_avf_output(bytes);
            }
        }
    }

    pub fn avf_poll_input(&self) -> Option<Vec<u8>> {
        let b_arc = self.active_or_first_avf_backend()?;
        let data = b_arc.lock().ok()?.take_avf_input();
        if data.is_empty() {
            None
        } else {
            Some(data)
        }
    }

    pub fn poll_clipboard_event(&self) -> Option<ClipboardEvent> {
        self.active_terminal_arc()
            .lock()
            .ok()?
            .take_clipboard_event()
    }

    pub fn respond_clipboard_read(&self, selection: &str, text: &str) {
        let bytes = TerminalEmulator::encode_osc52_response(selection, text);
        let cur = self.active_tab.lock().ok().and_then(|g| g.clone());
        match cur {
            Some(ActiveTab::Vm(vm_id)) => {
                let _ = self.tx_input.send(InputCmd::RawBytesVm(vm_id, bytes));
            }
            Some(ActiveTab::Local(id)) => {
                let _ = self.tx_input.send(InputCmd::RawBytesLocal(id, bytes));
            }
            Some(ActiveTab::Remote(sess_id)) => {
                let _ = self.tx_input.send(InputCmd::RawBytesRemote(sess_id, bytes));
            }
            None => {}
        }
    }

    pub fn send_bytes_to_tab(&self, tab_key: &str, bytes: &[u8]) -> Result<(), String> {
        if let Some(id_str) = tab_key.strip_prefix("local:") {
            let id = id_str
                .parse::<u32>()
                .map_err(|_| format!("ID sesi lokal tidak valid: '{tab_key}'"))?;
            self.tx_input
                .send(InputCmd::RawBytesLocal(id, bytes.to_vec()))
                .map_err(|e| e.to_string())?;
            return Ok(());
        }
        if let Some(vm_id) = tab_key.strip_prefix("vm:") {
            self.tx_input
                .send(InputCmd::RawBytesVm(vm_id.to_owned(), bytes.to_vec()))
                .map_err(|e| e.to_string())?;
            return Ok(());
        }
        if let Some(sess_id) = tab_key.strip_prefix("remote:") {
            self.tx_input
                .send(InputCmd::RawBytesRemote(sess_id.to_owned(), bytes.to_vec()))
                .map_err(|e| e.to_string())?;
            return Ok(());
        }
        Err(format!("Key tab tidak dikenal: '{tab_key}'"))
    }

    // --- Remote Hosts, Keys, Known Hosts, Snippets ---

    pub fn list_remote_hosts(&self) -> Vec<RemoteHostProfile> {
        remote::load_hosts(&self.data_dir)
    }

    pub fn save_remote_host(
        &self,
        profile: RemoteHostProfile,
    ) -> Result<RemoteHostProfile, String> {
        remote::save_host(&self.data_dir, profile)
    }

    pub fn delete_remote_host(&self, host_id: &str) -> Result<(), String> {
        remote::delete_host(&self.data_dir, host_id)
    }

    pub fn list_ssh_keys(&self) -> Vec<SshKeyMeta> {
        remote::load_keys(&self.data_dir)
    }

    pub fn generate_ssh_key(
        &self,
        name: &str,
        algorithm: &str,
        passphrase: &str,
    ) -> Result<(SshKeyMeta, zeroize::Zeroizing<String>), String> {
        let (meta, pem) = remote::generate_ssh_key(name, algorithm, passphrase)?;
        let saved = remote::save_key_meta(&self.data_dir, meta)?;
        Ok((saved, pem))
    }

    pub fn import_ssh_key(
        &self,
        name: &str,
        private_key_pem: &str,
        passphrase: &str,
    ) -> Result<(SshKeyMeta, zeroize::Zeroizing<String>), String> {
        let (meta, pem) = remote::inspect_private_key(name, private_key_pem, passphrase)?;
        let saved = remote::save_key_meta(&self.data_dir, meta)?;
        Ok((saved, pem))
    }

    pub fn delete_ssh_key(&self, key_id: &str) -> Result<(), String> {
        remote::delete_key_meta(&self.data_dir, key_id)
    }

    pub fn list_known_hosts(&self) -> Vec<KnownHostEntry> {
        remote::list_known_hosts(&self.data_dir)
    }

    pub fn trust_known_host(
        &self,
        host_port: &str,
        algorithm: &str,
        fingerprint: &str,
    ) -> Result<KnownHostEntry, String> {
        remote::trust_known_host(&self.data_dir, host_port, algorithm, fingerprint)
    }

    pub fn delete_known_host(&self, host_port: &str) -> Result<(), String> {
        remote::delete_known_host(&self.data_dir, host_port)
    }

    pub fn list_snippets(&self) -> Vec<SnippetEntry> {
        remote::load_snippets(&self.data_dir)
    }

    pub fn save_snippet(&self, snippet: SnippetEntry) -> Result<SnippetEntry, String> {
        remote::save_snippet(&self.data_dir, snippet)
    }

    pub fn delete_snippet(&self, snippet_id: &str) -> Result<(), String> {
        remote::delete_snippet(&self.data_dir, snippet_id)
    }

    pub fn deploy_ssh_public_key(
        &self,
        host_id: &str,
        secrets: &SshSecrets,
        host_key_policy: HostKeyPolicy,
        public_key_line: &str,
    ) -> Result<String, SshConnectError> {
        let profile = self
            .list_remote_hosts()
            .into_iter()
            .find(|h| h.id == host_id)
            .ok_or_else(|| SshConnectError::Message("Host tidak ditemukan.".into()))?;
        ssh_deploy_pubkey(
            &self.tokio_rt,
            &self.data_dir,
            &profile,
            secrets,
            host_key_policy,
            public_key_line,
        )
    }

    // --- Remote SSH Sessions ---

    pub fn connect_remote_host(
        &self,
        host_id: &str,
        secrets: &SshSecrets,
        host_key_policy: HostKeyPolicy,
    ) -> Result<TerminalTabInfo, SshConnectError> {
        let profile = self
            .list_remote_hosts()
            .into_iter()
            .find(|h| h.id == host_id)
            .ok_or_else(|| SshConnectError::Message("Host tidak ditemukan.".into()))?;

        let count = self.running_remotes.lock().map(|l| l.len()).unwrap_or(0);
        if count >= MAX_REMOTE_SESSIONS {
            return Err(SshConnectError::Message(format!(
                "Maksimal {MAX_REMOTE_SESSIONS} sesi remote bersamaan."
            )));
        }

        let (prefix, (cols, rows)) = (
            match profile.protocol.as_str() {
                "mosh" => "mosh",
                "telnet" => "telnet",
                _ => "ssh",
            },
            self.current_size(),
        );
        let session_id = remote::generate_id(prefix);
        let rem_term = Arc::new(Mutex::new(TerminalEmulator::new(cols, rows)));
        let (tx_out, rx_out) = mpsc::channel::<Vec<u8>>();

        let (backend_box, active_kind): (Box<dyn VmBackend>, BackendKind) =
            match profile.protocol.as_str() {
                "telnet" => {
                    let b = TelnetBackend::connect_session(
                        &self.tokio_rt,
                        &profile,
                        tx_out,
                        cols,
                        rows,
                    )
                    .map_err(SshConnectError::Message)?;
                    (Box::new(b), BackendKind::RemoteTelnet)
                }
                "mosh" => {
                    match MoshBackend::connect_session(
                        &self.tokio_rt,
                        &self.data_dir,
                        &profile,
                        secrets,
                        host_key_policy,
                        tx_out.clone(),
                        cols,
                        rows,
                    ) {
                        Ok(b) => (Box::new(b), BackendKind::RemoteMosh),
                        Err(MoshBootstrapError::Ssh(e)) => return Err(e),
                        Err(MoshBootstrapError::Fatal(msg)) => {
                            return Err(SshConnectError::Message(msg))
                        }
                        Err(MoshBootstrapError::ServerMissing(reason)) => {
                            if !profile.mosh_fallback_ssh {
                                return Err(SshConnectError::Message(format!(
                                    "Mosh gagal: {reason}"
                                )));
                            }
                            let _ = tx_out.send(
                                format!(
                                    "\x1b[33m[Mosh fallback ke SSH: {reason}]\x1b[0m\r\n"
                                )
                                .into_bytes(),
                            );
                            let ssh_b = SshBackend::connect_session(
                                &self.tokio_rt,
                                &self.data_dir,
                                &profile,
                                secrets,
                                host_key_policy,
                                tx_out,
                                cols,
                                rows,
                            )?;
                            (Box::new(ssh_b), BackendKind::RemoteSsh)
                        }
                    }
                }
                _ => {
                    let b = SshBackend::connect_session(
                        &self.tokio_rt,
                        &self.data_dir,
                        &profile,
                        secrets,
                        host_key_policy,
                        tx_out,
                        cols,
                        rows,
                    )?;
                    (Box::new(b), BackendKind::RemoteSsh)
                }
            };

        self.spawn_output_pump_for(
            Arc::clone(&rem_term),
            PumpTarget::Remote(session_id.clone()),
            rx_out,
        );

        let backend_arc: Arc<Mutex<Box<dyn VmBackend>>> = Arc::new(Mutex::new(backend_box));
        let title = profile.name.clone();
        if let Ok(mut list) = self.running_remotes.lock() {
            list.push(RunningRemoteSession {
                session_id: session_id.clone(),
                host_id: profile.id.clone(),
                title: title.clone(),
                backend_kind: active_kind,
                term: Arc::clone(&rem_term),
                backend: backend_arc,
            });
        }
        if let Ok(mut active) = self.active_tab.lock() {
            *active = Some(ActiveTab::Remote(session_id.clone()));
        }
        self.bump_term_revision(&rem_term);

        if let Some(snip_id) = profile.startup_snippet_id.as_deref() {
            if let Some(snippet) = self.list_snippets().into_iter().find(|s| s.id == snip_id) {
                let mut payload = snippet.command;
                if snippet.auto_enter && !payload.ends_with('\n') && !payload.ends_with('\r') {
                    payload.push('\r');
                }
                let tx_in = self.tx_input.clone();
                let sid = session_id.clone();
                self.tokio_rt.spawn(async move {
                    tokio::time::sleep(Duration::from_millis(350)).await;
                    let _ = tx_in.send(InputCmd::RawBytesRemote(sid, payload.into_bytes()));
                });
            }
        }

        Ok(TerminalTabInfo {
            key: format!("remote:{session_id}"),
            kind: "remote".into(),
            id: session_id,
            title,
            backend: active_kind.as_str().into(),
            running: true,
            active: true,
            host_id: Some(profile.id),
        })
    }

    pub fn disconnect_remote_session(&self, session_id: &str) -> bool {
        let removed = {
            let Ok(mut list) = self.running_remotes.lock() else {
                return false;
            };
            let Some(pos) = list.iter().position(|r| r.session_id == session_id) else {
                return false;
            };
            list.remove(pos)
        };
        if let Ok(mut b) = removed.backend.lock() {
            b.stop();
        }
        let was_active = self
            .active_tab
            .lock()
            .ok()
            .map(|g| matches!(g.as_ref(), Some(ActiveTab::Remote(id)) if id == session_id))
            .unwrap_or(false);
        if was_active {
            self.fallback_after_tab_removed();
        }
        true
    }

    pub fn disconnect_all_remote_sessions(&self) {
        let drained: Vec<RunningRemoteSession> = self
            .running_remotes
            .lock()
            .map(|mut list| list.drain(..).collect())
            .unwrap_or_default();
        for rem in drained {
            if let Ok(mut b) = rem.backend.lock() {
                b.stop();
            }
        }
        self.sftp.disconnect_all(&self.tokio_rt);
        let was_remote_active = self
            .active_tab
            .lock()
            .ok()
            .map(|g| matches!(g.as_ref(), Some(ActiveTab::Remote(_))))
            .unwrap_or(false);
        if was_remote_active {
            self.fallback_after_tab_removed();
        }
    }

    // --- SFTP ---

    pub fn sftp_connect(
        &self,
        host_id: &str,
        secrets: &SshSecrets,
        host_key_policy: HostKeyPolicy,
    ) -> Result<(String, String), SshConnectError> {
        let profile = self
            .list_remote_hosts()
            .into_iter()
            .find(|h| h.id == host_id)
            .ok_or_else(|| SshConnectError::Message("Host tidak ditemukan.".into()))?;
        self.sftp
            .connect(&self.tokio_rt, &self.data_dir, &profile, secrets, host_key_policy)
    }

    pub fn sftp_disconnect(&self, session_id: &str) {
        self.sftp.disconnect(&self.tokio_rt, session_id);
    }

    pub fn sftp_list_dir(
        &self,
        session_id: &str,
        path: &str,
    ) -> Result<(String, Vec<SftpEntryInfo>), String> {
        self.sftp.list_dir(&self.tokio_rt, session_id, path)
    }

    pub fn sftp_mkdir(&self, session_id: &str, path: &str) -> Result<(), String> {
        self.sftp.mkdir(&self.tokio_rt, session_id, path)
    }

    pub fn sftp_rename(
        &self,
        session_id: &str,
        old_path: &str,
        new_path: &str,
    ) -> Result<(), String> {
        self.sftp
            .rename(&self.tokio_rt, session_id, old_path, new_path)
    }

    pub fn sftp_delete(
        &self,
        session_id: &str,
        path: &str,
        is_dir: bool,
    ) -> Result<(), String> {
        self.sftp.delete(&self.tokio_rt, session_id, path, is_dir)
    }

    pub fn sftp_chmod(&self, session_id: &str, path: &str, mode: u32) -> Result<(), String> {
        self.sftp.chmod(&self.tokio_rt, session_id, path, mode)
    }

    pub fn sftp_read_text(
        &self,
        session_id: &str,
        path: &str,
        max_bytes: usize,
    ) -> Result<String, String> {
        self.sftp
            .read_text(&self.tokio_rt, session_id, path, max_bytes)
    }

    pub fn sftp_write_text(
        &self,
        session_id: &str,
        path: &str,
        content: &str,
    ) -> Result<(), String> {
        self.sftp
            .write_text(&self.tokio_rt, session_id, path, content)
    }

    pub fn sftp_start_upload(
        &self,
        session_id: &str,
        local_path: &str,
        remote_path: &str,
    ) -> Result<String, String> {
        self.sftp
            .start_upload(&self.tokio_rt, session_id, local_path, remote_path)
    }

    pub fn sftp_start_download(
        &self,
        session_id: &str,
        remote_path: &str,
        local_path: &str,
    ) -> Result<String, String> {
        self.sftp
            .start_download(&self.tokio_rt, session_id, remote_path, local_path)
    }

    pub fn sftp_transfer_status(&self, transfer_id: &str) -> Option<SftpTransferSnapshot> {
        self.sftp.transfer_status(transfer_id)
    }

    pub fn sftp_cancel_transfer(&self, transfer_id: &str) -> bool {
        self.sftp.cancel_transfer(transfer_id)
    }

    pub fn ssh_connect_err_json(err: SshConnectError) -> serde_json::Value {
        match err {
            SshConnectError::HostKeyRejected(HostKeyCheckOutcome::Unknown {
                host_port,
                algorithm,
                fingerprint,
            }) => serde_json::json!({
                "ok": false,
                "error": format!("Host key baru untuk {host_port} belum dipercaya."),
                "host_key_status": "unknown",
                "host_port": host_port,
                "algorithm": algorithm,
                "fingerprint": fingerprint,
            }),
            SshConnectError::HostKeyRejected(HostKeyCheckOutcome::Mismatch {
                host_port,
                algorithm,
                fingerprint,
                expected_fingerprint,
            }) => serde_json::json!({
                "ok": false,
                "error": format!("PERINGATAN MITM: Host key {host_port} telah berubah!"),
                "host_key_status": "mismatch",
                "host_port": host_port,
                "algorithm": algorithm,
                "fingerprint": fingerprint,
                "expected_fingerprint": expected_fingerprint,
            }),
            other => serde_json::json!({
                "ok": false,
                "error": other.message(),
            }),
        }
    }

    pub fn extract_viewport_text(
        &self,
        start_row: usize,
        start_col: usize,
        end_row: usize,
        end_col: usize,
    ) -> String {
        self.active_terminal_arc()
            .lock()
            .map(|t| t.extract_viewport_text(start_row, start_col, end_row, end_col))
            .unwrap_or_default()
    }

    pub fn visible_text(&self) -> String {
        self.active_terminal_arc().lock().unwrap().visible_text()
    }
}

fn make_alpine_openrc_profile(disk_path: &str, disk_size_mb: u64) -> VmProfile {
    VmProfile {
        id: "alpine-openrc-default".into(),
        name: "Alpine Linux 3.25 (OpenRC)".into(),
        distro_id: "alpine-openrc-arm64".into(),
        backend: BackendKind::UmlArm64,
        vcpus: 2,
        memory_mb: 512,
        disk_size_mb,
        disk_path: disk_path.to_owned(),
        kernel_path: None,
        initrd_path: None,
        cmdline: "init=/bin/sh".into(),
        net_enabled: true,
        port_forwards: default_port_forwards(),
        lan_expose: false,
        hostname: default_hostname(),
        guest_ip: default_guest_ip(),
        gateway_ip: default_gateway_ip(),
        dns_servers: default_dns_servers(),
        mac_address: default_mac_address(),
        isolate_host_loopback: false,
        disk_readonly: false,
        shared_folder_enabled: true,
        auto_bootstrap: true,
        init_mode: "openrc".into(),
        extra_env: String::new(),
        startup_cmd: String::new(),
        created_at_epoch: now_epoch(),
        status: "stopped".into(),
    }
}

fn make_alpine_instant_profile(initrd_path: &str) -> VmProfile {
    VmProfile {
        id: "alpine-uml-instant".into(),
        name: "Alpine ARM64 Instant (Linux 7.2)".into(),
        distro_id: "alpine-uml-instant".into(),
        backend: BackendKind::UmlArm64,
        vcpus: 1,
        memory_mb: 512,
        disk_size_mb: 0,
        disk_path: String::new(),
        kernel_path: None,
        initrd_path: Some(initrd_path.to_owned()),
        cmdline: "rdinit=/bin/sh".into(),
        net_enabled: false,
        port_forwards: default_port_forwards(),
        lan_expose: false,
        hostname: default_hostname(),
        guest_ip: default_guest_ip(),
        gateway_ip: default_gateway_ip(),
        dns_servers: default_dns_servers(),
        mac_address: default_mac_address(),
        isolate_host_loopback: false,
        disk_readonly: false,
        shared_folder_enabled: true,
        auto_bootstrap: true,
        init_mode: default_init_mode(),
        extra_env: String::new(),
        startup_cmd: String::new(),
        created_at_epoch: now_epoch(),
        status: "stopped".into(),
    }
}

const MIN_DOWNLOADED_DISK_BYTES: u64 = 16 * 1024 * 1024;

fn is_valid_disk_file(path: &Path) -> bool {
    std::fs::metadata(path)
        .map(|m| m.is_file() && m.len() >= MIN_DOWNLOADED_DISK_BYTES)
        .unwrap_or(false)
}

fn is_path_inside_dir(path: &Path, dir: &Path) -> bool {
    if let (Ok(c_path), Ok(c_dir)) = (std::fs::canonicalize(path), std::fs::canonicalize(dir)) {
        return c_path.starts_with(&c_dir);
    }
    if let Some(parent) = path.parent() {
        if let (Ok(c_parent), Ok(c_dir)) = (std::fs::canonicalize(parent), std::fs::canonicalize(dir))
        {
            return c_parent.starts_with(&c_dir);
        }
    }
    path.starts_with(dir)
}

fn migrate_pending_downloads_to_images(data_dir: &Path) {
    let downloads_dir = data_dir.join("downloads");
    let images_dir = data_dir.join("images");
    for entry in builtin_distro_catalog() {
        if entry.download_url.is_none() || entry.file_name.ends_with(".gz") {
            continue;
        }
        let dl_path = downloads_dir.join(&entry.file_name);
        let base_path = images_dir.join(&entry.file_name);
        if is_valid_disk_file(&dl_path) && !base_path.exists() {
            let _ = std::fs::create_dir_all(&images_dir);
            if std::fs::rename(&dl_path, &base_path).is_err()
                && sparse_copy_file(&dl_path, &base_path).is_ok()
            {
                let _ = std::fs::remove_file(&dl_path);
            }
        }
    }
}

fn now_epoch() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}
