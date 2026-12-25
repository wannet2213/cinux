use super::{BackendError, VmBackend, VmState};
use crate::config::{BackendKind, VmProfile};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::mpsc::Sender;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AvfLaunchSpec {
    pub vm_name: String,
    pub kernel_path: Option<String>,
    pub initrd_path: Option<String>,
    pub disk_path: String,
    pub memory_mb: u64,
    pub vcpus: u32,
    pub cmdline: String,
    pub protected_vm: bool,
}

pub struct AvfBackend {
    state: VmState,
    launch_spec_json: Option<String>,
    tx_out: Option<Sender<Vec<u8>>>,
    pending_in: VecDeque<u8>,
}

impl Default for AvfBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl AvfBackend {
    pub fn new() -> Self {
        Self {
            state: VmState::Stopped,
            launch_spec_json: None,
            tx_out: None,
            pending_in: VecDeque::new(),
        }
    }
}

impl VmBackend for AvfBackend {
    fn kind(&self) -> BackendKind {
        BackendKind::Avf
    }

    fn start(
        &mut self,
        profile: &VmProfile,
        tx_out: Sender<Vec<u8>>,
        _cols: usize,
        _rows: usize,
    ) -> Result<(), BackendError> {
        let spec = AvfLaunchSpec {
            vm_name: format!("terapp-{}", profile.id),
            kernel_path: profile.kernel_path.clone(),
            initrd_path: profile.initrd_path.clone(),
            disk_path: profile.disk_path.clone(),
            memory_mb: profile.memory_mb,
            vcpus: profile.vcpus.max(1),
            cmdline: profile.cmdline.clone(),
            protected_vm: false,
        };
        let json = serde_json::to_string(&spec)
            .map_err(|e| BackendError::InvalidConfig(e.to_string()))?;
        let _ = tx_out.send(
            format!(
                "\x1b[1;36m[AVF]\x1b[0m Menyiapkan VM '{}' ({} vCPU, {} MiB RAM)...\r\n",
                profile.name, spec.vcpus, spec.memory_mb
            )
            .into_bytes(),
        );
        self.tx_out = Some(tx_out);
        self.launch_spec_json = Some(json);
        self.state = VmState::Running;
        Ok(())
    }

    fn write_input(&mut self, bytes: &[u8]) -> Result<(), BackendError> {
        self.pending_in.extend(bytes.iter().copied());
        Ok(())
    }

    fn resize(&mut self, _cols: usize, _rows: usize) {}

    fn stop(&mut self) {
        self.state = VmState::Stopped;
        self.launch_spec_json = None;
        self.pending_in.clear();
        self.tx_out = None;
    }

    fn state(&self) -> VmState {
        self.state.clone()
    }

    fn avf_launch_spec_json(&self) -> Option<String> {
        self.launch_spec_json.clone()
    }

    fn push_avf_output(&mut self, bytes: &[u8]) {
        if let Some(tx) = &self.tx_out {
            let _ = tx.send(bytes.to_vec());
        }
    }

    fn take_avf_input(&mut self) -> Vec<u8> {
        self.pending_in.drain(..).collect()
    }
}
