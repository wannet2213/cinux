use super::{BackendError, VmBackend, VmState};
use crate::config::{BackendKind, VmProfile};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use terapp_vmm::{Arm64KvmVmm, VmmConfig};

pub struct KvmBackend {
    stop_flag: Arc<AtomicBool>,
    tx_in: Option<Sender<Vec<u8>>>,
    state: Arc<Mutex<VmState>>,
}

impl Default for KvmBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl KvmBackend {
    pub fn new() -> Self {
        Self {
            stop_flag: Arc::new(AtomicBool::new(false)),
            tx_in: None,
            state: Arc::new(Mutex::new(VmState::Stopped)),
        }
    }
}

impl VmBackend for KvmBackend {
    fn kind(&self) -> BackendKind {
        BackendKind::KvmRustVmm
    }

    fn start(
        &mut self,
        profile: &VmProfile,
        tx_out: Sender<Vec<u8>>,
        _cols: usize,
        _rows: usize,
    ) -> Result<(), BackendError> {
        if !Path::new("/dev/kvm").exists() {
            return Err(BackendError::Unavailable(
                "/dev/kvm tidak ditemukan pada perangkat ini.".into(),
            ));
        }
        let kernel = profile.kernel_path.as_deref().ok_or_else(|| {
            BackendError::InvalidConfig("kernel Linux ARM64 (Image) belum diatur untuk VM ini.".into())
        })?;
        if !Path::new(kernel).exists() {
            return Err(BackendError::InvalidConfig(format!(
                "file kernel tidak ditemukan: {kernel}"
            )));
        }

        let cfg = VmmConfig {
            vcpus: profile.vcpus.max(1),
            memory_mb: profile.memory_mb.max(64),
            kernel_path: PathBuf::from(kernel),
            initrd_path: profile.initrd_path.as_deref().map(PathBuf::from),
            disk_path: if profile.disk_path.is_empty() {
                None
            } else {
                Some(PathBuf::from(&profile.disk_path))
            },
            cmdline: profile.cmdline.clone(),
        };

        self.stop_flag.store(false, Ordering::SeqCst);
        let stop = Arc::clone(&self.stop_flag);
        let state = Arc::clone(&self.state);
        *state.lock().unwrap() = VmState::Running;
        let (tx_in, rx_in) = mpsc::channel::<Vec<u8>>();
        self.tx_in = Some(tx_in);

        std::thread::Builder::new()
            .name("terapp-kvm-vmm".into())
            .spawn(move || {
                let res = Arm64KvmVmm::run(cfg, tx_out.clone(), rx_in, stop);
                let mut st = state.lock().unwrap();
                match res {
                    Ok(()) => *st = VmState::Stopped,
                    Err(e) => {
                        let _ = tx_out.send(format!("\r\n[KVM ERROR] {e}\r\n").into_bytes());
                        *st = VmState::Error(e.to_string());
                    }
                }
            })?;
        Ok(())
    }

    fn write_input(&mut self, bytes: &[u8]) -> Result<(), BackendError> {
        if let Some(tx) = &self.tx_in {
            let _ = tx.send(bytes.to_vec());
        }
        Ok(())
    }

    fn resize(&mut self, _cols: usize, _rows: usize) {}

    fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::SeqCst);
        self.tx_in = None;
        if let Ok(mut st) = self.state.lock() {
            *st = VmState::Stopped;
        }
    }

    fn state(&self) -> VmState {
        self.state
            .lock()
            .map(|s| s.clone())
            .unwrap_or(VmState::Stopped)
    }
}
