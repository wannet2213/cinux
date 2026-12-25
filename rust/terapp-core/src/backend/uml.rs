use super::{cleanup_orphan_uml_processes, BackendError, PtyProcess, VmBackend, VmState};
use crate::config::{build_umnet_fwd_spec, normalize_port_forwards, BackendKind, VmProfile};
use crate::disk::inspect_disk;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub struct UmlBackend {
    native_lib_dir: String,
    data_dir: String,
    shared_storage_dir: Option<PathBuf>,
    proc: Option<PtyProcess>,
    latest_size: Arc<Mutex<(usize, usize)>>,
}

impl UmlBackend {
    pub fn new(
        native_lib_dir: String,
        data_dir: String,
        shared_storage_dir: Option<PathBuf>,
    ) -> Self {
        Self {
            native_lib_dir,
            data_dir,
            shared_storage_dir,
            proc: None,
            latest_size: Arc::new(Mutex::new((60, 24))),
        }
    }
}

pub fn write_padded_boot_image(path: &Path, script: &str) -> std::io::Result<()> {
    let raw = script.as_bytes();
    let block = 4096usize;
    let padded_len = raw.len().max(1).div_ceil(block) * block;
    let mut buf = vec![0u8; padded_len];
    buf[..raw.len()].copy_from_slice(raw);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, buf)
}

pub fn build_uml_invocation(
    profile: &VmProfile,
    native_lib_dir: &str,
    data_dir: &str,
    shared_storage_dir: Option<&Path>,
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
    let uml_empty = data_path.join("uml_empty");
    let boot_img = data_path.join("uml_boot").join("boot.img");

    let active_hostfs_dir = if profile.shared_folder_enabled {
        shared_storage_dir
            .filter(|d| !d.as_os_str().is_empty())
            .unwrap_or(&uml_empty)
    } else {
        &uml_empty
    };

    if needs_shell_bootstrap(profile) {
        kernel_args.push(format!("ubd1r={}", boot_img.to_string_lossy()));
    }
    kernel_args.push(format!("hostfs={}", active_hostfs_dir.to_string_lossy()));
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
        let guest_ip = if profile.guest_ip.trim().is_empty() {
            "10.0.2.15"
        } else {
            profile.guest_ip.trim()
        };
        let gw_ip = if profile.gateway_ip.trim().is_empty() {
            "10.0.2.2"
        } else {
            profile.gateway_ip.trim()
        };
        let mac = if profile.mac_address.trim().is_empty() {
            "02:00:00:00:00:01"
        } else {
            profile.mac_address.trim()
        };
        let primary_dns = profile
            .dns_servers
            .split(',')
            .map(str::trim)
            .find(|s| !s.is_empty())
            .unwrap_or("1.1.1.1");

        let mut args = vec![
            "--passt".into(),
            passt_bin.to_string_lossy().into_owned(),
            "--addr".into(),
            guest_ip.into(),
            "--mask".into(),
            "24".into(),
            "--gw".into(),
            gw_ip.into(),
            "--mac".into(),
            mac.into(),
            "--dns".into(),
            primary_dns.into(),
        ];
        if profile.isolate_host_loopback {
            args.push("--isolate-loopback".into());
        }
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
    kernel_args.push(if profile.disk_readonly { "ro" } else { "rw" }.into());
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
    profile.auto_bootstrap
        && profile.distro_id != "debian-12-uml-docker"
        && !profile.cmdline.contains("init=/umarm-init")
}

pub fn sh_single_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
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
    profile: &VmProfile,
    net_enabled: bool,
    shared_storage_active: bool,
    cols: usize,
    rows: usize,
) -> String {
    let safe_cols = cols.max(20);
    let safe_rows = rows.max(8);
    let hostname = if profile.hostname.trim().is_empty() {
        "cinux"
    } else {
        profile.hostname.trim()
    };
    let q_hostname = sh_single_quote(hostname);

    let mut s = format!(
        "export HOME=/root\n\
export PATH=/run/cinux-bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin\n\
export TERM=xterm-256color\n\
export COLORTERM=truecolor\n\
export LANG=C.UTF-8\n\
mkdir -p /proc /sys /dev/pts /run /tmp /dev/shm 2>/dev/null || true\n\
chmod 1777 /tmp /dev/shm 2>/dev/null || true\n\
grep -q ' /proc ' /proc/mounts 2>/dev/null || mount -t proc proc /proc 2>/dev/null || true\n\
grep -q ' /sys ' /proc/mounts 2>/dev/null || mount -t sysfs sysfs /sys 2>/dev/null || true\n\
grep -q ' /dev/pts ' /proc/mounts 2>/dev/null || mount -t devpts devpts /dev/pts 2>/dev/null || true\n\
grep -q ' /run ' /proc/mounts 2>/dev/null || mount -t tmpfs tmpfs /run 2>/dev/null || true\n\
hostname {q_hostname} 2>/dev/null || true\n\
_SZ=\"$(stty size 2>/dev/null || true)\"\n\
if [ -z \"$_SZ\" ] || [ \"$_SZ\" = \"0 0\" ]; then\n\
  stty cols {safe_cols} rows {safe_rows} 2>/dev/null || true\n\
fi\n\
[ -d /root ] && cd /root || true\n\
if [ -n \"${{BASH_VERSION:-}}\" ]; then\n\
  PS1='\\[\\e[1;32m\\]root@{hostname}\\[\\e[0m\\]:\\[\\e[1;34m\\]\\w\\[\\e[0m\\]# '\n\
fi\n\
ip link set lo up 2>/dev/null || ifconfig lo up 2>/dev/null || true\n"
    );

    s.push_str(
        r#"mkdir -p /run/cinux-bin 2>/dev/null || true
cat <<'CINUX_CLIP_EOF' > /run/cinux-bin/cinux-clip
#!/bin/sh
set -u
PROG="$(basename "$0")"
MODE=""
case "$PROG" in
  pbcopy|clip-set|termux-clipboard-set) MODE="set" ;;
  pbpaste|clip-get|termux-clipboard-get) MODE="get" ;;
esac
if [ -z "$MODE" ]; then
  case "${1:-}" in
    set|-i|--in) MODE="set"; shift ;;
    get|-o|--out) MODE="get"; shift ;;
    -h|--help|"")
      printf 'Penggunaan:\n  cinux-clip set [teks]    (atau stdin -> pbcopy / termux-clipboard-set)\n  cinux-clip get           (pbpaste / termux-clipboard-get)\n' >&2
      exit 0
      ;;
    *) MODE="set" ;;
  esac
fi

TTY=""
if ( : </dev/tty >/dev/tty ) 2>/dev/null; then
  TTY="/dev/tty"
elif [ -c /dev/tty0 ]; then
  TTY="/dev/tty0"
fi

if [ "$MODE" = "set" ]; then
  if [ -n "$TTY" ]; then
    {
      printf '\033]52;c;'
      if [ "$#" -gt 0 ]; then
        printf '%s' "$*" | base64 | tr -d '\r\n'
      else
        base64 | tr -d '\r\n'
      fi
      printf '\007'
    } >"$TTY"
  else
    printf '\033]52;c;'
    if [ "$#" -gt 0 ]; then
      printf '%s' "$*" | base64 | tr -d '\r\n'
    else
      base64 | tr -d '\r\n'
    fi
    printf '\007'
  fi
  exit 0
fi

if [ -z "$TTY" ]; then
  printf 'cinux-clip: TTY tidak tersedia untuk membaca clipboard.\n' >&2
  exit 1
fi

OLD_STTY="$(stty -g <"$TTY" 2>/dev/null || true)"
restore_stty() {
  if [ -n "$OLD_STTY" ]; then
    stty "$OLD_STTY" <"$TTY" 2>/dev/null || true
  fi
}
trap restore_stty EXIT INT TERM HUP
stty -echo -icanon -icrnl -ixon min 0 time 15 <"$TTY" 2>/dev/null || stty -echo -icanon <"$TTY" 2>/dev/null || true

printf '\033]52;c;?\007' >"$TTY"

BEL="$(printf '\007')"
RESP=""
if [ -x /bin/bash ]; then
  RESP="$(/bin/bash -c 'IFS= read -r -t 2 -d "$1" r; printf "%s" "$r"' _ "$BEL" <"$TTY" 2>/dev/null || true)"
else
  i=0
  while [ "$i" -lt 8 ]; do
    CHUNK="$(dd bs=4096 count=1 <"$TTY" 2>/dev/null || true)"
    if [ -n "$CHUNK" ]; then
      RESP="${RESP}${CHUNK}"
      case "$RESP" in
        *"$BEL"*) break ;;
      esac
    fi
    i=$((i + 1))
  done
  RESP="${RESP%%"$BEL"*}"
fi

restore_stty
trap - EXIT INT TERM HUP

case "$RESP" in
  *"]52;"*)
    B64="${RESP##*;}"
    if [ -n "$B64" ]; then
      printf '%s\n' "$B64" | base64 -d
    fi
    exit 0
    ;;
  *)
    printf 'cinux-clip: tidak ada respons clipboard OSC 52 dari terminal.\n' >&2
    exit 1
    ;;
esac
CINUX_CLIP_EOF
chmod 755 /run/cinux-bin/cinux-clip 2>/dev/null || true
for _tc in pbcopy pbpaste clip-set clip-get termux-clipboard-set termux-clipboard-get terapp-clip; do
  ln -sf /run/cinux-bin/cinux-clip "/run/cinux-bin/$_tc" 2>/dev/null || true
done
if [ -d /usr/local/bin ] && [ -w /usr/local/bin ]; then
  for _tc in cinux-clip pbcopy pbpaste clip-set clip-get termux-clipboard-set termux-clipboard-get terapp-clip; do
    ln -sf /run/cinux-bin/cinux-clip "/usr/local/bin/$_tc" 2>/dev/null || true
  done
fi
"#,
    );

    for line in profile.extra_env.lines() {
        let trimmed = line.trim();
        if let Some((k, v)) = trimmed.split_once('=') {
            let key = k.trim();
            if !key.is_empty()
                && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            {
                s.push_str(&format!("export {key}={}\n", sh_single_quote(v)));
            }
        }
    }

    if profile.shared_folder_enabled && shared_storage_active {
        s.push_str(
            "mkdir -p /mnt/cinux /sdcard /root 2>/dev/null || true\n\
if ! grep -q ' /mnt/cinux ' /proc/mounts 2>/dev/null; then\n\
  mount -t hostfs hostfs /mnt/cinux 2>/dev/null || true\n\
fi\n\
if grep -q ' /mnt/cinux ' /proc/mounts 2>/dev/null; then\n\
  export CINUX_STORAGE=/mnt/cinux\n\
  ln -sfn /mnt/cinux /sdcard/cinux 2>/dev/null || true\n\
  ln -sfn /mnt/cinux /root/cinux 2>/dev/null || true\n\
  rmdir /mnt/shared 2>/dev/null || true\n\
  ln -sfn /mnt/cinux /mnt/shared 2>/dev/null || true\n\
  printf '\\033[1;36m[Cinux]\\033[0m Storage Android aktif: /mnt/cinux (shortcut: /sdcard/cinux, ~/cinux)\\n'\n\
else\n\
  printf '\\033[1;33m[Cinux]\\033[0m Gagal mount /sdcard/cinux via hostfs (periksa izin storage Android).\\n'\n\
fi\n",
        );
    } else if profile.shared_folder_enabled {
        s.push_str(
            "printf '\\033[1;33m[Cinux]\\033[0m Storage /sdcard/cinux belum aktif — beri izin di tab VMs & Image.\\n'\n",
        );
    }

    if net_enabled {
        let guest_ip = if profile.guest_ip.trim().is_empty() {
            "10.0.2.15"
        } else {
            profile.guest_ip.trim()
        };
        let gw_ip = if profile.gateway_ip.trim().is_empty() {
            "10.0.2.2"
        } else {
            profile.gateway_ip.trim()
        };
        let dns_list: Vec<&str> = profile
            .dns_servers
            .split(',')
            .map(str::trim)
            .filter(|d| !d.is_empty())
            .collect();
        let dns_lines = if dns_list.is_empty() {
            "nameserver 1.1.1.1\\nnameserver 8.8.8.8\\n".to_string()
        } else {
            dns_list
                .iter()
                .map(|d| format!("nameserver {d}\\n"))
                .collect::<String>()
        };
        let dns_label = if dns_list.is_empty() {
            "1.1.1.1, 8.8.8.8".to_string()
        } else {
            dns_list.join(", ")
        };
        let bind_label = if profile.lan_expose {
            "0.0.0.0 LAN"
        } else {
            "127.0.0.1"
        };
        let fwd_label = normalize_port_forwards(&profile.port_forwards).unwrap_or_default();
        s.push_str(&format!(
            "if ip link show vec0 >/dev/null 2>&1 || [ -d /sys/class/net/vec0 ]; then\n\
  ip link set vec0 up 2>/dev/null || ifconfig vec0 up 2>/dev/null || true\n\
  ip addr replace {guest_ip}/24 dev vec0 2>/dev/null || ip addr add {guest_ip}/24 dev vec0 2>/dev/null || true\n\
  ip route replace default via {gw_ip} dev vec0 2>/dev/null || ip route add default via {gw_ip} 2>/dev/null || true\n\
  mkdir -p /etc 2>/dev/null || true\n\
  rm -f /etc/resolv.conf 2>/dev/null || true\n\
  printf '{dns_lines}' > /etc/resolv.conf 2>/dev/null || true\n\
  chmod 644 /etc/resolv.conf 2>/dev/null || true\n\
  printf '\\033[1;32m[Cinux]\\033[0m Network aktif: vec0 {guest_ip}/24 -> GW {gw_ip} | DNS {dns_label}\\n'\n"
        ));
        if !fwd_label.is_empty() {
            s.push_str(&format!(
                "  printf '\\033[1;36m[Cinux]\\033[0m Port forward ({bind_label}): {fwd_label}\\n'\n"
            ));
        }
        s.push_str(
            "else\n\
  printf '\\033[1;33m[Cinux]\\033[0m Interface vec0 tidak ditemukan.\\n'\n\
fi\n",
        );
    } else {
        s.push_str(
            "printf '\\033[1;33m[Cinux]\\033[0m Linux siap (mode offline - aktifkan Net di tab VMs & Image untuk internet).\\n'\n",
        );
    }

    let startup = profile.startup_cmd.trim();
    if !startup.is_empty() {
        s.push_str(&format!("{startup}\n"));
    }

    s.push_str(&format!(
        "rm -f /tmp/.tb 2>/dev/null || true\n\
[ -c /dev/tty0 ] || mknod -m 600 /dev/tty0 c 4 0 2>/dev/null || true\n\
if [ \"$$\" -eq 1 ] && [ -c /dev/tty0 ] && command -v setsid >/dev/null 2>&1; then\n\
  TERAPP_SH=/bin/sh\n\
  [ -x /bin/bash ] && TERAPP_SH=/bin/bash\n\
  [ \"$TERAPP_SH\" = /bin/bash ] && export PS1='\\[\\e[1;32m\\]root@{hostname}\\[\\e[0m\\]:\\[\\e[1;34m\\]\\w\\[\\e[0m\\]# '\n\
  if setsid -w true >/dev/null 2>&1; then\n\
    while true; do\n\
      stty isig icanon echo </dev/tty0 2>/dev/null || true\n\
      setsid -w -c \"$TERAPP_SH\" -i </dev/tty0 >/dev/tty0 2>&1\n\
      printf '\\n\\033[1;33m[Cinux]\\033[0m Shell keluar, memulai sesi baru...\\n'\n\
    done\n\
  else\n\
    stty isig icanon echo </dev/tty0 2>/dev/null || true\n\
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
        let uml_empty = data_path.join("uml_empty");
        std::fs::create_dir_all(&uml_home)?;
        std::fs::create_dir_all(&uml_tmp)?;
        std::fs::create_dir_all(&uml_boot)?;
        std::fs::create_dir_all(&uml_empty)?;

        let effective_shared_dir: Option<&Path> = if profile.shared_folder_enabled {
            self.shared_storage_dir
                .as_deref()
                .filter(|d| !d.as_os_str().is_empty())
                .filter(|dir| {
                    if !dir.exists() {
                        let _ = std::fs::create_dir_all(dir);
                    }
                    dir.is_dir() && std::fs::read_dir(dir).is_ok()
                })
        } else {
            None
        };

        cleanup_orphan_uml_processes();
        cleanup_stale_uml_tmp(&uml_tmp);

        let (program, args, envs) = build_uml_invocation(
            profile,
            &self.native_lib_dir,
            &self.data_dir,
            effective_shared_dir,
        )?;
        let net_mode = if program.ends_with("libuml_umnet.so") {
            "umnet+passt"
        } else {
            "offline"
        };
        let boot_script = generate_uml_boot_script(
            profile,
            net_mode == "umnet+passt",
            effective_shared_dir.is_some(),
            cols,
            rows,
        );
        write_padded_boot_image(&uml_boot.join("boot.img"), &boot_script)?;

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
        if let Ok(mut sz) = self.latest_size.lock() {
            *sz = (cols, rows);
        }
        let proc = if needs_shell_bootstrap(profile) {
            let (tx_pty, rx_pty) = std::sync::mpsc::channel::<Vec<u8>>();
            // Keep acquire_ctty=false so libuml_kernel.so's winch_thread can acquire TIOCSCTTY for SIGWINCH.
            let proc = PtyProcess::spawn_with_ctty(&program, &args, &envs, cols, rows, tx_pty, false)?;
            let mut writer_opt = Some(proc.clone_writer()?);
            let latest_size = Arc::clone(&self.latest_size);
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
                                if let Some(writer) = writer_opt.take() {
                                    let _ = writer.write_all(
                                        b" ([ -b /dev/ubdb ]||mknod /dev/ubdb b 98 16 2>/dev/null);dd if=/dev/ubdb bs=4096 2>/dev/null|tr -d '\\000'>/tmp/.tb;[ -s /tmp/.tb ]&&. /tmp/.tb\n",
                                    );
                                    if let Ok((c, r)) = latest_size.lock().map(|g| *g) {
                                        writer.resize(c, r);
                                    }
                                    let size_sync = Arc::clone(&latest_size);
                                    let _ = std::thread::Builder::new()
                                        .name("terapp-uml-winch".into())
                                        .spawn(move || {
                                            std::thread::sleep(Duration::from_millis(350));
                                            if let Ok((c, r)) = size_sync.lock().map(|g| *g) {
                                                writer.resize(c, r);
                                            }
                                        });
                                }
                            }
                        }
                        if tx_out.send(chunk).is_err() {
                            break;
                        }
                    }
                });
            proc
        } else {
            PtyProcess::spawn_with_ctty(&program, &args, &envs, cols, rows, tx_out, false)?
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
        if let Ok(mut sz) = self.latest_size.lock() {
            *sz = (cols, rows);
        }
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
