use crate::backend::avf::AvfBackend;
use crate::backend::kvm::KvmBackend;
use crate::backend::local_diag::{LocalDiagBackend, LocalDiagContext};
use crate::backend::qemu::QemuBackend;
use crate::backend::uml::UmlBackend;
use crate::backend::{VmBackend, VmState};
use crate::config::{
    builtin_distro_catalog, default_port_forwards, normalize_port_forwards, BackendKind,
    DistroCatalogEntry, VmProfile,
};
use crate::disk::{create_sparse_disk, extract_gzip_disk, inspect_disk};
use crate::probe::{probe_device, DeviceProbe, ProbeInput};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use terapp_term::TerminalEmulator;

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

pub struct TerAppRuntime {
    data_dir: PathBuf,
    native_lib_dir: String,
    probe: DeviceProbe,
    vms: Arc<Mutex<Vec<VmProfile>>>,
    term: Arc<Mutex<TerminalEmulator>>,
    backend: Arc<Mutex<Option<Box<dyn VmBackend>>>>,
    active_vm: Arc<Mutex<Option<(String, String, BackendKind)>>>,
}

impl TerAppRuntime {
    pub fn init(data_dir: PathBuf, input: ProbeInput, bundled_initrd_path: Option<String>) -> Self {
        let _ = std::fs::create_dir_all(data_dir.join("disks"));
        let _ = std::fs::create_dir_all(data_dir.join("kernels"));
        let _ = std::fs::create_dir_all(data_dir.join("cache"));
        let _ = std::fs::create_dir_all(data_dir.join("uml_home"));
        let _ = std::fs::create_dir_all(data_dir.join("uml_tmp"));
        crate::backend::cleanup_orphan_uml_processes();

        let probe = probe_device(&input);
        let mut loaded = VmProfile::load_all(&data_dir);
        let mut changed = false;

        if loaded.is_empty() {
            let default_vm = make_default_armbian_profile(&data_dir);
            let _ = create_sparse_disk(Path::new(&default_vm.disk_path), 64);
            loaded.push(default_vm);
            changed = true;
        }

        if let Some(initrd) = bundled_initrd_path.filter(|p| !p.is_empty() && Path::new(p).exists()) {
            if let Some(existing) = loaded.iter_mut().find(|v| v.id == "alpine-uml-instant") {
                if existing.initrd_path.as_deref() != Some(initrd.as_str()) {
                    existing.initrd_path = Some(initrd);
                    changed = true;
                }
            } else {
                loaded.insert(0, make_alpine_instant_profile(&initrd));
                changed = true;
            }
        }

        if sync_downloaded_images(&data_dir, &probe, &mut loaded) {
            changed = true;
        }

        if changed {
            let _ = VmProfile::save_all(&data_dir, &loaded);
        }

        let runtime = Self {
            data_dir,
            native_lib_dir: input.native_lib_dir,
            probe,
            vms: Arc::new(Mutex::new(loaded)),
            term: Arc::new(Mutex::new(TerminalEmulator::new(60, 24))),
            backend: Arc::new(Mutex::new(None)),
            active_vm: Arc::new(Mutex::new(None)),
        };

        // Start recovery shell immediately so user lands in a live Rust terminal
        let _ = runtime.start_diagnostic_shell();
        runtime
    }

    pub fn probe(&self) -> &DeviceProbe {
        &self.probe
    }

    pub fn distro_catalog(&self) -> Vec<DistroCatalogEntry> {
        let mut catalog = builtin_distro_catalog();
        let vms = self.vms.lock().unwrap();
        let disks_dir = self.data_dir.join("disks");
        let downloads_dir = self.data_dir.join("downloads");

        for entry in &mut catalog {
            if entry.id == "alpine-uml-instant" {
                if let Some(vm) = vms.iter().find(|v| v.id == "alpine-uml-instant") {
                    if let Some(initrd) = vm.initrd_path.as_deref() {
                        if !initrd.is_empty() && Path::new(initrd).exists() {
                            entry.downloaded = true;
                            entry.local_path = Some(initrd.to_owned());
                            continue;
                        }
                    }
                }
            }

            let disk_name = entry.file_name.trim_end_matches(".gz");
            let disk_candidate = disks_dir.join(disk_name);
            let dl_candidate = downloads_dir.join(&entry.file_name);

            if is_valid_disk_file(&disk_candidate) {
                entry.downloaded = true;
                entry.local_path = Some(disk_candidate.to_string_lossy().into_owned());
                continue;
            }
            if is_valid_disk_file(&dl_candidate) {
                entry.downloaded = true;
                entry.local_path = Some(dl_candidate.to_string_lossy().into_owned());
                continue;
            }
            if let Some(vm) = vms.iter().find(|v| v.distro_id == entry.id) {
                if !vm.disk_path.is_empty() {
                    let info = inspect_disk(Path::new(&vm.disk_path));
                    if info.exists && info.format != "Missing" && info.format != "Empty/Sparse" {
                        entry.downloaded = true;
                        entry.local_path = Some(vm.disk_path.clone());
                    }
                }
            }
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
    ) -> Result<VmProfile, String> {
        let catalog = builtin_distro_catalog();
        let entry = catalog.iter().find(|e| e.id == distro_id).unwrap_or(&catalog[0]);
        let id = format!(
            "vm-{}-{}",
            now_epoch(),
            self.vms.lock().unwrap().len() + 1
        );
        let disk_path = self
            .data_dir
            .join("disks")
            .join(format!("{id}.raw"));
        let alloc_mb = disk_mb.max(64);
        create_sparse_disk(&disk_path, alloc_mb).map_err(|e| e.to_string())?;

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
            memory_mb: memory_mb.clamp(128, 8192),
            disk_size_mb: alloc_mb,
            disk_path: disk_path.to_string_lossy().into_owned(),
            kernel_path: None,
            initrd_path: None,
            cmdline: entry.default_cmdline.clone(),
            net_enabled: true,
            port_forwards: default_port_forwards(),
            lan_expose: false,
            created_at_epoch: now_epoch(),
            status: "stopped".into(),
        };

        let mut guard = self.vms.lock().unwrap();
        guard.push(profile.clone());
        VmProfile::save_all(&self.data_dir, &guard).map_err(|e| e.to_string())?;
        Ok(profile)
    }

    pub fn delete_vm(&self, vm_id: &str) -> Result<(), String> {
        let is_active = self
            .active_vm
            .lock()
            .unwrap()
            .as_ref()
            .map(|(id, _, _)| id == vm_id)
            .unwrap_or(false);
        if is_active {
            self.stop_vm();
        }
        let mut guard = self.vms.lock().unwrap();
        if let Some(pos) = guard.iter().position(|v| v.id == vm_id) {
            let removed = guard.remove(pos);
            let _ = std::fs::remove_file(&removed.disk_path);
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
        let mut guard = self.vms.lock().unwrap();
        let Some(vm) = guard.iter_mut().find(|v| v.id == vm_id) else {
            return Err(format!("VM '{vm_id}' tidak ditemukan"));
        };
        vm.port_forwards = normalized;
        vm.lan_expose = lan_expose;
        let cloned = vm.clone();
        VmProfile::save_all(&self.data_dir, &guard).map_err(|e| e.to_string())?;
        Ok(cloned)
    }

    pub fn extract_and_attach_gzip_disk(
        &self,
        vm_id: &str,
        gz_path: &str,
        dest_file_name: &str,
    ) -> Result<VmProfile, String> {
        let out_name = if dest_file_name.trim().is_empty() {
            format!("{vm_id}.ext4")
        } else {
            dest_file_name.trim().trim_end_matches(".gz").to_owned()
        };
        let out_path = self.data_dir.join("disks").join(out_name);
        let info = extract_gzip_disk(Path::new(gz_path.trim()), &out_path)
            .map_err(|e| format!("gagal mengekstrak gzip disk: {e}"))?;

        let mut guard = self.vms.lock().unwrap();
        let Some(vm) = guard.iter_mut().find(|v| v.id == vm_id) else {
            return Err(format!("VM '{vm_id}' tidak ditemukan"));
        };
        vm.disk_path = info.path;
        vm.disk_size_mb = info.size_mb;
        let cloned = vm.clone();
        VmProfile::save_all(&self.data_dir, &guard).map_err(|e| e.to_string())?;
        Ok(cloned)
    }

    pub fn register_downloaded_disk(
        &self,
        distro_id: &str,
        file_path: &str,
    ) -> Result<VmProfile, String> {
        let catalog = builtin_distro_catalog();
        let entry = catalog
            .iter()
            .find(|e| e.id == distro_id)
            .ok_or_else(|| format!("distro '{distro_id}' tidak ditemukan di katalog"))?;

        let src = Path::new(file_path.trim());
        if !src.exists() {
            return Err(format!("file image tidak ditemukan: {}", file_path.trim()));
        }

        let disks_dir = self.data_dir.join("disks");
        std::fs::create_dir_all(&disks_dir).map_err(|e| e.to_string())?;
        let dest_name = entry.file_name.trim_end_matches(".gz");
        let dest = disks_dir.join(dest_name);

        let final_path = if src != dest {
            match std::fs::rename(src, &dest) {
                Ok(()) => dest,
                Err(_) => {
                    std::fs::copy(src, &dest).map_err(|e| e.to_string())?;
                    let _ = std::fs::remove_file(src);
                    dest
                }
            }
        } else {
            dest
        };

        let info = inspect_disk(&final_path);
        let final_str = final_path.to_string_lossy().into_owned();

        let mut guard = self.vms.lock().unwrap();
        if let Some(existing) = guard
            .iter_mut()
            .find(|v| v.id == entry.id || v.distro_id == entry.id)
        {
            existing.disk_path = final_str;
            existing.disk_size_mb = info.size_mb;
            let cloned = existing.clone();
            VmProfile::save_all(&self.data_dir, &guard).map_err(|e| e.to_string())?;
            return Ok(cloned);
        }

        let vm = VmProfile {
            id: entry.id.clone(),
            name: entry.name.clone(),
            distro_id: entry.id.clone(),
            backend: self.probe.recommended_backend,
            vcpus: 1,
            memory_mb: entry.default_memory_mb,
            disk_size_mb: info.size_mb,
            disk_path: final_str,
            kernel_path: None,
            initrd_path: None,
            cmdline: entry.default_cmdline.clone(),
            net_enabled: true,
            port_forwards: default_port_forwards(),
            lan_expose: false,
            created_at_epoch: now_epoch(),
            status: "stopped".into(),
        };
        guard.push(vm.clone());
        VmProfile::save_all(&self.data_dir, &guard).map_err(|e| e.to_string())?;
        Ok(vm)
    }

    fn resolve_backend(&self, requested: BackendKind) -> BackendKind {
        if requested != BackendKind::Auto {
            return requested;
        }
        self.probe.recommended_backend
    }

    fn make_backend(&self, kind: BackendKind) -> Box<dyn VmBackend> {
        match kind {
            BackendKind::Avf => Box::new(AvfBackend::new()),
            BackendKind::KvmRustVmm => Box::new(KvmBackend::new()),
            BackendKind::UmlArm64 => Box::new(UmlBackend::new(
                self.native_lib_dir.clone(),
                self.data_dir.to_string_lossy().into_owned(),
            )),
            BackendKind::QemuAarch64 => Box::new(QemuBackend::new(self.native_lib_dir.clone())),
            BackendKind::Auto | BackendKind::DiagnosticShell => {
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
        }
    }

    fn spawn_output_pump(&self, rx_out: mpsc::Receiver<Vec<u8>>) {
        let term = Arc::clone(&self.term);
        let _ = std::thread::Builder::new()
            .name("terapp-term-pump".into())
            .spawn(move || {
                while let Ok(chunk) = rx_out.recv() {
                    if let Ok(mut t) = term.lock() {
                        t.feed(&chunk);
                    }
                }
            });
    }

    pub fn start_diagnostic_shell(&self) -> StartVmResponse {
        self.stop_vm();
        let (tx_out, rx_out) = mpsc::channel::<Vec<u8>>();
        self.spawn_output_pump(rx_out);

        let (cols, rows) = self.term.lock().unwrap().size();
        let dummy = VmProfile {
            id: "diag".into(),
            name: "Recovery Shell".into(),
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
            created_at_epoch: now_epoch(),
            status: "running".into(),
        };
        let mut backend = self.make_backend(BackendKind::DiagnosticShell);
        let _ = backend.start(&dummy, tx_out, cols, rows);
        *self.backend.lock().unwrap() = Some(backend);
        *self.active_vm.lock().unwrap() = Some((
            "diag".into(),
            "Recovery Shell".into(),
            BackendKind::DiagnosticShell,
        ));
        StartVmResponse {
            ok: true,
            vm_id: "diag".into(),
            active_backend: BackendKind::DiagnosticShell,
            message: "Recovery shell aktif.".into(),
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

        let chosen = if backend_override != BackendKind::Auto {
            backend_override
        } else {
            self.resolve_backend(profile.backend)
        };

        self.stop_vm();
        let (tx_out, rx_out) = mpsc::channel::<Vec<u8>>();
        self.spawn_output_pump(rx_out);

        let (cols, rows) = self.term.lock().unwrap().size();
        let mut backend = self.make_backend(chosen);
        match backend.start(&profile, tx_out, cols, rows) {
            Ok(()) => {
                let avf_spec = backend.avf_launch_spec_json();
                *self.backend.lock().unwrap() = Some(backend);
                *self.active_vm.lock().unwrap() =
                    Some((profile.id.clone(), profile.name.clone(), chosen));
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
                if let Ok(mut t) = self.term.lock() {
                    t.feed_str(&format!(
                        "\r\n\x1b[1;33m[Fallback]\x1b[0m Backend {} gagal: {}\r\n\x1b[1;32mterapp\x1b[0m:\x1b[1;34m~$\x1b[0m ",
                        chosen.display_name(),
                        err_msg
                    ));
                }
                diag.ok = false;
                diag.message = err_msg;
                diag
            }
        }
    }

    pub fn stop_vm(&self) {
        if let Some(mut b) = self.backend.lock().unwrap().take() {
            b.stop();
        }
        *self.active_vm.lock().unwrap() = None;
    }

    pub fn active_state(&self) -> ActiveStateSnapshot {
        let (vm_id, vm_name, backend) = match self.active_vm.lock().unwrap().clone() {
            Some((id, name, kind)) => (Some(id), Some(name), kind),
            None => (None, None, BackendKind::DiagnosticShell),
        };
        let state = self
            .backend
            .lock()
            .unwrap()
            .as_ref()
            .map(|b| b.state())
            .unwrap_or(VmState::Stopped);
        let (terminal_cols, terminal_rows) = self.term.lock().unwrap().size();
        ActiveStateSnapshot {
            vm_id,
            vm_name,
            backend,
            state,
            terminal_cols,
            terminal_rows,
        }
    }

    pub fn write_input(&self, bytes: &[u8]) {
        if let Ok(mut t) = self.term.lock() {
            t.reset_scroll();
        }
        if let Ok(mut guard) = self.backend.lock() {
            if let Some(b) = guard.as_mut() {
                let _ = b.write_input(bytes);
            }
        }
    }

    pub fn resize_terminal(&self, cols: usize, rows: usize) {
        if let Ok(mut t) = self.term.lock() {
            t.resize(cols, rows);
        }
        if let Ok(mut guard) = self.backend.lock() {
            if let Some(b) = guard.as_mut() {
                b.resize(cols, rows);
            }
        }
    }

    pub fn scroll_viewport(&self, delta_lines: isize) {
        if let Ok(mut t) = self.term.lock() {
            t.scroll_viewport(delta_lines);
        }
    }

    pub fn poll_snapshot(&self, last_revision: u64) -> Option<Vec<u8>> {
        let t = self.term.lock().ok()?;
        if t.revision() == last_revision {
            return None;
        }
        Some(t.snapshot_bytes())
    }

    pub fn avf_push_output(&self, bytes: &[u8]) {
        if let Ok(mut guard) = self.backend.lock() {
            if let Some(b) = guard.as_mut() {
                b.push_avf_output(bytes);
            }
        }
    }

    pub fn avf_poll_input(&self) -> Option<Vec<u8>> {
        let mut guard = self.backend.lock().ok()?;
        let data = guard.as_mut()?.take_avf_input();
        if data.is_empty() {
            None
        } else {
            Some(data)
        }
    }

    pub fn visible_text(&self) -> String {
        self.term.lock().unwrap().visible_text()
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
        created_at_epoch: now_epoch(),
        status: "stopped".into(),
    }
}

fn make_default_armbian_profile(data_dir: &Path) -> VmProfile {
    VmProfile {
        id: "armbian-bookworm-1".into(),
        name: "Armbian Bookworm ARM64".into(),
        distro_id: "armbian-bookworm-minimal".into(),
        backend: BackendKind::Auto,
        vcpus: 2,
        memory_mb: 1024,
        disk_size_mb: 64,
        disk_path: data_dir
            .join("disks")
            .join("armbian-bookworm-1.raw")
            .to_string_lossy()
            .into_owned(),
        kernel_path: None,
        initrd_path: None,
        cmdline: "console=ttyAMA0,115200 root=/dev/vda1 rw rootwait".into(),
        net_enabled: true,
        port_forwards: default_port_forwards(),
        lan_expose: false,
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

fn sync_downloaded_images(data_dir: &Path, probe: &DeviceProbe, vms: &mut Vec<VmProfile>) -> bool {
    let disks_dir = data_dir.join("disks");
    let downloads_dir = data_dir.join("downloads");
    let mut changed = false;

    for entry in builtin_distro_catalog() {
        if entry.download_url.is_none() {
            continue;
        }
        let disk_name = entry.file_name.trim_end_matches(".gz");
        let dl_path = downloads_dir.join(&entry.file_name);
        let disk_path = disks_dir.join(disk_name);

        if !entry.file_name.ends_with(".gz") && is_valid_disk_file(&dl_path) && !disk_path.exists() {
            let _ = std::fs::create_dir_all(&disks_dir);
            if std::fs::rename(&dl_path, &disk_path).is_ok() {
                changed = true;
            }
        }

        if !is_valid_disk_file(&disk_path) {
            continue;
        }
        let disk_str = disk_path.to_string_lossy().into_owned();
        if vms.iter().any(|v| v.disk_path == disk_str) {
            continue;
        }

        let info = inspect_disk(&disk_path);
        if info.format == "Empty/Sparse" || info.format == "Missing" {
            continue;
        }

        if let Some(existing) = vms
            .iter_mut()
            .find(|v| v.distro_id == entry.id)
        {
            let cur_info = inspect_disk(Path::new(&existing.disk_path));
            if !cur_info.exists || cur_info.format == "Empty/Sparse" || cur_info.format == "Missing" {
                existing.disk_path = disk_str;
                existing.disk_size_mb = info.size_mb;
                changed = true;
            }
            continue;
        }

        vms.push(VmProfile {
            id: entry.id.clone(),
            name: entry.name.clone(),
            distro_id: entry.id.clone(),
            backend: probe.recommended_backend,
            vcpus: 1,
            memory_mb: entry.default_memory_mb,
            disk_size_mb: info.size_mb,
            disk_path: disk_str,
            kernel_path: None,
            initrd_path: None,
            cmdline: entry.default_cmdline.clone(),
            net_enabled: true,
            port_forwards: default_port_forwards(),
            lan_expose: false,
            created_at_epoch: now_epoch(),
            status: "stopped".into(),
        });
        changed = true;
    }

    changed
}

fn now_epoch() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}
