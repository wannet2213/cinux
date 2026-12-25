use super::{cleanup_orphan_uml_processes, BackendError, PtyProcess, VmBackend, VmState};
use crate::config::{build_umnet_fwd_spec, normalize_port_forwards, BackendKind, VmProfile};
use crate::disk::inspect_disk;
use std::path::Path;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

pub struct UmlBackend {
    native_lib_dir: String,
    data_dir: String,
    proc: Option<PtyProcess>,
}

impl UmlBackend {
    pub fn new(native_lib_dir: String, data_dir: String) -> Self {
        Self {
            native_lib_dir,
            data_dir,
            proc: None,
        }
    }
}

pub fn build_uml_invocation(
    profile: &VmProfile,
    native_lib_dir: &str,
    data_dir: &str,
) -> Result<(String, Vec<String>, Vec<(String, String)>), BackendError> {
    let lib_dir = Path::new(native_lib_dir);
    let kernel_bin = lib_dir.join("libuml_kernel.so");
    let stub_bin = lib_dir.join("libuml_stub.so");
    let umnet_bin = lib_dir.join("libuml_umnet.so");
    let passt_bin = lib_dir.join("libuml_passt.so");

    if !kernel_bin.exists() {
        return Err(BackendError::Unavailable(format!(
            "libuml_kernel.so belum dibundel di {native_lib_dir}."
        )));
    }
    if !stub_bin.exists() {
        return Err(BackendError::Unavailable(format!(
            "libuml_stub.so belum dibundel di {native_lib_dir}."
        )));
    }

    let disk_path = profile.disk_path.trim();
    let disk_info = if disk_path.is_empty() {
        None
    } else {
        Some(inspect_disk(Path::new(disk_path)))
    };
    let disk_is_populated = disk_info
        .as_ref()
        .map(|d| d.exists && d.format != "Missing" && d.format != "Empty/Sparse")
        .unwrap_or(false);

    let mut kernel_args = vec![format!("mem={}M", profile.memory_mb.max(256))];

    if let Some(initrd) = profile.initrd_path.as_deref() {
        if !initrd.is_empty() && Path::new(initrd).exists() && !disk_is_populated {
            kernel_args.push(format!("initrd={initrd}"));
            kernel_args.push("rdinit=/bin/sh".into());
        } else if disk_is_populated {
            let fmt = disk_info.as_ref().map(|d| d.format.as_str()).unwrap_or("");
            append_disk_args(&mut kernel_args, profile, disk_path, fmt);
        } else {
            return Err(BackendError::InvalidConfig(
                "Disk image masih kosong (sparse). Unduh Debian 12 + Docker atau impor image ext4 terlebih dahulu."
                    .into(),
            ));
        }
    } else if disk_is_populated {
        let fmt = disk_info.as_ref().map(|d| d.format.as_str()).unwrap_or("");
        append_disk_args(&mut kernel_args, profile, disk_path, fmt);
    } else {
        return Err(BackendError::InvalidConfig(
            "Disk image masih kosong (sparse). Unduh Debian 12 + Docker atau impor image ext4 terlebih dahulu."
                .into(),
        ));
    }

    let data_path = Path::new(data_dir);
    let uml_home = data_path.join("uml_home");
    let uml_tmp = data_path.join("uml_tmp");
    let uml_boot = data_path.join("uml_boot");

    kernel_args.push(format!("hostfs={}", uml_boot.to_string_lossy()));
    kernel_args.push(format!("stub_exe={}", stub_bin.to_string_lossy()));
    kernel_args.push("panic=-1".into());
    kernel_args.push("con=null".into());
    kernel_args.push("con0=fd:0,fd:1".into());
    let envs = vec![
        ("HOME".into(), uml_home.to_string_lossy().into_owned()),
        ("TMPDIR".into(), uml_tmp.to_string_lossy().into_owned()),
        ("TERM".into(), "xterm-256color".into()),
        (
            "PATH".into(),
            "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin".into(),
        ),
    ];

    if profile.net_enabled && umnet_bin.exists() && passt_bin.exists() {
        let mut args = vec![
            "--passt".into(),
            passt_bin.to_string_lossy().into_owned(),
            "--dns".into(),
            "1.1.1.1".into(),
        ];
        if let Some(fwd_spec) = build_umnet_fwd_spec(&profile.port_forwards, profile.lan_expose) {
            args.push("--fwd".into());
            args.push(fwd_spec);
        }
        args.push("--".into());
        args.push(kernel_bin.to_string_lossy().into_owned());
        args.extend(kernel_args);
        Ok((umnet_bin.to_string_lossy().into_owned(), args, envs))
    } else {
        Ok((kernel_bin.to_string_lossy().into_owned(), kernel_args, envs))
    }
}

fn append_disk_args(
    kernel_args: &mut Vec<String>,
    profile: &VmProfile,
    disk_path: &str,
    disk_format: &str,
) {
    kernel_args.push(format!("ubd0={disk_path}"));
    if disk_format == "GPT (raw)" || disk_format == "MBR (raw)" {
        kernel_args.push("root=/dev/ubda1".into());
    } else {
        kernel_args.push("root=/dev/ubda".into());
    }
    kernel_args.push("rw".into());
    kernel_args.push("rootwait".into());

    let explicit_init = profile
        .cmdline
        .split_whitespace()
        .find(|tok| tok.starts_with("init="))
        .map(str::to_owned);
    if let Some(init_tok) = explicit_init {
        kernel_args.push(init_tok);
    } else if profile.distro_id == "debian-12-uml-docker" {
        kernel_args.push("init=/umarm-init".into());
    } else if profile.distro_id.starts_with("debian-") || profile.distro_id.starts_with("armbian-")
    {
        kernel_args.push("init=/bin/bash".into());
    } else {
        kernel_args.push("init=/bin/sh".into());
    }
}

fn needs_shell_bootstrap(profile: &VmProfile) -> bool {
    profile.distro_id != "debian-12-uml-docker" && !profile.cmdline.contains("init=/umarm-init")
}

pub fn detect_guest_shell_ready(saw_init: &mut bool, tail: &str) -> bool {
    if tail.contains("Run /bin/") {
        *saw_init = true;
    }
    if !*saw_init {
        return false;
    }
    tail.ends_with("# ") || tail.ends_with(":/# ") || tail.ends_with("~ # ")
}

pub fn generate_uml_boot_script(
    net_enabled: bool,
    port_forwards: &str,
    lan_expose: bool,
    cols: usize,
    rows: usize,
) -> String {
    let safe_cols = cols.max(20);
    let safe_rows = rows.max(8);
    let mut s = format!(
        "export HOME=/root\n\
export PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin\n\
export TERM=xterm-256color\n\
export LANG=C.UTF-8\n\
mkdir -p /proc /sys /dev/pts /run /tmp /dev/shm 2>/dev/null || true\n\
chmod 1777 /tmp /dev/shm 2>/dev/null || true\n\
grep -q ' /proc ' /proc/mounts 2>/dev/null || mount -t proc proc /proc 2>/dev/null || true\n\
grep -q ' /sys ' /proc/mounts 2>/dev/null || mount -t sysfs sysfs /sys 2>/dev/null || true\n\
grep -q ' /dev/pts ' /proc/mounts 2>/dev/null || mount -t devpts devpts /dev/pts 2>/dev/null || true\n\
grep -q ' /run ' /proc/mounts 2>/dev/null || mount -t tmpfs tmpfs /run 2>/dev/null || true\n\
hostname terapp 2>/dev/null || true\n\
stty cols {safe_cols} rows {safe_rows} 2>/dev/null || true\n\
[ -d /root ] && cd /root || true\n\
if [ -n \"${{BASH_VERSION:-}}\" ]; then\n\
  PS1='\\[\\e[1;32m\\]root@terapp\\[\\e[0m\\]:\\[\\e[1;34m\\]\\w\\[\\e[0m\\]# '\n\
fi\n\
ip link set lo up 2>/dev/null || ifconfig lo up 2>/dev/null || true\n"
    );

    if net_enabled {
        let bind_label = if lan_expose {
            "0.0.0.0 LAN"
        } else {
            "127.0.0.1"
        };
        let fwd_label = normalize_port_forwards(port_forwards).unwrap_or_default();
        s.push_str(
            "if ip link show vec0 >/dev/null 2>&1 || [ -d /sys/class/net/vec0 ]; then\n\
  ip link set vec0 up 2>/dev/null || ifconfig vec0 up 2>/dev/null || true\n\
  ip addr replace 10.0.2.15/24 dev vec0 2>/dev/null || ip addr add 10.0.2.15/24 dev vec0 2>/dev/null || true\n\
  ip route replace default via 10.0.2.2 dev vec0 2>/dev/null || ip route add default via 10.0.2.2 2>/dev/null || true\n\
  mkdir -p /etc 2>/dev/null || true\n\
  rm -f /etc/resolv.conf 2>/dev/null || true\n\
  printf 'nameserver 1.1.1.1\\nnameserver 8.8.8.8\\n' > /etc/resolv.conf 2>/dev/null || true\n\
  chmod 644 /etc/resolv.conf 2>/dev/null || true\n\
  printf '\\033[1;32m[TerApp]\\033[0m Network aktif: vec0 10.0.2.15/24 -> GW 10.0.2.2 | DNS 1.1.1.1, 8.8.8.8\\n'\n",
        );
        if !fwd_label.is_empty() {
            s.push_str(&format!(
                "  printf '\\033[1;36m[TerApp]\\033[0m Port forward ({bind_label}): {fwd_label}\\n'\n"
            ));
        }
        s.push_str(
            "else\n\
  printf '\\033[1;33m[TerApp]\\033[0m Interface vec0 tidak ditemukan.\\n'\n\
fi\n",
        );
    } else {
        s.push_str(
            "printf '\\033[1;33m[TerApp]\\033[0m Linux siap (mode offline - aktifkan Net di tab VMs & Image untuk internet).\\n'\n",
        );
    }
    s.push_str(&format!(
        "rm -f /tmp/.tb 2>/dev/null || true\n\
[ -c /dev/tty0 ] || mknod -m 600 /dev/tty0 c 4 0 2>/dev/null || true\n\
if [ \"$$\" -eq 1 ] && [ -c /dev/tty0 ] && command -v setsid >/dev/null 2>&1; then\n\
  TERAPP_SH=/bin/sh\n\
  [ -x /bin/bash ] && TERAPP_SH=/bin/bash\n\
  [ \"$TERAPP_SH\" = /bin/bash ] && export PS1='\\[\\e[1;32m\\]root@terapp\\[\\e[0m\\]:\\[\\e[1;34m\\]\\w\\[\\e[0m\\]# '\n\
  if setsid -w true >/dev/null 2>&1; then\n\
    while true; do\n\
      stty isig icanon echo cols {safe_cols} rows {safe_rows} </dev/tty0 2>/dev/null || true\n\
      setsid -w -c \"$TERAPP_SH\" -i </dev/tty0 >/dev/tty0 2>&1\n\
      printf '\\n\\033[1;33m[TerApp]\\033[0m Shell keluar, memulai sesi baru...\\n'\n\
    done\n\
  else\n\
    stty isig icanon echo cols {safe_cols} rows {safe_rows} </dev/tty0 2>/dev/null || true\n\
    setsid -c \"$TERAPP_SH\" -i </dev/tty0 >/dev/tty0 2>&1\n\
    while sleep 3600; do :; done </dev/null >/dev/null 2>&1\n\
  fi\n\
fi\n"
    ));
    s
}

fn cleanup_stale_uml_tmp(uml_tmp: &Path) {
    let Ok(entries) = std::fs::read_dir(uml_tmp) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        if name.to_string_lossy().starts_with("vm_file-") {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

impl VmBackend for UmlBackend {
    fn kind(&self) -> BackendKind {
        BackendKind::UmlArm64
    }

    fn start(
        &mut self,
        profile: &VmProfile,
        tx_out: Sender<Vec<u8>>,
        cols: usize,
        rows: usize,
    ) -> Result<(), BackendError> {
        let data_path = Path::new(&self.data_dir);
        let uml_home = data_path.join("uml_home");
        let uml_tmp = data_path.join("uml_tmp");
        let uml_boot = data_path.join("uml_boot");
        std::fs::create_dir_all(&uml_home)?;
        std::fs::create_dir_all(&uml_tmp)?;
        std::fs::create_dir_all(&uml_boot)?;
        cleanup_orphan_uml_processes();
        cleanup_stale_uml_tmp(&uml_tmp);

        let (program, args, envs) =
            build_uml_invocation(profile, &self.native_lib_dir, &self.data_dir)?;
        let net_mode = if program.ends_with("libuml_umnet.so") {
            "umnet+passt"
        } else {
            "offline"
        };
        let boot_script = generate_uml_boot_script(
            net_mode == "umnet+passt",
            &profile.port_forwards,
            profile.lan_expose,
            cols,
            rows,
        );
        std::fs::write(uml_boot.join("b"), boot_script)?;

        let _ = tx_out.send(
            format!(
                "\x1b[1;32m[UML-ARM64]\x1b[0m Booting real Linux ARM64 kernel ({} MiB RAM, net: {net_mode})...\r\n",
                profile.memory_mb.max(256)
            )
            .into_bytes(),
        );
        if net_mode == "umnet+passt" {
            let bind_label = if profile.lan_expose {
                "0.0.0.0 LAN"
            } else {
                "127.0.0.1"
            };
            let fwd_label = normalize_port_forwards(&profile.port_forwards)
                .ok()
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "none".into());
            let _ = tx_out.send(
                format!(
                    "\x1b[1;36m[Net]\x1b[0m Port forward ({bind_label}): {fwd_label}\r\n\x1b[1;36m[Net]\x1b[0m Guest iface: vec0 (IP 10.0.2.15/24, GW 10.0.2.2, DNS 1.1.1.1)\r\n"
                )
                .into_bytes(),
            );
        }
        let proc = if needs_shell_bootstrap(profile) {
            let (tx_pty, rx_pty) = std::sync::mpsc::channel::<Vec<u8>>();
            let proc = PtyProcess::spawn(&program, &args, &envs, cols, rows, tx_pty)?;
            let writer = proc.clone_writer()?;
            let _ = std::thread::Builder::new()
                .name("terapp-uml-bootstrap".into())
                .spawn(move || {
                    let mut tail_bytes: Vec<u8> = Vec::with_capacity(512);
                    let mut saw_init = false;
                    let mut bootstrapped = false;
                    while let Ok(chunk) = rx_pty.recv() {
                        if !bootstrapped {
                            tail_bytes.extend_from_slice(&chunk);
                            if tail_bytes.len() > 512 {
                                let excess = tail_bytes.len() - 512;
                                tail_bytes.drain(..excess);
                            }
                            let tail = String::from_utf8_lossy(&tail_bytes);
                            if detect_guest_shell_ready(&mut saw_init, &tail) {
                                bootstrapped = true;
                                std::thread::sleep(Duration::from_millis(120));
                                let _ = writer.write_all(
                                    b" mkdir -p /tmp/.t&&mount -t hostfs hostfs /tmp/.t 2>/dev/null&&cp /tmp/.t/b /tmp/.tb&&umount /tmp/.t 2>/dev/null;rmdir /tmp/.t 2>/dev/null;[ -f /tmp/.tb ]&&. /tmp/.tb\n",
                                );
                            }
                        }
                        if tx_out.send(chunk).is_err() {
                            break;
                        }
                    }
                });
            proc
        } else {
            PtyProcess::spawn(&program, &args, &envs, cols, rows, tx_out)?
        };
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
            // Best-effort graceful guest shutdown so ext4 remains clean
            let _ = p.write(
                b"\x03\nsync; poweroff -f 2>/dev/null || /usr/sbin/poweroff -f 2>/dev/null || /sbin/poweroff -f 2>/dev/null\n",
            );
            let deadline = Instant::now() + Duration::from_millis(900);
            while Instant::now() < deadline {
                if p.try_wait() {
                    cleanup_orphan_uml_processes();
                    return;
                }
                std::thread::sleep(Duration::from_millis(40));
            }
            p.stop();
            cleanup_orphan_uml_processes();
        }
    }

    fn state(&self) -> VmState {
        self.proc
            .as_ref()
            .map(|p| p.state())
            .unwrap_or(VmState::Stopped)
    }
}
