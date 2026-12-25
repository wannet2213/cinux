use super::{BackendError, PtyProcess, VmBackend, VmState};
use crate::config::{parse_port_forward_rules, BackendKind, VmProfile};
use std::path::Path;
use std::sync::mpsc::Sender;

pub struct QemuBackend {
    native_lib_dir: String,
    proc: Option<PtyProcess>,
}

impl QemuBackend {
    pub fn new(native_lib_dir: String) -> Self {
        Self {
            native_lib_dir,
            proc: None,
        }
    }

    fn find_binary(&self) -> Option<String> {
        let bundled = Path::new(&self.native_lib_dir).join("libqemu_aarch64.so");
        if bundled.exists() {
            return Some(bundled.to_string_lossy().into_owned());
        }
        let sys = Path::new("/usr/bin/qemu-system-aarch64");
        if sys.exists() {
            return Some(sys.to_string_lossy().into_owned());
        }
        None
    }
}

pub fn build_qemu_args(profile: &VmProfile) -> Vec<String> {
    let mut args = vec![
        "-M".into(),
        "virt".into(),
        "-cpu".into(),
        "max".into(),
        "-smp".into(),
        profile.vcpus.max(1).to_string(),
        "-m".into(),
        format!("{}M", profile.memory_mb.max(128)),
        "-nographic".into(),
        "-serial".into(),
        "mon:stdio".into(),
    ];
    if let Some(kernel) = &profile.kernel_path {
        if !kernel.is_empty() {
            args.push("-kernel".into());
            args.push(kernel.clone());
            args.push("-append".into());
            args.push(profile.cmdline.clone());
        }
    }
    if let Some(initrd) = &profile.initrd_path {
        if !initrd.is_empty() {
            args.push("-initrd".into());
            args.push(initrd.clone());
        }
    }
    if !profile.disk_path.is_empty() {
        args.push("-drive".into());
        let ro = if profile.disk_readonly {
            ",readonly=on"
        } else {
            ""
        };
        args.push(format!("file={},format=raw,if=virtio{ro}", profile.disk_path));
    }
    let mut netdev = String::from("user,id=net0");
    if profile.net_enabled {
        let bind = if profile.lan_expose {
            "0.0.0.0"
        } else {
            "127.0.0.1"
        };
        if let Ok(rules) = parse_port_forward_rules(&profile.port_forwards) {
            for r in rules {
                let count = (r.host_end - r.host_start).min(15);
                for offset in 0..=count {
                    let h = r.host_start + offset;
                    let g = r.guest_start + offset;
                    netdev.push_str(&format!(",hostfwd=tcp:{bind}:{h}-:{g}"));
                }
            }
        }
    }
    let net_dev_arg = if !profile.mac_address.trim().is_empty() {
        format!(
            "virtio-net-device,netdev=net0,mac={}",
            profile.mac_address.trim()
        )
    } else {
        "virtio-net-device,netdev=net0".to_string()
    };
    args.extend([
        "-netdev".into(),
        netdev,
        "-device".into(),
        net_dev_arg,
    ]);
    args
}

impl VmBackend for QemuBackend {
    fn kind(&self) -> BackendKind {
        BackendKind::QemuAarch64
    }

    fn start(
        &mut self,
        profile: &VmProfile,
        tx_out: Sender<Vec<u8>>,
        cols: usize,
        rows: usize,
    ) -> Result<(), BackendError> {
        let bin = self.find_binary().ok_or_else(|| {
            BackendError::Unavailable(
                "libqemu_aarch64.so belum dibundel dan qemu-system-aarch64 tidak ditemukan.".into(),
            )
        })?;
        let args = build_qemu_args(profile);
        let _ = tx_out.send(
            format!(
                "\x1b[1;33m[QEMU-TCG]\x1b[0m Memulai VM aarch64 ({} vCPU, {} MiB RAM)...\r\n",
                profile.vcpus, profile.memory_mb
            )
            .into_bytes(),
        );
        let proc = PtyProcess::spawn(&bin, &args, &[], cols, rows, tx_out)?;
        self.proc = Some(proc);
        Ok(())
    }

    fn write_input(&mut self, bytes: &[u8]) -> Result<(), BackendError> {
        if let Some(p) = &mut self.proc {
            p.write(bytes)?;
        }
        Ok(())
    }

    fn resize(&mut self, cols: usize, rows: usize) {
        if let Some(p) = &self.proc {
            p.resize(cols, rows);
        }
    }

    fn stop(&mut self) {
        if let Some(mut p) = self.proc.take() {
            p.stop();
        }
    }

    fn state(&self) -> VmState {
        self.proc
            .as_ref()
            .map(|p| p.state())
            .unwrap_or(VmState::Stopped)
    }
}
