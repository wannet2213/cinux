use crate::config::BackendKind;
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const ADB_AVF_GRANT_CMD: &str =
    "adb shell pm grant com.terapp.linux android.permission.MANAGE_VIRTUAL_MACHINE";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackendStatus {
    pub kind: BackendKind,
    pub available: bool,
    pub permission_granted: bool,
    pub reason: String,
    pub hint: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceProbe {
    pub arch: String,
    pub cpu_cores: usize,
    pub total_ram_mb: u64,
    pub host_kernel: String,
    pub android_sdk: i32,
    pub device_model: String,
    pub kvm_kernel_config: String,
    pub avf: BackendStatus,
    pub kvm: BackendStatus,
    pub uml: BackendStatus,
    pub qemu: BackendStatus,
    pub recommended_backend: BackendKind,
    pub adb_grant_cmd: String,
}

#[derive(Debug, Clone)]
pub struct ProbeInput {
    pub native_lib_dir: String,
    pub sdk_int: i32,
    pub device_model: String,
    pub avf_available: bool,
    pub avf_perm_granted: bool,
    pub avf_reason: String,
}

fn read_host_kernel() -> String {
    std::fs::read_to_string("/proc/version")
        .ok()
        .and_then(|s| s.lines().next().map(|l| l.trim().to_owned()))
        .unwrap_or_else(|| "unknown".into())
}

fn read_total_ram_mb() -> u64 {
    let Ok(meminfo) = std::fs::read_to_string("/proc/meminfo") else {
        return 0;
    };
    for line in meminfo.lines() {
        if let Some(rest) = line.strip_prefix("MemTotal:") {
            if let Some(kb_str) = rest.split_whitespace().next() {
                if let Ok(kb) = kb_str.parse::<u64>() {
                    return kb / 1024;
                }
            }
        }
    }
    0
}

fn check_kvm_status() -> (BackendStatus, String) {
    let dev_kvm = Path::new("/dev/kvm");
    let config_hint = if dev_kvm.exists() {
        "present".into()
    } else {
        "not exposed in /dev".into()
    };

    if dev_kvm.exists() {
        let writable = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(dev_kvm)
            .is_ok();
        if writable {
            return (
                BackendStatus {
                    kind: BackendKind::KvmRustVmm,
                    available: true,
                    permission_granted: true,
                    reason: "/dev/kvm terbuka dan siap digunakan oleh Rust VMM.".into(),
                    hint: "Kecepatan near-native ARM64 aktif tanpa emulasi.".into(),
                },
                "enabled (rw)".into(),
            );
        }
        return (
            BackendStatus {
                kind: BackendKind::KvmRustVmm,
                available: false,
                permission_granted: false,
                reason: "/dev/kvm ditemukan tetapi izin akses ditolak (Permission denied).".into(),
                hint: "Perlu akses root / ueventd rule agar aplikasi dapat membuka /dev/kvm.".into(),
            },
            "present (permission denied)".into(),
        );
    }

    (
        BackendStatus {
            kind: BackendKind::KvmRustVmm,
            available: false,
            permission_granted: false,
            reason: "/dev/kvm tidak tersedia pada kernel/runtime perangkat saat ini.".into(),
            hint: "Pada beberapa custom kernel CONFIG_KVM=y ada tetapi /dev/kvm disembunyikan atau membutuhkan bootloader EL2.".into(),
        },
        config_hint,
    )
}

fn check_uml_status(native_lib_dir: &str) -> BackendStatus {
    let dir = Path::new(native_lib_dir);
    let kernel_so = dir.join("libuml_kernel.so");
    let stub_so = dir.join("libuml_stub.so");
    let umnet_so = dir.join("libuml_umnet.so");
    let passt_so = dir.join("libuml_passt.so");
    if kernel_so.exists() && stub_so.exists() {
        let net_ready = umnet_so.exists() && passt_so.exists();
        let reason = if net_ready {
            "libuml_kernel.so + stub_exe siap (umnet + passt aktif).".into()
        } else {
            "libuml_kernel.so + stub_exe siap (mode offline; umnet/passt belum dibundel).".into()
        };
        BackendStatus {
            kind: BackendKind::UmlArm64,
            available: true,
            permission_granted: true,
            reason,
            hint: "Menjalankan kernel Linux 7.2 ARM64 asli di userspace tanpa root/KVM.".into(),
        }
    } else if kernel_so.exists() {
        BackendStatus {
            kind: BackendKind::UmlArm64,
            available: false,
            permission_granted: true,
            reason: "libuml_kernel.so ada tetapi libuml_stub.so belum dibundel.".into(),
            hint: "Jalankan ./scripts/fetch-uml-runtime.sh untuk melengkapi runtime UML.".into(),
        }
    } else {
        BackendStatus {
            kind: BackendKind::UmlArm64,
            available: false,
            permission_granted: true,
            reason: format!("libuml_kernel.so belum dibundel di {native_lib_dir}."),
            hint: "Jalankan ./scripts/fetch-uml-runtime.sh untuk mengunduh runtime UML ARM64.".into(),
        }
    }
}

fn check_qemu_status(native_lib_dir: &str) -> BackendStatus {
    let bundled = Path::new(native_lib_dir).join("libqemu_aarch64.so");
    let system_bin = Path::new("/usr/bin/qemu-system-aarch64");
    if bundled.exists() {
        BackendStatus {
            kind: BackendKind::QemuAarch64,
            available: true,
            permission_granted: true,
            reason: "libqemu_aarch64.so ditemukan di nativeLibraryDir.".into(),
            hint: "Fallback universal non-root menggunakan TCG aarch64.".into(),
        }
    } else if system_bin.exists() {
        BackendStatus {
            kind: BackendKind::QemuAarch64,
            available: true,
            permission_granted: true,
            reason: "qemu-system-aarch64 terdeteksi di sistem host.".into(),
            hint: "Siap untuk pengujian di host Linux.".into(),
        }
    } else {
        BackendStatus {
            kind: BackendKind::QemuAarch64,
            available: false,
            permission_granted: true,
            reason: "libqemu_aarch64.so belum dibundel.".into(),
            hint: "Opsional: bundel QEMU aarch64 NDK binary sebagai libqemu_aarch64.so di jniLibs/arm64-v8a/.".into(),
        }
    }
}

pub fn probe_device(input: &ProbeInput) -> DeviceProbe {
    let cpu_cores = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1);
    let avf = BackendStatus {
        kind: BackendKind::Avf,
        available: input.avf_available,
        permission_granted: input.avf_perm_granted,
        reason: if input.avf_reason.is_empty() {
            if input.avf_available {
                "AVF API tersedia di perangkat ini.".into()
            } else {
                "AVF tidak aktif atau perangkat belum mengekspos VirtualMachineManager.".into()
            }
        } else {
            input.avf_reason.clone()
        },
        hint: if input.avf_available && !input.avf_perm_granted {
            format!("Jalankan via ADB: {ADB_AVF_GRANT_CMD}")
        } else {
            "Backend tercepat (crosvm Rust + pKVM/AVF) pada Android 15/16+.".into()
        },
    };
    let (kvm, kvm_kernel_config) = check_kvm_status();
    let uml = check_uml_status(&input.native_lib_dir);
    let qemu = check_qemu_status(&input.native_lib_dir);

    let recommended_backend = if avf.available && avf.permission_granted {
        BackendKind::Avf
    } else if kvm.available && kvm.permission_granted {
        BackendKind::KvmRustVmm
    } else if uml.available {
        BackendKind::UmlArm64
    } else if qemu.available {
        BackendKind::QemuAarch64
    } else {
        BackendKind::DiagnosticShell
    };

    DeviceProbe {
        arch: std::env::consts::ARCH.into(),
        cpu_cores,
        total_ram_mb: read_total_ram_mb(),
        host_kernel: read_host_kernel(),
        android_sdk: input.sdk_int,
        device_model: input.device_model.clone(),
        kvm_kernel_config,
        avf,
        kvm,
        uml,
        qemu,
        recommended_backend,
        adb_grant_cmd: ADB_AVF_GRANT_CMD.into(),
    }
}
