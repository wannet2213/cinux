use super::{BackendError, PtyProcess, VmBackend, VmState};
use crate::config::{BackendKind, VmProfile};
use crate::probe::DeviceProbe;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

pub struct AndroidShellContext {
    pub data_dir: PathBuf,
    pub native_lib_dir: String,
    pub probe: DeviceProbe,
    pub vms: Arc<Mutex<Vec<VmProfile>>>,
    pub shared_storage_dir: Arc<Mutex<Option<PathBuf>>>,
}

pub struct AndroidShellBackend {
    ctx: AndroidShellContext,
    proc: Option<PtyProcess>,
    tx_out: Option<Sender<Vec<u8>>>,
    cols: usize,
    rows: usize,
}

fn update_symlink(link: &Path, target: &Path) {
    #[cfg(unix)]
    {
        if let Ok(meta) = std::fs::symlink_metadata(link) {
            if meta.file_type().is_symlink() {
                let _ = std::fs::remove_file(link);
            } else {
                // Never overwrite a real user file or directory inside $HOME.
                return;
            }
        }
        let _ = std::os::unix::fs::symlink(target, link);
    }
}

pub fn refresh_home_storage_symlink(data_dir: &Path, shared_storage_dir: Option<&Path>) {
    let home = data_dir.join("home");
    let _ = std::fs::create_dir_all(&home);
    let link = home.join("cinux");
    if let Some(dir) = shared_storage_dir.filter(|p| !p.as_os_str().is_empty()) {
        update_symlink(&link, dir);
    }
}

fn build_info_text(ctx: &AndroidShellContext, home: &Path, shared_dir: Option<&Path>) -> String {
    let p = &ctx.probe;
    let shared_label = shared_dir
        .map(|d| d.to_string_lossy().into_owned())
        .unwrap_or_else(|| "(belum diizinkan)".into());

    let mut out = format!(
        "Cinux Android Terminal\n\
         Device Model : {}\n\
         Arch / ABI   : {}\n\
         CPU Cores    : {}\n\
         Total RAM    : {} MiB\n\
         Android SDK  : {}\n\
         Host Kernel  : {}\n\
         Backend Rec. : {}\n\
         HOME         : {}\n\
         Shared Dir   : {}\n",
        p.device_model,
        p.arch,
        p.cpu_cores,
        p.total_ram_mb,
        p.android_sdk,
        p.host_kernel,
        p.recommended_backend.display_name(),
        home.display(),
        shared_label,
    );

    if let Ok(guard) = ctx.vms.lock() {
        out.push_str("\nVM Tersimpan:\n");
        if guard.is_empty() {
            out.push_str("  (belum ada VM — buat lewat tab VM -> + Baru)\n");
        } else {
            for vm in guard.iter() {
                out.push_str(&format!(
                    "  - {} ({}) [{} | {} MiB | {} vCPU]\n",
                    vm.name,
                    vm.id,
                    vm.backend.as_str(),
                    vm.memory_mb,
                    vm.vcpus
                ));
            }
        }
    }
    out
}

fn build_cinuxrc_script() -> &'static str {
    r#"# Cinux Android Terminal rc (POSIX sh + Android mksh compatible)
export HISTSIZE=2000

_CINUX_HOME_REAL="$(cd "$HOME" 2>/dev/null && pwd -P 2>/dev/null || printf '%s' "$HOME")"

_cinux_pwd() {
  case "$PWD" in
    "$HOME") printf '~' ;;
    "$HOME"/*) printf '~/%s' "${PWD#"$HOME"/}" ;;
    "$_CINUX_HOME_REAL") printf '~' ;;
    "$_CINUX_HOME_REAL"/*) printf '~/%s' "${PWD#"$_CINUX_HOME_REAL"/}" ;;
    *) printf '%s' "$PWD" ;;
  esac
}

if [ -n "${KSH_VERSION:-}" ]; then
  set -o emacs 2>/dev/null || true
  set -o utf8-mode 2>/dev/null || true
  bind '^I=complete' 2>/dev/null || true
  bind '^[[3~=delete-char-forward' 2>/dev/null || true
  bind '^[[H=beginning-of-line' 2>/dev/null || true
  bind '^[[1~=beginning-of-line' 2>/dev/null || true
  bind '^[[7~=beginning-of-line' 2>/dev/null || true
  bind '^[[F=end-of-line' 2>/dev/null || true
  bind '^[[4~=end-of-line' 2>/dev/null || true
  bind '^[[8~=end-of-line' 2>/dev/null || true
  PS1="$(printf '\001\r\033[1;32m\rcinux\r\033[0m\r:\r\033[1;34m\r')"'$(_cinux_pwd)'"$(printf '\r\033[0m\r$ ')"
else
  PS1='cinux:$PWD$ '
fi

if ls --color=auto / >/dev/null 2>&1; then
  alias ls='ls --color=auto'
fi
alias ll='ls -la'
alias la='ls -A'
alias l='ls -CF'
alias cls='clear'
alias ..='cd ..'
alias ...='cd ../..'

cinux_clip() {
  _cc_mode=""
  case "${1:-}" in
    set|-i|--in) _cc_mode="set"; shift ;;
    get|-o|--out) _cc_mode="get"; shift ;;
    -h|--help|"")
      printf 'Penggunaan:\n  cinux-clip set [teks]    (atau stdin -> pbcopy / termux-clipboard-set)\n  cinux-clip get           (pbpaste / termux-clipboard-get)\n' >&2
      return 0
      ;;
    *) _cc_mode="set" ;;
  esac

  _cc_tty=""
  if ( : </dev/tty >/dev/tty ) 2>/dev/null; then
    _cc_tty="/dev/tty"
  fi

  if [ "$_cc_mode" = "set" ]; then
    if [ -n "$_cc_tty" ]; then
      {
        printf '\033]52;c;'
        if [ "$#" -gt 0 ]; then
          printf '%s' "$*" | base64 | tr -d '\r\n'
        else
          base64 | tr -d '\r\n'
        fi
        printf '\007'
      } >"$_cc_tty"
    else
      printf '\033]52;c;'
      if [ "$#" -gt 0 ]; then
        printf '%s' "$*" | base64 | tr -d '\r\n'
      else
        base64 | tr -d '\r\n'
      fi
      printf '\007'
    fi
    return 0
  fi

  if [ -z "$_cc_tty" ]; then
    printf 'cinux-clip: TTY tidak tersedia untuk membaca clipboard.\n' >&2
    return 1
  fi

  _cc_old="$(stty -g <"$_cc_tty" 2>/dev/null || true)"
  stty -echo -icanon -icrnl -ixon min 0 time 15 <"$_cc_tty" 2>/dev/null || stty -echo -icanon <"$_cc_tty" 2>/dev/null || true
  printf '\033]52;c;?\007' >"$_cc_tty"

  _cc_bel="$(printf '\007')"
  _cc_resp=""
  _cc_i=0
  while [ "$_cc_i" -lt 8 ]; do
    _cc_chunk="$(dd bs=4096 count=1 <"$_cc_tty" 2>/dev/null || true)"
    if [ -n "$_cc_chunk" ]; then
      _cc_resp="${_cc_resp}${_cc_chunk}"
      case "$_cc_resp" in
        *"$_cc_bel"*) break ;;
      esac
    fi
    _cc_i=$((_cc_i + 1))
  done
  _cc_resp="${_cc_resp%%"$_cc_bel"*}"

  if [ -n "$_cc_old" ]; then
    stty "$_cc_old" <"$_cc_tty" 2>/dev/null || true
  fi

  case "$_cc_resp" in
    *"]52;"*)
      _cc_b64="${_cc_resp##*;}"
      if [ -n "$_cc_b64" ]; then
        printf '%s\n' "$_cc_b64" | base64 -d
      fi
      return 0
      ;;
    *)
      printf 'cinux-clip: tidak ada respons clipboard OSC 52.\n' >&2
      return 1
      ;;
  esac
}

clip() { cinux_clip "$@"; }
pbcopy() { cinux_clip set "$@"; }
pbpaste() { cinux_clip get "$@"; }
alias cinux-clip='cinux_clip'
alias termux-clipboard-set='cinux_clip set'
alias termux-clipboard-get='cinux_clip get'

cinux_info() {
  [ -f "$HOME/.cinux-info.txt" ] && cat "$HOME/.cinux-info.txt"
  printf '\nuname        : %s\n' "$(uname -a 2>/dev/null || true)"
}
alias cinux-info='cinux_info'
alias termux-info='cinux_info'

cinux_help() {
  printf 'Cinux Android Terminal (shell lokal Android)\n'
  printf '  ~/cinux       Shortcut ke /sdcard/cinux (jika izin diberikan)\n'
  printf '  ~/vms         Direktori disk image VM tersimpan\n'
  printf '  ~/storage     Shortcut ke /sdcard (Android)\n'
  printf '  ~/downloads   Shortcut ke /sdcard/Download (Android)\n'
  printf '  cinux-info    Info perangkat, backend, dan daftar VM\n'
  printf '  pbcopy/get    Clipboard Android (cinux-clip set|get, termux-clipboard-set|get)\n'
  printf '  exit          Keluar shell (tekan Enter untuk mulai ulang)\n'
  printf 'Ketuk tombol Boot di header atau buka tab VM untuk menjalankan Linux penuh.\n'
}
alias cinux-help='cinux_help'

[ -r "$HOME/.profile" ] && . "$HOME/.profile"
"#
}

fn prepare_android_home(ctx: &AndroidShellContext) -> std::io::Result<PathBuf> {
    let home = ctx.data_dir.join("home");
    let tmp = ctx.data_dir.join("tmp");
    let usr_bin = ctx.data_dir.join("usr").join("bin");
    let usr_tmp = ctx.data_dir.join("usr").join("tmp");
    let disks = ctx.data_dir.join("disks");

    std::fs::create_dir_all(&home)?;
    std::fs::create_dir_all(&tmp)?;
    std::fs::create_dir_all(&usr_bin)?;
    std::fs::create_dir_all(&usr_tmp)?;

    let shared_dir = ctx.shared_storage_dir.lock().ok().and_then(|g| g.clone());
    if let Some(ref dir) = shared_dir {
        if !dir.as_os_str().is_empty() {
            update_symlink(&home.join("cinux"), dir);
        }
    }
    if disks.exists() {
        update_symlink(&home.join("vms"), &disks);
    }

    #[cfg(target_os = "android")]
    {
        let sdcard = Path::new("/sdcard");
        if sdcard.exists() {
            update_symlink(&home.join("storage"), sdcard);
        }
        let downloads = Path::new("/sdcard/Download");
        if downloads.exists() {
            update_symlink(&home.join("downloads"), downloads);
        }
    }

    let info_text = build_info_text(ctx, &home, shared_dir.as_deref());
    let _ = std::fs::write(home.join(".cinux-info.txt"), info_text);
    std::fs::write(home.join(".cinuxrc"), build_cinuxrc_script())?;

    Ok(home)
}

fn pick_shell_binary() -> &'static str {
    #[cfg(target_os = "android")]
    {
        if Path::new("/system/bin/sh").exists() {
            "/system/bin/sh"
        } else {
            "/bin/sh"
        }
    }
    #[cfg(not(target_os = "android"))]
    {
        "/bin/sh"
    }
}

impl AndroidShellBackend {
    pub fn new(ctx: AndroidShellContext) -> Self {
        Self {
            ctx,
            proc: None,
            tx_out: None,
            cols: 60,
            rows: 24,
        }
    }

    fn spawn_shell(
        &mut self,
        tx_out: Sender<Vec<u8>>,
        cols: usize,
        rows: usize,
        emit_banner: bool,
    ) -> Result<(), BackendError> {
        let home = prepare_android_home(&self.ctx)?;
        let home_canon = std::fs::canonicalize(&home).unwrap_or_else(|_| home.clone());
        let tmp = self.ctx.data_dir.join("tmp");
        let prefix = self.ctx.data_dir.join("usr");
        let usr_bin = prefix.join("bin");
        let rc_file = home_canon.join(".cinuxrc");
        let hist_file = home_canon.join(".sh_history");
        let shell = pick_shell_binary();
        let shared_dir = self
            .ctx
            .shared_storage_dir
            .lock()
            .ok()
            .and_then(|g| g.clone());

        if emit_banner {
            let banner = "\x1b[2J\x1b[H\x1b[1;32mCinux Android Terminal\x1b[0m\r\n\x1b[90mShell lokal · ketik 'cinux-help'\x1b[0m\r\n\x1b[90mKetuk Boot / tab VM untuk Linux penuh\x1b[0m\r\n\r\n";
            let _ = tx_out.send(banner.as_bytes().to_vec());
        }

        #[cfg(target_os = "android")]
        let path_val = {
            let mut parts = vec![
                usr_bin.to_string_lossy().into_owned(),
                "/product/bin".to_string(),
                "/apex/com.android.runtime/bin".to_string(),
                "/apex/com.android.art/bin".to_string(),
                "/apex/com.android.virt/bin".to_string(),
                "/system_ext/bin".to_string(),
                "/system/bin".to_string(),
                "/system/xbin".to_string(),
                "/odm/bin".to_string(),
                "/vendor/bin".to_string(),
                "/vendor/xbin".to_string(),
            ];
            if !self.ctx.native_lib_dir.trim().is_empty() {
                parts.push(self.ctx.native_lib_dir.clone());
            }
            parts.join(":")
        };
        #[cfg(not(target_os = "android"))]
        let path_val = {
            let host_path = std::env::var("PATH")
                .unwrap_or_else(|_| "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin".into());
            format!("{}:{host_path}", usr_bin.to_string_lossy())
        };

        let mut envs = vec![
            ("HOME".into(), home_canon.to_string_lossy().into_owned()),
            ("PWD".into(), home_canon.to_string_lossy().into_owned()),
            ("TMPDIR".into(), tmp.to_string_lossy().into_owned()),
            ("PREFIX".into(), prefix.to_string_lossy().into_owned()),
            ("SHELL".into(), shell.to_string()),
            ("ENV".into(), rc_file.to_string_lossy().into_owned()),
            ("HISTFILE".into(), hist_file.to_string_lossy().into_owned()),
            ("HISTSIZE".into(), "2000".into()),
            ("TERM".into(), "xterm-256color".into()),
            ("COLORTERM".into(), "truecolor".into()),
            ("LANG".into(), "C.UTF-8".into()),
            ("PATH".into(), path_val),
            (
                "CINUX_DATA".into(),
                self.ctx.data_dir.to_string_lossy().into_owned(),
            ),
        ];
        if let Some(ref sd) = shared_dir {
            envs.push(("CINUX_STORAGE".into(), sd.to_string_lossy().into_owned()));
        }
        #[cfg(target_os = "android")]
        {
            envs.push(("ANDROID_ROOT".into(), "/system".into()));
            envs.push(("ANDROID_DATA".into(), "/data".into()));
        }

        let args = vec!["-i".to_string()];
        let proc = PtyProcess::spawn_full(
            shell,
            &args,
            &envs,
            cols,
            rows,
            tx_out.clone(),
            true,
            None,
            Some(&home_canon),
            true,
        )?;
        self.tx_out = Some(tx_out);
        self.cols = cols;
        self.rows = rows;
        self.proc = Some(proc);
        Ok(())
    }
}

impl VmBackend for AndroidShellBackend {
    fn kind(&self) -> BackendKind {
        BackendKind::DiagnosticShell
    }

    fn start(
        &mut self,
        _profile: &VmProfile,
        tx_out: Sender<Vec<u8>>,
        cols: usize,
        rows: usize,
    ) -> Result<(), BackendError> {
        self.stop();
        self.spawn_shell(tx_out, cols, rows, true)
    }

    fn write_input(&mut self, bytes: &[u8]) -> Result<(), BackendError> {
        let exited = match self.proc.as_mut() {
            Some(p) => p.try_wait() || p.state() == VmState::Stopped,
            None => true,
        };
        if exited {
            if bytes.contains(&b'\r') || bytes.contains(&b'\n') {
                if let Some(tx) = self.tx_out.clone() {
                    let _ = tx.send(b"\r\n".to_vec());
                    self.proc = None;
                    let _ = self.spawn_shell(tx, self.cols, self.rows, false);
                }
            }
            return Ok(());
        }
        if let Some(p) = &mut self.proc {
            p.write(bytes)?;
        }
        Ok(())
    }

    fn resize(&mut self, cols: usize, rows: usize) {
        self.cols = cols;
        self.rows = rows;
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
