use super::{BackendError, VmBackend, VmState};
use crate::config::{BackendKind, VmProfile};
use crate::disk::inspect_disk;
use crate::probe::{DeviceProbe, ADB_AVF_GRANT_CMD};
use std::path::Path;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use terapp_vmm::boot::{PL011_BASE, RAM_BASE, VIRTIO_MMIO_BASE, VIRTIO_MMIO_FIRST_SPI, VIRTIO_MMIO_STRIDE};
use terapp_vmm::fdt::{build_arm64_virt_dtb, parse_node_names, DtbConfig, VirtioMmioSlot};

pub type CreateVmHook = Arc<dyn Fn(&str) -> Result<VmProfile, String> + Send + Sync>;

pub struct LocalDiagContext {
    pub probe: DeviceProbe,
    pub vms: Arc<Mutex<Vec<VmProfile>>>,
    pub create_vm: CreateVmHook,
}

pub struct LocalDiagBackend {
    ctx: LocalDiagContext,
    tx_out: Option<Sender<Vec<u8>>>,
    state: VmState,
    line_buf: String,
    history: Vec<String>,
    history_idx: Option<usize>,
    esc_state: u8,
}

impl LocalDiagBackend {
    pub fn new(ctx: LocalDiagContext) -> Self {
        Self {
            ctx,
            tx_out: None,
            state: VmState::Stopped,
            line_buf: String::new(),
            history: Vec::new(),
            history_idx: None,
            esc_state: 0,
        }
    }

    fn emit(&self, text: &str) {
        if let Some(tx) = &self.tx_out {
            let _ = tx.send(text.as_bytes().to_vec());
        }
    }

    fn prompt(&self) {
        self.emit("\x1b[1;32mcinux\x1b[0m:\x1b[1;34m~$\x1b[0m ");
    }

    fn run_command(&mut self, raw: &str) -> String {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return String::new();
        }
        let mut parts = trimmed.split_whitespace();
        let cmd = parts.next().unwrap_or("");
        let arg = parts.collect::<Vec<_>>().join(" ");

        match cmd {
            "help" => [
                "\x1b[1;36mPerintah cinux-sh:\x1b[0m",
                "  help              Tampilkan daftar perintah ini",
                "  probe             Ringkasan deteksi backend (AVF / KVM / UML / QEMU)",
                "  sysinfo           Info CPU, RAM, kernel host, dan ABI",
                "  backends          Status detail semua backend virtualisasi",
                "  vms               Daftar profil VM Armbian/Debian ARM64",
                "  create <nama>     Buat profil VM baru + sparse disk",
                "  disk <vm_id>      Inspeksi format dan ukuran disk VM",
                "  dtb-check         Validasi compiler FDT/DTB ARM64 virt bawaan Rust",
                "  adb-avf           Tampilkan perintah ADB untuk mengaktifkan izin AVF",
                "  clip set <teks>   Salin teks ke clipboard Android (via OSC 52)",
                "  clear             Bersihkan layar terminal",
                "",
            ]
            .join("\r\n"),
            "probe" | "backends" => {
                let p = &self.ctx.probe;
                let badge = |ok: bool, perm: bool| {
                    if ok && perm {
                        "\x1b[1;32mREADY\x1b[0m"
                    } else if ok {
                        "\x1b[1;33mNEED_PERM\x1b[0m"
                    } else {
                        "\x1b[1;31mUNAVAIL\x1b[0m"
                    }
                };
                format!(
                    "\x1b[1;36m[Backend Probe]\x1b[0m Rekomendasi: \x1b[1;33m{}\x1b[0m\r\n  AVF (crosvm)  : {} - {}\r\n  Rust KVM VMM  : {} - {}\r\n  UML ARM64     : {} - {}\r\n  QEMU TCG      : {} - {}\r\n",
                    p.recommended_backend.display_name(),
                    badge(p.avf.available, p.avf.permission_granted),
                    p.avf.reason,
                    badge(p.kvm.available, p.kvm.permission_granted),
                    p.kvm.reason,
                    badge(p.uml.available, p.uml.permission_granted),
                    p.uml.reason,
                    badge(p.qemu.available, p.qemu.permission_granted),
                    p.qemu.reason,
                )
            }
            "sysinfo" => {
                let p = &self.ctx.probe;
                format!(
                    "\x1b[1;36m[System Info]\x1b[0m\r\n  Device Model  : {}\r\n  Arch / ABI    : {}\r\n  CPU Cores     : {}\r\n  Total RAM     : {} MiB\r\n  Android SDK   : {}\r\n  KVM Runtime   : {}\r\n  Host Kernel   : {}\r\n",
                    p.device_model, p.arch, p.cpu_cores, p.total_ram_mb, p.android_sdk, p.kvm_kernel_config, p.host_kernel
                )
            }
            "vms" => {
                let guard = self.ctx.vms.lock().unwrap();
                if guard.is_empty() {
                    return "Belum ada profil VM. Ketik `create armbian-dev` atau buat dari tab VMs.\r\n".into();
                }
                let mut out = String::from("\x1b[1;36m[Daftar VM]\x1b[0m\r\n");
                for vm in guard.iter() {
                    out.push_str(&format!(
                        "  \x1b[1;32m{}\x1b[0m  {}  ({} | {} MiB | {} vCPU)\r\n",
                        vm.id,
                        vm.name,
                        vm.backend.as_str(),
                        vm.memory_mb,
                        vm.vcpus
                    ));
                }
                out
            }
            "create" => {
                let name = if arg.is_empty() {
                    "armbian-vm"
                } else {
                    arg.as_str()
                };
                match (self.ctx.create_vm)(name) {
                    Ok(vm) => format!(
                        "\x1b[1;32mOK\x1b[0m VM dibuat: {} (id: {}, disk: {})\r\n",
                        vm.name, vm.id, vm.disk_path
                    ),
                    Err(e) => format!("\x1b[1;31mERR\x1b[0m Gagal membuat VM: {e}\r\n"),
                }
            }
            "disk" => {
                if arg.is_empty() {
                    return "Penggunaan: disk <vm_id>\r\n".into();
                }
                let path = {
                    let guard = self.ctx.vms.lock().unwrap();
                    guard.iter().find(|v| v.id == arg || v.name == arg).map(|v| v.disk_path.clone())
                };
                let Some(disk_path) = path else {
                    return format!("VM '{}' tidak ditemukan.\r\n", arg);
                };
                let info = inspect_disk(Path::new(&disk_path));
                format!(
                    "\x1b[1;36m[Disk Info]\x1b[0m\r\n  Path          : {}\r\n  Exists        : {}\r\n  Format        : {}\r\n  Virtual Size  : {} MiB\r\n  Allocated     : {} KiB\r\n",
                    info.path,
                    info.exists,
                    info.format,
                    info.size_mb,
                    info.allocated_bytes / 1024
                )
            }
            "dtb-check" => {
                let dtb = build_arm64_virt_dtb(&DtbConfig {
                    vcpus: 2,
                    ram_base: RAM_BASE,
                    ram_size: 1024 * 1024 * 1024,
                    bootargs: "console=ttyAMA0,115200 root=/dev/vda1 rw".into(),
                    initrd_start: None,
                    initrd_end: None,
                    use_gicv3: true,
                    virtio_slots: vec![VirtioMmioSlot {
                        base: VIRTIO_MMIO_BASE,
                        size: VIRTIO_MMIO_STRIDE,
                        spi_irq: VIRTIO_MMIO_FIRST_SPI,
                    }],
                });
                match parse_node_names(&dtb) {
                    Ok(nodes) => format!(
                        "\x1b[1;32mDTB OK\x1b[0m {} bytes, {} nodes (pl011@{:x}, virtio_mmio@{:x})\r\n",
                        dtb.len(),
                        nodes.len(),
                        PL011_BASE,
                        VIRTIO_MMIO_BASE
                    ),
                    Err(e) => format!("\x1b[1;31mDTB FAIL\x1b[0m {e}\r\n"),
                }
            }
            "adb-avf" => format!(
                "\x1b[1;33mJalankan perintah berikut dari komputer via ADB:\x1b[0m\r\n  {}\r\n",
                ADB_AVF_GRANT_CMD
            ),
            "clip" => {
                if let Some(payload) = arg.strip_prefix("set ").map(str::trim).filter(|s| !s.is_empty()) {
                    let osc = terapp_term::TerminalEmulator::encode_osc52_response("c", payload);
                    format!(
                        "{}\x1b[1;32mOK\x1b[0m Disalin ke clipboard Android.\r\n",
                        String::from_utf8_lossy(&osc)
                    )
                } else {
                    [
                        "\x1b[1;36m[Clipboard Cinux]\x1b[0m",
                        "  Di cinux-sh  : clip set <teks>",
                        "  Di Linux VM  : pbcopy / pbpaste / cinux-clip / termux-clipboard-set|get",
                        "  Di layar UI  : tombol Clipboard di header terminal atau tekan lama teks.",
                        "",
                    ]
                    .join("\r\n")
                }
            }
            "clear" => {
                self.emit("\x1b[2J\x1b[H");
                String::new()
            }
            other => format!(
                "cinux-sh: perintah tidak dikenal: '\x1b[1;31m{other}\x1b[0m' (ketik \x1b[1mhelp\x1b[0m)\r\n"
            ),
        }
    }

    fn redraw_line(&self) {
        self.emit(&format!("\r\x1b[2K\x1b[1;32mcinux\x1b[0m:\x1b[1;34m~$\x1b[0m {}", self.line_buf));
    }
}

impl VmBackend for LocalDiagBackend {
    fn kind(&self) -> BackendKind {
        BackendKind::DiagnosticShell
    }

    fn start(
        &mut self,
        _profile: &VmProfile,
        tx_out: Sender<Vec<u8>>,
        _cols: usize,
        _rows: usize,
    ) -> Result<(), BackendError> {
        self.tx_out = Some(tx_out);
        self.state = VmState::Running;
        let rec = self.ctx.probe.recommended_backend.display_name();
        let banner = format!(
            "\x1b[2J\x1b[H\x1b[1;36m╔══════════════════════════════════════════════╗\x1b[0m\r\n\
             \x1b[1;36m║\x1b[0m  \x1b[1;32mCinux ARM64 Linux VM Engine\x1b[0m  (Rust Core)    \x1b[1;36m║\x1b[0m\r\n\
             \x1b[1;36m╚══════════════════════════════════════════════╝\x1b[0m\r\n\
             Mode aktif  : \x1b[1;33mRecovery & Control Shell (cinux-sh)\x1b[0m\r\n\
             Rekomendasi : \x1b[1;32m{rec}\x1b[0m\r\n\
             Ketik \x1b[1mhelp\x1b[0m untuk melihat perintah, atau \x1b[1mprobe\x1b[0m untuk cek backend.\r\n\r\n"
        );
        self.emit(&banner);
        self.prompt();
        Ok(())
    }

    fn write_input(&mut self, bytes: &[u8]) -> Result<(), BackendError> {
        for &b in bytes {
            if self.esc_state == 1 {
                if b == b'[' {
                    self.esc_state = 2;
                } else {
                    self.esc_state = 0;
                }
                continue;
            }
            if self.esc_state == 2 {
                self.esc_state = 0;
                match b {
                    b'A' => {
                        // History up
                        if !self.history.is_empty() {
                            let next = match self.history_idx {
                                None => self.history.len() - 1,
                                Some(i) => i.saturating_sub(1),
                            };
                            self.history_idx = Some(next);
                            self.line_buf = self.history[next].clone();
                            self.redraw_line();
                        }
                    }
                    b'B' => {
                        // History down
                        if let Some(i) = self.history_idx {
                            if i + 1 < self.history.len() {
                                self.history_idx = Some(i + 1);
                                self.line_buf = self.history[i + 1].clone();
                            } else {
                                self.history_idx = None;
                                self.line_buf.clear();
                            }
                            self.redraw_line();
                        }
                    }
                    _ => {}
                }
                continue;
            }

            match b {
                0x1B => self.esc_state = 1,
                b'\r' | b'\n' => {
                    self.emit("\r\n");
                    let cmd = std::mem::take(&mut self.line_buf);
                    if !cmd.trim().is_empty() {
                        self.history.push(cmd.clone());
                    }
                    self.history_idx = None;
                    let out = self.run_command(&cmd);
                    if !out.is_empty() {
                        self.emit(&out);
                    }
                    self.prompt();
                }
                0x08 | 0x7F => {
                    if self.line_buf.pop().is_some() {
                        self.emit("\x08 \x08");
                    }
                }
                0x03 => {
                    // Ctrl+C
                    self.line_buf.clear();
                    self.history_idx = None;
                    self.emit("^C\r\n");
                    self.prompt();
                }
                0x0C => {
                    // Ctrl+L
                    self.emit("\x1b[2J\x1b[H");
                    self.redraw_line();
                }
                0x20..=0x7E => {
                    let ch = b as char;
                    self.line_buf.push(ch);
                    self.emit(&ch.to_string());
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn resize(&mut self, _cols: usize, _rows: usize) {}

    fn stop(&mut self) {
        self.state = VmState::Stopped;
        self.tx_out = None;
    }

    fn state(&self) -> VmState {
        self.state.clone()
    }
}
