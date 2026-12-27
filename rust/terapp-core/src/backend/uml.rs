use super::uml_net::{create_uml_net_socketpair, ForwardTarget, UmlNetBridge, UmlNetConfig, UmlNetHandle};
use super::{BackendError, PtyProcess, VmBackend, VmState};
use crate::config::{normalize_port_forwards, BackendKind, VmProfile};
use crate::disk::inspect_disk;
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

fn current_unix_epoch() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn format_utc_datetime(epoch_secs: u64) -> String {
    let days = (epoch_secs / 86_400) as i64;
    let secs_of_day = epoch_secs % 86_400;
    let hour = secs_of_day / 3600;
    let minute = (secs_of_day % 3600) / 60;
    let second = secs_of_day % 60;

    // Howard Hinnant's civil_from_days algorithm (days since 1970-01-01)
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + if m <= 2 { 1 } else { 0 };
    format!("{year:04}-{m:02}-{d:02} {hour:02}:{minute:02}:{second:02}")
}

pub struct UmlBackend {
    native_lib_dir: String,
    data_dir: String,
    shared_storage_dir: Option<PathBuf>,
    proc: Option<PtyProcess>,
    net_bridge: Option<UmlNetHandle>,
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
            net_bridge: None,
            latest_size: Arc::new(Mutex::new((60, 24))),
        }
    }
}

impl Drop for UmlBackend {
    fn drop(&mut self) {
        if let Some(mut bridge) = self.net_bridge.take() {
            bridge.stop();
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

fn sanitize_vm_dir_name(id: &str) -> String {
    let cleaned: String = id
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.is_empty() {
        "default".into()
    } else {
        cleaned
    }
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
            let root_part = disk_info.as_ref().and_then(|d| d.root_partition);
            append_disk_args(&mut kernel_args, profile, disk_path, fmt, root_part);
        } else {
            return Err(BackendError::InvalidConfig(
                "Disk image masih kosong (sparse). Unduh Debian 12 + Docker atau impor image ext4 terlebih dahulu."
                    .into(),
            ));
        }
    } else if disk_is_populated {
        let fmt = disk_info.as_ref().map(|d| d.format.as_str()).unwrap_or("");
        let root_part = disk_info.as_ref().and_then(|d| d.root_partition);
        append_disk_args(&mut kernel_args, profile, disk_path, fmt, root_part);
    } else {
        return Err(BackendError::InvalidConfig(
            "Disk image masih kosong (sparse). Unduh Debian 12 + Docker atau impor image ext4 terlebih dahulu."
                .into(),
        ));
    }

    let data_path = Path::new(data_dir);
    let safe_id = sanitize_vm_dir_name(&profile.id);
    let uml_home = data_path.join("uml_home").join(&safe_id);
    let uml_tmp = data_path.join("uml_tmp").join(&safe_id);
    let uml_empty = data_path.join("uml_empty");
    let boot_img = data_path.join("uml_boot").join(&safe_id).join("boot.img");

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

    if profile.net_enabled {
        let mac = if profile.mac_address.trim().is_empty() {
            "02:00:00:00:00:01"
        } else {
            profile.mac_address.trim()
        };
        kernel_args.push(format!("vec0:transport=fd,fd=3,mac={mac}"));
    }
    Ok((kernel_bin.to_string_lossy().into_owned(), kernel_args, envs))
}

fn append_disk_args(
    kernel_args: &mut Vec<String>,
    profile: &VmProfile,
    disk_path: &str,
    disk_format: &str,
    root_partition: Option<u32>,
) {
    kernel_args.push(format!("ubd0={disk_path}"));
    let explicit_root = profile
        .cmdline
        .split_whitespace()
        .find(|tok| tok.starts_with("root=/dev/ubd"))
        .map(str::to_owned);
    if let Some(root_tok) = explicit_root {
        kernel_args.push(root_tok);
    } else if let Some(part) = root_partition {
        kernel_args.push(format!("root=/dev/ubda{part}"));
    } else if disk_format == "GPT (raw)" || disk_format == "MBR (raw)" {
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
    if profile.init_mode == "systemd_fast" && profile.auto_bootstrap {
        // Stage 1 runs in /bin/bash as PID 1, configures systemd drop-ins/units, then execs systemd.
        kernel_args.push("init=/bin/bash".into());
    } else if profile.init_mode == "openrc" && profile.auto_bootstrap {
        // Stage 1 runs in /bin/sh as PID 1, configures OpenRC & inittab, then execs /sbin/init.
        kernel_args.push("init=/bin/sh".into());
    } else if profile.auto_bootstrap {
        if let Some(init_tok) = explicit_init.filter(|t| t != "init=/umarm-init") {
            kernel_args.push(init_tok);
        } else if profile.distro_id.starts_with("debian-")
            || profile.distro_id.starts_with("armbian-")
            || profile.distro_id.starts_with("custom-")
        {
            kernel_args.push("init=/bin/bash".into());
        } else {
            kernel_args.push("init=/bin/sh".into());
        }
    } else if let Some(init_tok) = explicit_init {
        kernel_args.push(init_tok);
    } else if profile.distro_id == "debian-12-uml-docker" {
        kernel_args.push("init=/umarm-init".into());
    } else if profile.distro_id.starts_with("debian-")
        || profile.distro_id.starts_with("armbian-")
        || profile.distro_id.starts_with("custom-")
    {
        kernel_args.push("init=/bin/bash".into());
    } else {
        kernel_args.push("init=/bin/sh".into());
    }
}

fn needs_shell_bootstrap(profile: &VmProfile) -> bool {
    if !profile.auto_bootstrap {
        return false;
    }
    if matches!(profile.init_mode.as_str(), "systemd_fast" | "openrc") {
        return true;
    }
    let explicit_init = profile
        .cmdline
        .split_whitespace()
        .find(|tok| tok.starts_with("init="));
    matches!(
        explicit_init,
        None | Some("init=/umarm-init") | Some("init=/bin/bash") | Some("init=/bin/sh")
    )
}

pub fn sh_single_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

pub fn detect_guest_shell_ready(saw_init: &mut bool, tail: &str) -> bool {
    if tail.contains("Run /bin/")
        || tail.contains("Run /usr/bin/")
        || tail.contains("Run /sbin/")
    {
        *saw_init = true;
    }
    if !*saw_init {
        return false;
    }
    tail.ends_with("# ") || tail.ends_with(":/# ") || tail.ends_with("~ # ")
}

fn append_cinux_clip_install(s: &mut String) {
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
}

fn append_extra_env_block(s: &mut String, extra_env: &str) {
    for line in extra_env.lines() {
        let trimmed = line.trim();
        if let Some((k, v)) = trimmed.split_once('=') {
            let key = k.trim();
            if !key.is_empty() && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                s.push_str(&format!("export {key}={}\n", sh_single_quote(v)));
            }
        }
    }
}

fn append_shared_storage_block(
    s: &mut String,
    profile: &VmProfile,
    shared_storage_active: bool,
    banner_file: Option<&str>,
) {
    let sink = banner_file
        .map(|f| format!(" >> {f}"))
        .unwrap_or_default();
    if profile.shared_folder_enabled && shared_storage_active {
        s.push_str(&format!(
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
  printf '\\033[1;36m[Cinux]\\033[0m Storage Android aktif: /mnt/cinux (shortcut: /sdcard/cinux, ~/cinux)\\n'{sink}\n\
else\n\
  printf '\\033[1;33m[Cinux]\\033[0m Gagal mount /sdcard/cinux via hostfs (periksa izin storage Android).\\n'{sink}\n\
fi\n"
        ));
    } else if profile.shared_folder_enabled {
        s.push_str(&format!(
            "printf '\\033[1;33m[Cinux]\\033[0m Storage /sdcard/cinux belum aktif — beri izin di tab VM.\\n'{sink}\n"
        ));
    }
}

fn append_network_block(
    s: &mut String,
    profile: &VmProfile,
    net_enabled: bool,
    banner_file: Option<&str>,
) {
    let sink = banner_file
        .map(|f| format!(" >> {f}"))
        .unwrap_or_default();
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
  ip route replace default via {gw_ip} dev vec0 2>/dev/null || ip route add default via {gw_ip} 2>/dev/null || true
  echo 1 > /proc/sys/net/ipv4/ip_forward 2>/dev/null || sysctl -w net.ipv4.ip_forward=1 >/dev/null 2>&1 || true
  if command -v iptables >/dev/null 2>&1; then
    iptables -t nat -C POSTROUTING ! -o vec0 -s {gw_ip} -j MASQUERADE 2>/dev/null || iptables -t nat -A POSTROUTING ! -o vec0 -s {gw_ip} -j MASQUERADE 2>/dev/null || true
    iptables -C FORWARD -i vec0 ! -o vec0 -s {gw_ip} -j ACCEPT 2>/dev/null || iptables -I FORWARD 1 -i vec0 ! -o vec0 -s {gw_ip} -j ACCEPT 2>/dev/null || true
    iptables -C FORWARD ! -i vec0 -o vec0 -d {gw_ip} -m conntrack --ctstate ESTABLISHED,RELATED -j ACCEPT 2>/dev/null || iptables -I FORWARD 1 ! -i vec0 -o vec0 -d {gw_ip} -m conntrack --ctstate ESTABLISHED,RELATED -j ACCEPT 2>/dev/null || iptables -C FORWARD ! -i vec0 -o vec0 -d {gw_ip} -j ACCEPT 2>/dev/null || iptables -I FORWARD 1 ! -i vec0 -o vec0 -d {gw_ip} -j ACCEPT 2>/dev/null || true
  elif command -v nft >/dev/null 2>&1; then
    nft add table ip cinux_fwd 2>/dev/null || true
    nft 'add chain ip cinux_fwd postrouting {{ type nat hook postrouting priority 100; policy accept; }}' 2>/dev/null || true
    nft 'add chain ip cinux_fwd forward {{ type filter hook forward priority 0; policy accept; }}' 2>/dev/null || true
    nft flush chain ip cinux_fwd postrouting 2>/dev/null || true
    nft flush chain ip cinux_fwd forward 2>/dev/null || true
    nft add rule ip cinux_fwd postrouting 'oifname != \"vec0\"' ip saddr {gw_ip} masquerade 2>/dev/null || true
    nft add rule ip cinux_fwd forward 'iifname \"vec0\"' 'oifname != \"vec0\"' ip saddr {gw_ip} accept 2>/dev/null || true
    nft add rule ip cinux_fwd forward 'iifname != \"vec0\"' 'oifname \"vec0\"' ip daddr {gw_ip} ct state established,related accept 2>/dev/null || true
  fi
  mkdir -p /etc 2>/dev/null || true\n\
  rm -f /etc/resolv.conf 2>/dev/null || true\n\
  printf '{dns_lines}' > /etc/resolv.conf 2>/dev/null || true\n\
  chmod 644 /etc/resolv.conf 2>/dev/null || true\n\
  printf '\\033[1;32m[Cinux]\\033[0m Network aktif: vec0 {guest_ip}/24 -> GW {gw_ip} | DNS {dns_label}\\n'{sink}\n"
        ));
        if !fwd_label.is_empty() {
            s.push_str(&format!(
                "  printf '\\033[1;36m[Cinux]\\033[0m Port forward ({bind_label}): {fwd_label}\\n'{sink}\n"
            ));
        }
        s.push_str(&format!(
            "else\n\
  printf '\\033[1;33m[Cinux]\\033[0m Interface vec0 tidak ditemukan.\\n'{sink}\n\
fi\n"
        ));
    } else {
        s.push_str(&format!(
            "printf '\\033[1;33m[Cinux]\\033[0m Linux siap (mode offline - aktifkan Net di tab VM untuk internet).\\n'{sink}\n"
        ));
    }
}

fn append_resize2fs_block(s: &mut String, banner_file: Option<&str>) {
    let sink = banner_file
        .map(|f| format!(" >> {f}"))
        .unwrap_or_default();
    s.push_str(
        &r#"_rdev="$(awk '$2=="/"{print $1; exit}' /proc/mounts 2>/dev/null || true)"
case "$_rdev" in
  /dev/ubd*|/dev/vd*|/dev/sd*) ;;
  *)
    _rdev=""
    for _tok in $(cat /proc/cmdline 2>/dev/null || true); do
      case "$_tok" in
        root=/dev/*) _rdev="${_tok#root=}"; break ;;
      esac
    done
    ;;
esac
if [ -n "$_rdev" ] && [ -b "$_rdev" ]; then
  [ -e /dev/root ] || ln -s "$_rdev" /dev/root 2>/dev/null || true
  if [ -w / ] && command -v resize2fs >/dev/null 2>&1; then
    _fs_kb_before="$(df -k / 2>/dev/null | awk 'NF>=5 && $NF=="/"{print $(NF-4); exit}' || echo 0)"
    resize2fs "$_rdev" >/dev/null 2>&1 || true
    _fs_kb_after="$(df -k / 2>/dev/null | awk 'NF>=5 && $NF=="/"{print $(NF-4); exit}' || echo 0)"
    if [ "${_fs_kb_after:-0}" -gt $(( ${_fs_kb_before:-0} + 4096 )) ] 2>/dev/null; then
      _fs_h="$(df -h / 2>/dev/null | awk 'NF>=5 && $NF=="/"{print $(NF-4); exit}' || true)"
      printf '\033[1;32m[Cinux]\033[0m Storage root diperluas otomatis ke %s (%s)\n' "${_fs_h:-${_fs_kb_after}K}" "$_rdev"__CINUX_SINK__
    fi
  fi
fi
"#
        .replace("__CINUX_SINK__", &sink),
    );
}

fn append_fstab_sanitizer(s: &mut String) {
    s.push_str(
        r#"  if [ -f /etc/fstab ]; then
    [ -f /etc/fstab.cinux.orig ] || cp -p /etc/fstab /etc/fstab.cinux.orig 2>/dev/null || true
    : > /etc/fstab.cinux.tmp
    while IFS= read -r _fl || [ -n "$_fl" ]; do
      set -f
      set -- $_fl
      set +f
      if [ "$#" -lt 3 ]; then
        printf '%s\n' "$_fl" >> /etc/fstab.cinux.tmp
        continue
      fi
      case "$1" in
        \#*)
          printf '%s\n' "$_fl" >> /etc/fstab.cinux.tmp
          continue
          ;;
      esac
      _fdev="$1"; _fmp="$2"; _ffs="$3"; _fopts="${4:-defaults}"; _fdump="${5:-0}"
      case "$_fmp" in
        /|/boot|/boot/efi|/boot/firmware|/efi)
          printf '# cinux-disabled: %s\n' "$_fl" >> /etc/fstab.cinux.tmp
          continue
          ;;
      esac
      case "$_ffs" in
        vfat|fat|msdos|exfat|ntfs|ntfs3|swap|btrfs|xfs|f2fs|fuse*)
          printf '# cinux-disabled: %s\n' "$_fl" >> /etc/fstab.cinux.tmp
          continue
          ;;
      esac
      case "$_fopts" in
        *nofail*) ;;
        *) _fopts="${_fopts},nofail" ;;
      esac
      printf '%s %s %s %s %s 0\n' "$_fdev" "$_fmp" "$_ffs" "$_fopts" "$_fdump" >> /etc/fstab.cinux.tmp
    done < /etc/fstab
    mv -f /etc/fstab.cinux.tmp /etc/fstab 2>/dev/null || true
  fi
"#,
    );
}

fn append_profile_and_console_scripts(
    s: &mut String,
    profile: &VmProfile,
    shared_storage_active: bool,
    hostname: &str,
    safe_cols: usize,
    safe_rows: usize,
) {
    s.push_str(
        "  cat <<'CINUX_PROF_EOF' > /etc/profile.d/99-cinux.sh\n\
export HOME=/root\n\
export PATH=/run/cinux-bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin\n\
export TERM=xterm-256color\n\
export COLORTERM=truecolor\n\
export LANG=C.UTF-8\n",
    );
    if profile.shared_folder_enabled && shared_storage_active {
        s.push_str("export CINUX_STORAGE=/mnt/cinux\n");
    }
    append_extra_env_block(s, &profile.extra_env);
    s.push_str(&format!(
        "if [ -n \"${{BASH_VERSION:-}}\" ] || [ -n \"${{BB_ASH_VERSION:-}}\" ]; then\n\
  PS1='\\[\\e[1;32m\\]root@{hostname}\\[\\e[0m\\]:\\[\\e[1;34m\\]\\w\\[\\e[0m\\]# '\n\
fi\n\
CINUX_PROF_EOF\n"
    ));
    s.push_str(&format!(
        "  cat <<'CINUX_CON_SH_EOF' > /usr/local/sbin/cinux-console.sh\n\
#!/bin/sh\n\
stty isig icanon echo 2>/dev/null || true\n\
_sz=\"$(stty size 2>/dev/null || true)\"\n\
if [ -z \"$_sz\" ] || [ \"$_sz\" = \"0 0\" ]; then\n\
  stty cols {safe_cols} rows {safe_rows} 2>/dev/null || true\n\
fi\n\
[ -f /run/cinux-banner.txt ] && cat /run/cinux-banner.txt\n\
[ -f /etc/profile.d/99-cinux.sh ] && . /etc/profile.d/99-cinux.sh\n\
cd /root 2>/dev/null || true\n\
if [ -x /bin/bash ]; then\n\
  exec /bin/bash -l\n\
fi\n\
exec /bin/sh -l\n\
CINUX_CON_SH_EOF\n\
  chmod 755 /usr/local/sbin/cinux-console.sh 2>/dev/null || true\n"
    ));
}

#[allow(clippy::too_many_arguments)]
fn append_cinux_setup_script(
    s: &mut String,
    profile: &VmProfile,
    net_enabled: bool,
    shared_storage_active: bool,
    host_epoch: u64,
    utc_str: &str,
    mode_banner: &str,
) {
    s.push_str(
        "  cat <<'CINUX_SETUP_EOF' > /usr/local/sbin/cinux-setup.sh\n\
#!/bin/sh\n\
export PATH=/run/cinux-bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin\n\
mkdir -p /dev/pts /dev/shm /run 2>/dev/null || true\n\
chmod 1777 /dev/shm 2>/dev/null || true\n\
grep -q ' /dev/pts ' /proc/mounts 2>/dev/null || mount -t devpts devpts /dev/pts 2>/dev/null || true\n\
grep -q ' /dev/shm ' /proc/mounts 2>/dev/null || mount -t tmpfs tmpfs /dev/shm 2>/dev/null || true\n\
: > /run/cinux-banner.txt\n",
    );
    append_resize2fs_block(s, Some("/run/cinux-banner.txt"));
    s.push_str("ip link set lo up 2>/dev/null || ifconfig lo up 2>/dev/null || true\n");
    append_cinux_clip_install(s);
    append_extra_env_block(s, &profile.extra_env);
    if host_epoch >= 1_700_000_000 {
        s.push_str(&format!(
            "_now=\"$(date +%s 2>/dev/null || echo 0)\"\n\
if [ \"$_now\" -lt {host_epoch} ] 2>/dev/null; then\n\
  date -u -s \"@{host_epoch}\" >/dev/null 2>&1 || date -u -s \"{utc_str}\" >/dev/null 2>&1 || true\n\
fi\n"
        ));
    }
    append_shared_storage_block(
        s,
        profile,
        shared_storage_active,
        Some("/run/cinux-banner.txt"),
    );
    append_network_block(s, profile, net_enabled, Some("/run/cinux-banner.txt"));
    s.push_str("printf '\\033[1;36m[Cinux]\\033[0m Waktu sistem: %s\\n' \"$(date -u '+%Y-%m-%d %H:%M:%S UTC' 2>/dev/null || true)\" >> /run/cinux-banner.txt\n");
    s.push_str(&format!(
        "printf '\\033[1;32m[Cinux]\\033[0m {mode_banner}\\n' >> /run/cinux-banner.txt\n"
    ));
    s.push_str(
        "if command -v dockerd >/dev/null 2>&1 && { [ -e /lib/systemd/system/docker.service ] || [ -e /usr/lib/systemd/system/docker.service ]; } && [ ! -e /etc/systemd/system/multi-user.target.wants/docker.service ]; then\n\
  printf '\\033[1;36m[Cinux]\\033[0m Docker terdeteksi — aktifkan layanan: systemctl enable --now docker\\n' >> /run/cinux-banner.txt\n\
fi\n",
    );
    let startup = profile.startup_cmd.trim();
    if !startup.is_empty() {
        s.push_str(&format!("{startup}\n"));
    }
    s.push_str(
        "CINUX_SETUP_EOF\n\
  chmod 755 /usr/local/sbin/cinux-setup.sh 2>/dev/null || true\n",
    );
}

#[allow(clippy::too_many_arguments)]
fn generate_openrc_body(
    profile: &VmProfile,
    net_enabled: bool,
    shared_storage_active: bool,
    hostname: &str,
    q_hostname: &str,
    safe_cols: usize,
    safe_rows: usize,
    host_epoch: u64,
    utc_str: &str,
) -> String {
    let mut s = String::new();
    s.push_str("if [ -x /sbin/openrc ] && [ -x /sbin/init ] && [ -w /etc ]; then\n");
    s.push_str(&format!(
        "  printf '%s\\n' {q_hostname} > /etc/hostname 2>/dev/null || true\n\
  mkdir -p /etc/profile.d /usr/local/sbin /etc/init.d /etc/runlevels/sysinit /etc/runlevels/boot /etc/runlevels/default /etc/runlevels/shutdown 2>/dev/null || true\n"
    ));
    append_fstab_sanitizer(&mut s);
    s.push_str(
        r##"  if [ -f /etc/rc.conf ]; then
    _in_cinux=0
    : > /etc/rc.conf.cinux.tmp
    while IFS= read -r _rl || [ -n "$_rl" ]; do
      case "$_rl" in
        "# cinux-rc-begin") _in_cinux=1; continue ;;
        "# cinux-rc-end") _in_cinux=0; continue ;;
      esac
      [ "$_in_cinux" -eq 0 ] && printf '%s\n' "$_rl" >> /etc/rc.conf.cinux.tmp
    done < /etc/rc.conf
    mv -f /etc/rc.conf.cinux.tmp /etc/rc.conf 2>/dev/null || true
  fi
  cat <<'CINUX_RC_CONF_EOF' >> /etc/rc.conf
# cinux-rc-begin
rc_sys="uml"
rc_interactive="NO"
rc_depend_strict="NO"
rc_cgroup_mode="unified"
# cinux-rc-end
CINUX_RC_CONF_EOF
"##,
    );
    append_profile_and_console_scripts(
        &mut s,
        profile,
        shared_storage_active,
        hostname,
        safe_cols,
        safe_rows,
    );
    append_cinux_setup_script(
        &mut s,
        profile,
        net_enabled,
        shared_storage_active,
        host_epoch,
        utc_str,
        "Mode OpenRC aktif (PID 1: init + openrc) — cek layanan: rc-status / rc-service",
    );
    s.push_str(
        r#"  cat <<'CINUX_ORC_SETUP_EOF' > /etc/init.d/cinux-setup
#!/sbin/openrc-run
description="Cinux Network, Storage, Clock and Clipboard Setup"

depend() {
  need localmount
  use loopback
  after bootmisc localmount loopback
  provide net
}

start() {
  ebegin "Starting Cinux environment (vec0, /sdcard/cinux, clock)"
  /usr/local/sbin/cinux-setup.sh
  eend $?
}
CINUX_ORC_SETUP_EOF
  chmod 755 /etc/init.d/cinux-setup 2>/dev/null || true
  for _rl in sysinit boot default; do
    for _bad in hwclock swclock modules modloop hwdrivers keymaps consolefont swap networking fsck mdev udev udev-trigger udev-settle cloud-init-local cloud-init cloud-config cloud-final; do
      rm -f "/etc/runlevels/$_rl/$_bad" 2>/dev/null || true
    done
  done
  for _svc in devfs dmesg cgroups; do
    [ -e "/etc/init.d/$_svc" ] && ln -sfn "/etc/init.d/$_svc" "/etc/runlevels/sysinit/$_svc" 2>/dev/null || true
  done
  for _svc in procfs root localmount hostname loopback sysctl bootmisc cinux-setup; do
    [ -e "/etc/init.d/$_svc" ] && ln -sfn "/etc/init.d/$_svc" "/etc/runlevels/boot/$_svc" 2>/dev/null || true
  done
  for _svc in local; do
    [ -e "/etc/init.d/$_svc" ] && ln -sfn "/etc/init.d/$_svc" "/etc/runlevels/default/$_svc" 2>/dev/null || true
  done
  for _svc in killprocs mount-ro savecache; do
    [ -e "/etc/init.d/$_svc" ] && ln -sfn "/etc/init.d/$_svc" "/etc/runlevels/shutdown/$_svc" 2>/dev/null || true
  done
  if [ -f /etc/inittab ] && [ ! -f /etc/inittab.cinux.orig ]; then
    cp -p /etc/inittab /etc/inittab.cinux.orig 2>/dev/null || true
  fi
  cat <<'CINUX_INITTAB_EOF' > /etc/inittab
::sysinit:/sbin/openrc sysinit
::sysinit:/sbin/openrc boot
::wait:/sbin/openrc default
tty0::respawn:/usr/local/sbin/cinux-console.sh
::ctrlaltdel:/sbin/reboot
::shutdown:/sbin/openrc shutdown
CINUX_INITTAB_EOF
  rm -f /tmp/.tb 2>/dev/null || true
  printf '\033[1;36m[Cinux]\033[0m Memulai OpenRC (mode OpenRC)...\n'
  exec /sbin/init
fi
printf '\033[1;33m[Cinux]\033[0m OpenRC (/sbin/openrc) tidak ditemukan atau disk read-only — lanjut dengan Fast Shell.\n'
"#,
    );
    s.push_str(&generate_fast_shell_body(
        profile,
        net_enabled,
        shared_storage_active,
        hostname,
    ));
    s
}

fn generate_fast_shell_body(
    profile: &VmProfile,
    net_enabled: bool,
    shared_storage_active: bool,
    hostname: &str,
) -> String {
    let mut s = String::new();
    append_resize2fs_block(&mut s, None);
    s.push_str(
        "mkdir -p /sys/fs/cgroup 2>/dev/null || true\n\
grep -q ' /sys/fs/cgroup ' /proc/mounts 2>/dev/null || mount -t cgroup2 none /sys/fs/cgroup 2>/dev/null || true\n",
    );
    append_cinux_clip_install(&mut s);
    append_extra_env_block(&mut s, &profile.extra_env);
    append_shared_storage_block(&mut s, profile, shared_storage_active, None);
    append_network_block(&mut s, profile, net_enabled, None);
    s.push_str("printf '\\033[1;36m[Cinux]\\033[0m Waktu sistem: %s\\n' \"$(date -u '+%Y-%m-%d %H:%M:%S UTC' 2>/dev/null || true)\"\n");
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

pub fn generate_uml_boot_script(
    profile: &VmProfile,
    net_enabled: bool,
    shared_storage_active: bool,
    cols: usize,
    rows: usize,
) -> String {
    generate_uml_boot_script_with_epoch(
        profile,
        net_enabled,
        shared_storage_active,
        cols,
        rows,
        current_unix_epoch(),
    )
}

pub fn generate_uml_boot_script_with_epoch(
    profile: &VmProfile,
    net_enabled: bool,
    shared_storage_active: bool,
    cols: usize,
    rows: usize,
    host_epoch: u64,
) -> String {
    let safe_cols = cols.max(20);
    let safe_rows = rows.max(8);
    let hostname = if profile.hostname.trim().is_empty() {
        "cinux"
    } else {
        profile.hostname.trim()
    };
    let q_hostname = sh_single_quote(hostname);
    let utc_str = format_utc_datetime(host_epoch);

    let mut s = format!(
        "export HOME=/root\n\
export PATH=/run/cinux-bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin\n\
export TERM=xterm-256color\n\
export COLORTERM=truecolor\n\
export LANG=C.UTF-8\n\
mkdir -p /proc /sys /dev/pts /run /tmp /dev/shm 2>/dev/null || true\n\
chmod 1777 /tmp /dev/shm 2>/dev/null || true\n\
grep -q ' /proc ' /proc/mounts 2>/dev/null || mount -t proc proc /proc 2>/dev/null || true\n\
[ -e /dev/fd ] || ln -s /proc/self/fd /dev/fd 2>/dev/null || true\n\
grep -q ' /sys ' /proc/mounts 2>/dev/null || mount -t sysfs sysfs /sys 2>/dev/null || true\n\
grep -q ' /dev/pts ' /proc/mounts 2>/dev/null || mount -t devpts devpts /dev/pts 2>/dev/null || true\n\
grep -q ' /run ' /proc/mounts 2>/dev/null || mount -t tmpfs tmpfs /run 2>/dev/null || true\n\
hostname {q_hostname} 2>/dev/null || true\n"
    );
    if host_epoch >= 1_700_000_000 {
        s.push_str(&format!(
            "date -u -s \"@{host_epoch}\" >/dev/null 2>&1 || date -u -s \"{utc_str}\" >/dev/null 2>&1 || true\n"
        ));
    }
    s.push_str(&format!(
        "_SZ=\"$(stty size 2>/dev/null || true)\"\n\
if [ -z \"$_SZ\" ] || [ \"$_SZ\" = \"0 0\" ]; then\n\
  stty cols {safe_cols} rows {safe_rows} 2>/dev/null || true\n\
fi\n\
[ -d /root ] && cd /root || true\n\
if [ -n \"${{BASH_VERSION:-}}\" ]; then\n\
  PS1='\\[\\e[1;32m\\]root@{hostname}\\[\\e[0m\\]:\\[\\e[1;34m\\]\\w\\[\\e[0m\\]# '\n\
fi\n\
ip link set lo up 2>/dev/null || ifconfig lo up 2>/dev/null || true\n"
    ));

    if profile.init_mode == "openrc" {
        s.push_str(&generate_openrc_body(
            profile,
            net_enabled,
            shared_storage_active,
            hostname,
            &q_hostname,
            safe_cols,
            safe_rows,
            host_epoch,
            &utc_str,
        ));
        return s;
    }

    if profile.init_mode != "systemd_fast" {
        s.push_str(&generate_fast_shell_body(
            profile,
            net_enabled,
            shared_storage_active,
            hostname,
        ));
        return s;
    }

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
    let dns_networkd = if dns_list.is_empty() {
        "DNS=1.1.1.1\nDNS=8.8.8.8\n".to_string()
    } else {
        dns_list.iter().map(|d| format!("DNS={d}\n")).collect()
    };

    append_resize2fs_block(&mut s, None);
    s.push_str(
        "_SD_BIN=\"\"\n\
if [ -x /lib/systemd/systemd ]; then\n\
  _SD_BIN=/lib/systemd/systemd\n\
elif [ -x /usr/lib/systemd/systemd ]; then\n\
  _SD_BIN=/usr/lib/systemd/systemd\n\
fi\n",
    );
    if net_enabled {
        s.push_str("if [ -z \"$_SD_BIN\" ] && [ -w /etc ] && command -v apt-get >/dev/null 2>&1; then\n");
        s.push_str(
            "  printf '\\033[1;36m[Cinux]\\033[0m Paket systemd belum terpasang di image ini — memasang systemd, systemd-sysv & dbus otomatis via apt (sekali saat boot pertama)...\\n'\n",
        );
        append_network_block(&mut s, profile, true, None);
        s.push_str(
            "  _CINUX_POLICY_RC=0\n\
  if [ ! -e /usr/sbin/policy-rc.d ]; then\n\
    mkdir -p /usr/sbin 2>/dev/null || true\n\
    printf '#!/bin/sh\\nexit 101\\n' > /usr/sbin/policy-rc.d 2>/dev/null || true\n\
    chmod 755 /usr/sbin/policy-rc.d 2>/dev/null || true\n\
    _CINUX_POLICY_RC=1\n\
  fi\n\
  DEBIAN_FRONTEND=noninteractive apt-get update </dev/null || true\n\
  DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends -o Dpkg::Options::=--force-confdef -o Dpkg::Options::=--force-confold systemd systemd-sysv dbus </dev/null || true\n\
  if [ \"$_CINUX_POLICY_RC\" -eq 1 ]; then\n\
    rm -f /usr/sbin/policy-rc.d 2>/dev/null || true\n\
  fi\n\
  sync 2>/dev/null || true\n\
  if [ -x /lib/systemd/systemd ]; then\n\
    _SD_BIN=/lib/systemd/systemd\n\
  elif [ -x /usr/lib/systemd/systemd ]; then\n\
    _SD_BIN=/usr/lib/systemd/systemd\n\
  fi\n\
fi\n",
        );
    } else {
        s.push_str(
            "if [ -z \"$_SD_BIN\" ] && [ -w /etc ] && command -v apt-get >/dev/null 2>&1; then\n\
  printf '\\033[1;33m[Cinux]\\033[0m Paket systemd belum terpasang & Net sedang MATI — aktifkan Net lalu restart VM untuk auto-install systemd, atau jalankan manual: apt-get update && apt-get install -y systemd systemd-sysv dbus\\n'\n\
fi\n",
        );
    }
    s.push_str("if [ -n \"$_SD_BIN\" ] && [ -w /etc ]; then\n");
    s.push_str(&format!(
        "  printf '%s\\n' {q_hostname} > /etc/hostname 2>/dev/null || true\n\
  if [ ! -s /etc/machine-id ] && command -v systemd-machine-id-setup >/dev/null 2>&1; then\n\
    systemd-machine-id-setup >/dev/null 2>&1 || true\n\
  fi\n\
  mkdir -p /etc/systemd/system.conf.d /etc/systemd/journald.conf.d /etc/systemd/network /etc/systemd/system/multi-user.target.wants /etc/systemd/system-generators /etc/udev/rules.d /etc/profile.d /usr/local/sbin 2>/dev/null || true\n\
  ln -sfn /dev/null /etc/systemd/system-generators/systemd-gpt-auto-generator 2>/dev/null || true\n\
  cat <<'CINUX_UDEV_EOF' > /etc/udev/rules.d/60-cinux-ubd.rules\n\
KERNEL==\"ubd*\", ENV{{DEVTYPE}}==\"disk|partition\", IMPORT{{builtin}}=\"blkid\"\n\
KERNEL==\"ubd*\", ENV{{ID_FS_UUID_ENC}}==\"?*\", SYMLINK+=\"disk/by-uuid/$env{{ID_FS_UUID_ENC}}\"\n\
KERNEL==\"ubd*\", ENV{{ID_PART_ENTRY_UUID}}==\"?*\", SYMLINK+=\"disk/by-partuuid/$env{{ID_PART_ENTRY_UUID}}\"\n\
KERNEL==\"ubd*\", ENV{{ID_FS_LABEL_ENC}}==\"?*\", SYMLINK+=\"disk/by-label/$env{{ID_FS_LABEL_ENC}}\"\n\
CINUX_UDEV_EOF\n\
  cat <<'CINUX_SD_SYS_EOF' > /etc/systemd/system.conf.d/cinux.conf\n\
[Manager]\n\
DefaultTimeoutStartSec=10s\n\
DefaultTimeoutStopSec=5s\n\
DefaultDeviceTimeoutSec=10s\n\
CINUX_SD_SYS_EOF\n\
  cat <<'CINUX_SD_JRN_EOF' > /etc/systemd/journald.conf.d/cinux.conf\n\
[Journal]\n\
Storage=volatile\n\
RuntimeMaxUse=8M\n\
Compress=no\n\
CINUX_SD_JRN_EOF\n"
    ));
    append_fstab_sanitizer(&mut s);
    s.push_str("  rm -f /root/.not_logged_in_yet /etc/profile.d/cinux.sh 2>/dev/null || true\n");
    if host_epoch >= 1_700_000_000 {
        s.push_str(&format!(
            "  [ -f /etc/fake-hwclock.data ] && printf '%s\\n' '{utc_str}' > /etc/fake-hwclock.data 2>/dev/null || true\n"
        ));
    }

    if net_enabled {
        s.push_str(&format!(
            "  cat <<'CINUX_SD_NET_EOF' > /etc/systemd/network/10-cinux-vec0.network\n\
[Match]\n\
Name=vec0\n\
\n\
[Network]\n\
Address={guest_ip}/24\n\
Gateway={gw_ip}\n\
{dns_networkd}ConfigureWithoutCarrier=yes\n\
CINUX_SD_NET_EOF\n"
        ));
    } else {
        s.push_str("  rm -f /etc/systemd/network/10-cinux-vec0.network 2>/dev/null || true\n");
    }

    append_profile_and_console_scripts(
        &mut s,
        profile,
        shared_storage_active,
        hostname,
        safe_cols,
        safe_rows,
    );
    append_cinux_setup_script(
        &mut s,
        profile,
        net_enabled,
        shared_storage_active,
        host_epoch,
        &utc_str,
        "Mode Systemd Fast aktif (PID 1: systemd) — cek layanan: systemctl status",
    );
    s.push_str(
        r#"  cat <<'CINUX_EMERG_SH_EOF' > /usr/local/sbin/cinux-emergency.sh
#!/bin/sh
stty isig icanon echo 2>/dev/null || true
[ -x /usr/local/sbin/cinux-setup.sh ] && /usr/local/sbin/cinux-setup.sh >/dev/null 2>&1 || true
printf '\n\033[1;33m[Cinux]\033[0m systemd masuk emergency mode — cek unit gagal: systemctl --failed\n'
if [ -x /bin/bash ]; then
  exec /bin/bash -i
fi
exec /bin/sh -i
CINUX_EMERG_SH_EOF
  chmod 755 /usr/local/sbin/cinux-emergency.sh 2>/dev/null || true
  cat <<'CINUX_SVC_SETUP_EOF' > /etc/systemd/system/cinux-setup.service
[Unit]
Description=Cinux Network, Storage and Clipboard Setup
After=local-fs.target systemd-tmpfiles-setup.service
Before=cinux-console.service network-online.target

[Service]
Type=oneshot
RemainAfterExit=yes
ExecStart=/usr/local/sbin/cinux-setup.sh

[Install]
WantedBy=multi-user.target
CINUX_SVC_SETUP_EOF
  cat <<'CINUX_SVC_CON_EOF' > /etc/systemd/system/cinux-console.service
[Unit]
Description=Cinux Interactive Root Console on tty0
After=cinux-setup.service
Wants=cinux-setup.service

[Service]
Type=simple
WorkingDirectory=/root
StandardInput=tty-force
StandardOutput=tty
StandardError=tty
TTYPath=/dev/tty0
TTYReset=no
TTYVHangup=no
TTYVTDisallocate=no
KillMode=process
IgnoreSIGPIPE=no
SendSIGHUP=yes
Restart=always
RestartSec=1
Environment=HOME=/root
Environment=TERM=xterm-256color
Environment=COLORTERM=truecolor
Environment=LANG=C.UTF-8
Environment=PATH=/run/cinux-bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
ExecStart=/usr/local/sbin/cinux-console.sh

[Install]
WantedBy=multi-user.target
CINUX_SVC_CON_EOF
  cat <<'CINUX_SVC_EMERG_EOF' > /etc/systemd/system/emergency.service
[Unit]
Description=Cinux Emergency Root Shell (no sulogin lock)
DefaultDependencies=no
Conflicts=shutdown.target
Before=shutdown.target

[Service]
Type=simple
WorkingDirectory=/root
StandardInput=tty-force
StandardOutput=tty
StandardError=tty
TTYPath=/dev/tty0
TTYReset=no
TTYVHangup=no
TTYVTDisallocate=no
Environment=HOME=/root
Environment=TERM=xterm-256color
Environment=COLORTERM=truecolor
Environment=LANG=C.UTF-8
Environment=PATH=/run/cinux-bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
ExecStart=/usr/local/sbin/cinux-emergency.sh
CINUX_SVC_EMERG_EOF
  ln -sfn /etc/systemd/system/cinux-setup.service /etc/systemd/system/multi-user.target.wants/cinux-setup.service 2>/dev/null || true
  ln -sfn /etc/systemd/system/cinux-console.service /etc/systemd/system/multi-user.target.wants/cinux-console.service 2>/dev/null || true
  if [ -L /etc/systemd/system/systemd-timesyncd.service ] && [ "$(readlink /etc/systemd/system/systemd-timesyncd.service 2>/dev/null || true)" = "/dev/null" ]; then
    rm -f /etc/systemd/system/systemd-timesyncd.service 2>/dev/null || true
  fi
  for _u in systemd-networkd-wait-online.service NetworkManager-wait-online.service systemd-udev-settle.service fake-hwclock.service serial-getty@ttyS0.service serial-getty@ttyAMA0.service serial-getty@hvc0.service getty@tty1.service console-getty.service apt-daily.timer apt-daily-upgrade.timer e2scrub_all.timer fstrim.timer dpkg-db-backup.timer man-db.timer systemd-fsck-root.service systemd-fsck@.service systemd-remount-fs.service boot-efi.mount efi.mount boot.mount getty@tty0.service armbian-zram-config.service armbian-ramlog.service armbian-hardware-optimize.service armbian-hardware-monitor.service armbian-led-state.service armbian-firstrun.service armbian-firstrun-config.service cloud-init-local.service cloud-init.service cloud-config.service cloud-final.service ModemManager.service bluetooth.service wpa_supplicant.service udisks2.service upower.service fwupd.service; do
    ln -sfn /dev/null "/etc/systemd/system/$_u" 2>/dev/null || true
  done
  rm -f /tmp/.tb 2>/dev/null || true
  printf '\033[1;36m[Cinux]\033[0m Memulai systemd (mode Systemd Fast)...\n'
  exec "$_SD_BIN" --unit=multi-user.target
fi
if [ -w /etc ] && command -v apt-get >/dev/null 2>&1; then
  printf '\033[1;33m[Cinux]\033[0m systemd tidak ditemukan (bila auto-install gagal, jalankan manual: apt-get update && apt-get install -y systemd systemd-sysv dbus) — lanjut dengan Fast Shell.\n'
else
  printf '\033[1;33m[Cinux]\033[0m systemd tidak ditemukan atau disk read-only — lanjut dengan Fast Shell.\n'
fi
"#,
    );
    s.push_str(&generate_fast_shell_body(
        profile,
        net_enabled,
        shared_storage_active,
        hostname,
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
        let safe_id = sanitize_vm_dir_name(&profile.id);
        let uml_home = data_path.join("uml_home").join(&safe_id);
        let uml_tmp = data_path.join("uml_tmp").join(&safe_id);
        let uml_boot = data_path.join("uml_boot").join(&safe_id);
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

        cleanup_stale_uml_tmp(&uml_tmp);

        if !profile.disk_readonly && !profile.disk_path.trim().is_empty() {
            let _ = crate::disk::expand_root_partition_if_needed(Path::new(profile.disk_path.trim()));
        }

        let (program, args, envs) = build_uml_invocation(
            profile,
            &self.native_lib_dir,
            &self.data_dir,
            effective_shared_dir,
        )?;
        let net_enabled = profile.net_enabled;
        let net_mode = if net_enabled { "rust-nat" } else { "offline" };
        let boot_script = generate_uml_boot_script(
            profile,
            net_enabled,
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
        if net_enabled {
            let bind_label = if profile.lan_expose {
                "0.0.0.0 LAN"
            } else {
                "127.0.0.1"
            };
            let fwd_label = normalize_port_forwards(&profile.port_forwards)
                .ok()
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "none".into());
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
            let dns_label = if profile.dns_servers.trim().is_empty() {
                "1.1.1.1, 8.8.8.8"
            } else {
                profile.dns_servers.trim()
            };
            let _ = tx_out.send(
                format!(
                    "\x1b[1;36m[Net]\x1b[0m Port forward ({bind_label}): {fwd_label}\r\n\x1b[1;36m[Net]\x1b[0m Guest iface: vec0 (IP {guest_ip}/24, GW {gw_ip}, DNS {dns_label}, Full-Cone NAT)\r\n"
                )
                .into_bytes(),
            );
        }
        if let Ok(mut sz) = self.latest_size.lock() {
            *sz = (cols, rows);
        }
        let net_pair = if net_enabled {
            Some(create_uml_net_socketpair()?)
        } else {
            None
        };
        let inherit_fd = net_pair
            .as_ref()
            .map(|(_, guest_fd)| (guest_fd.as_raw_fd(), 3));

        let proc = if needs_shell_bootstrap(profile) {
            let (tx_pty, rx_pty) = std::sync::mpsc::channel::<Vec<u8>>();
            // Keep acquire_ctty=false so libuml_kernel.so's winch_thread can acquire TIOCSCTTY for SIGWINCH.
            let proc = PtyProcess::spawn_with_options(
                &program,
                &args,
                &envs,
                cols,
                rows,
                tx_pty,
                false,
                inherit_fd,
            )?;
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
            PtyProcess::spawn_with_options(
                &program,
                &args,
                &envs,
                cols,
                rows,
                tx_out,
                false,
                inherit_fd,
            )?
        };
        if let Some((host_fd, guest_fd)) = net_pair {
            drop(guest_fd);
            let net_cfg = UmlNetConfig::from_profile(profile);
            match UmlNetBridge::start(host_fd, net_cfg) {
                Ok(bridge) => {
                    self.net_bridge = Some(bridge);
                }
                Err(e) => {
                    let mut p = proc;
                    p.stop();
                    return Err(BackendError::Io(e));
                }
            }
        }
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
                    if let Some(mut bridge) = self.net_bridge.take() {
                        bridge.stop();
                    }
                    return;
                }
                std::thread::sleep(Duration::from_millis(40));
            }
            p.stop();
        }
        if let Some(mut bridge) = self.net_bridge.take() {
            bridge.stop();
        }
    }

    fn state(&self) -> VmState {
        self.proc
            .as_ref()
            .map(|p| p.state())
            .unwrap_or(VmState::Stopped)
    }

    fn notify_network_changed(&mut self) {
        if let Some(bridge) = &self.net_bridge {
            bridge.notify_network_changed();
        }
    }

    fn update_port_forwards(&mut self, targets: Vec<ForwardTarget>, lan_expose: bool) {
        if let Some(bridge) = &self.net_bridge {
            bridge.update_port_forwards(targets, lan_expose);
        }
    }
}
