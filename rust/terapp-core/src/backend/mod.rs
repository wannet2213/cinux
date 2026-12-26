pub mod android_shell;
pub mod avf;
pub mod kvm;
pub mod local_diag;
pub mod mosh;
pub mod qemu;
pub mod sftp;
pub mod ssh;
pub mod telnet;
pub mod uml;
pub mod uml_net;

use crate::config::{BackendKind, VmProfile};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::ffi::CString;
use std::os::unix::fs::MetadataExt;
use std::os::unix::io::{FromRawFd, OwnedFd};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use thiserror::Error;

const UML_PROC_NAMES: &[&str] = &[
    "libuml_kernel.so",
    "libuml_kernel.s",
    "libuml_umnet.so",
    "libuml_passt.so",
    "libuml_stub.so",
    "passt",
];

pub fn parse_proc_stat_ppid_pgrp(stat: &str) -> Option<(i32, i32)> {
    let close_paren = stat.rfind(')')?;
    let mut fields = stat.get(close_paren + 1..)?.split_whitespace();
    let _state = fields.next()?;
    let ppid = fields.next()?.parse::<i32>().ok()?;
    let pgrp = fields.next()?.parse::<i32>().ok()?;
    Some((ppid, pgrp))
}

fn pid_exists(pid: libc::pid_t) -> bool {
    let stat_path = format!("/proc/{pid}/stat");
    let Ok(stat) = std::fs::read_to_string(stat_path) else {
        return false;
    };
    let Some(close_paren) = stat.rfind(')') else {
        return false;
    };
    let state = stat
        .get(close_paren + 1..)
        .and_then(|rest| rest.split_whitespace().next());
    state != Some("Z")
}

fn collect_descendant_pids(root_pid: libc::pid_t) -> Vec<libc::pid_t> {
    let self_pid = std::process::id() as libc::pid_t;
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    let mut procs: Vec<(libc::pid_t, libc::pid_t, libc::pid_t)> = Vec::new();
    for entry in entries.flatten() {
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|s| s.parse::<libc::pid_t>().ok())
        else {
            continue;
        };
        if pid == root_pid || pid == self_pid {
            continue;
        }
        let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else {
            continue;
        };
        if let Some((ppid, pgrp)) = parse_proc_stat_ppid_pgrp(&stat) {
            procs.push((pid, ppid, pgrp));
        }
    }

    let mut ordered = Vec::new();
    let mut queue = VecDeque::new();
    queue.push_back(root_pid);

    // Seed with any process sharing root_pid's process group or directly parented by root_pid.
    while let Some(parent) = queue.pop_front() {
        for &(pid, ppid, pgrp) in &procs {
            if (ppid == parent || pgrp == root_pid) && !ordered.contains(&pid) {
                ordered.push(pid);
                queue.push_back(pid);
            }
        }
    }
    ordered.reverse();
    ordered
}

pub fn terminate_pids(pids: &[libc::pid_t], graceful_ms: u64) {
    if pids.is_empty() {
        return;
    }
    for &pid in pids {
        unsafe {
            libc::kill(pid, libc::SIGTERM);
        }
    }
    let step_ms = 25u64;
    let steps = graceful_ms.div_ceil(step_ms);
    for _ in 0..steps {
        if !pids.iter().any(|&p| pid_exists(p)) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(step_ms));
    }
    for &pid in pids {
        if pid_exists(pid) {
            unsafe {
                libc::kill(pid, libc::SIGKILL);
            }
        }
    }
    for _ in 0..12 {
        if !pids.iter().any(|&p| pid_exists(p)) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
}

fn is_uml_process(pid: libc::pid_t) -> bool {
    if let Ok(exe) = std::fs::read_link(format!("/proc/{pid}/exe")) {
        if let Some(name) = exe.file_name().and_then(|n| n.to_str()) {
            if UML_PROC_NAMES.contains(&name) {
                return true;
            }
        }
    }
    if let Ok(cmdline) = std::fs::read(format!("/proc/{pid}/cmdline")) {
        if let Some(argv0) = cmdline.split(|&b| b == 0).next() {
            if !argv0.is_empty() {
                let s = String::from_utf8_lossy(argv0);
                let base = s.rsplit('/').next().unwrap_or(s.as_ref());
                if UML_PROC_NAMES.contains(&base) {
                    return true;
                }
            }
        }
    }
    if let Ok(comm) = std::fs::read_to_string(format!("/proc/{pid}/comm")) {
        let name = comm.trim();
        if UML_PROC_NAMES.contains(&name) {
            return true;
        }
    }
    false
}

pub fn cleanup_orphan_uml_processes() {
    let self_pid = std::process::id() as libc::pid_t;
    let my_uid = unsafe { libc::getuid() };
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return;
    };
    let mut victims = Vec::new();
    for entry in entries.flatten() {
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|s| s.parse::<libc::pid_t>().ok())
        else {
            continue;
        };
        if pid == self_pid {
            continue;
        }
        let Ok(meta) = std::fs::metadata(entry.path()) else {
            continue;
        };
        if meta.uid() != my_uid {
            continue;
        }
        if is_uml_process(pid) {
            victims.push(pid);
        }
    }
    terminate_pids(&victims, 350);
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", content = "detail", rename_all = "snake_case")]
pub enum VmState {
    Stopped,
    Starting,
    Running,
    Stopping,
    Error(String),
}

#[derive(Debug, Error)]
pub enum BackendError {
    #[error("backend unavailable: {0}")]
    Unavailable(String),
    #[error("invalid VM configuration: {0}")]
    InvalidConfig(String),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("VMM error: {0}")]
    Vmm(#[from] terapp_vmm::VmmError),
}

pub trait VmBackend: Send {
    fn kind(&self) -> BackendKind;
    fn start(
        &mut self,
        profile: &VmProfile,
        tx_out: Sender<Vec<u8>>,
        cols: usize,
        rows: usize,
    ) -> Result<(), BackendError>;
    fn write_input(&mut self, bytes: &[u8]) -> Result<(), BackendError>;
    fn resize(&mut self, cols: usize, rows: usize);
    fn stop(&mut self);
    fn state(&self) -> VmState;
    fn avf_launch_spec_json(&self) -> Option<String> {
        None
    }
    fn push_avf_output(&mut self, _bytes: &[u8]) {}
    fn take_avf_input(&mut self) -> Vec<u8> {
        Vec::new()
    }
    fn notify_network_changed(&mut self) {}
    fn update_port_forwards(&mut self, _targets: Vec<uml_net::ForwardTarget>, _lan_expose: bool) {}
}

pub struct PtyWriter {
    fd: OwnedFd,
}

impl PtyWriter {
    pub fn write_all(&self, bytes: &[u8]) -> Result<(), BackendError> {
        use std::os::unix::io::AsRawFd;
        let fd = self.fd.as_raw_fd();
        let mut off = 0;
        while off < bytes.len() {
            let n = unsafe {
                libc::write(
                    fd,
                    bytes[off..].as_ptr().cast::<libc::c_void>(),
                    bytes.len() - off,
                )
            };
            if n < 0 {
                let err = std::io::Error::last_os_error();
                if err.raw_os_error() == Some(libc::EINTR) {
                    continue;
                }
                return Err(BackendError::Io(err));
            }
            off += n as usize;
        }
        Ok(())
    }

    pub fn resize(&self, cols: usize, rows: usize) {
        use std::os::unix::io::AsRawFd;
        let ws = libc::winsize {
            ws_row: rows.max(1) as u16,
            ws_col: cols.max(1) as u16,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        unsafe {
            libc::ioctl(self.fd.as_raw_fd(), libc::TIOCSWINSZ as _, &ws);
        }
    }
}

pub struct PtyProcess {
    master: OwnedFd,
    child_pid: libc::pid_t,
    state: Arc<Mutex<VmState>>,
    stopping: Arc<AtomicBool>,
}

impl PtyProcess {
    pub fn spawn(
        program: &str,
        args: &[String],
        envs: &[(String, String)],
        cols: usize,
        rows: usize,
        tx_out: Sender<Vec<u8>>,
    ) -> Result<Self, BackendError> {
        Self::spawn_full(program, args, envs, cols, rows, tx_out, true, None, None, false)
    }

    pub fn spawn_with_ctty(
        program: &str,
        args: &[String],
        envs: &[(String, String)],
        cols: usize,
        rows: usize,
        tx_out: Sender<Vec<u8>>,
        acquire_ctty: bool,
    ) -> Result<Self, BackendError> {
        Self::spawn_full(
            program,
            args,
            envs,
            cols,
            rows,
            tx_out,
            acquire_ctty,
            None,
            None,
            false,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn spawn_with_options(
        program: &str,
        args: &[String],
        envs: &[(String, String)],
        cols: usize,
        rows: usize,
        tx_out: Sender<Vec<u8>>,
        acquire_ctty: bool,
        inherit_fd: Option<(std::os::unix::io::RawFd, std::os::unix::io::RawFd)>,
    ) -> Result<Self, BackendError> {
        Self::spawn_full(
            program,
            args,
            envs,
            cols,
            rows,
            tx_out,
            acquire_ctty,
            inherit_fd,
            None,
            false,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn spawn_full(
        program: &str,
        args: &[String],
        envs: &[(String, String)],
        cols: usize,
        rows: usize,
        tx_out: Sender<Vec<u8>>,
        acquire_ctty: bool,
        inherit_fd: Option<(std::os::unix::io::RawFd, std::os::unix::io::RawFd)>,
        cwd: Option<&Path>,
        emit_exit_notice: bool,
    ) -> Result<Self, BackendError> {
        let master_raw =
            unsafe { libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY | libc::O_CLOEXEC) };
        if master_raw < 0 {
            return Err(BackendError::Io(std::io::Error::last_os_error()));
        }
        let master = unsafe { OwnedFd::from_raw_fd(master_raw) };

        if unsafe { libc::grantpt(master_raw) } != 0
            || unsafe { libc::unlockpt(master_raw) } != 0
        {
            return Err(BackendError::Io(std::io::Error::last_os_error()));
        }

        let mut name_buf = [0 as libc::c_char; 128];
        if unsafe { libc::ptsname_r(master_raw, name_buf.as_mut_ptr(), name_buf.len()) } != 0 {
            return Err(BackendError::Io(std::io::Error::last_os_error()));
        }

        let ws = libc::winsize {
            ws_row: rows.max(1) as u16,
            ws_col: cols.max(1) as u16,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        unsafe {
            libc::ioctl(master_raw, libc::TIOCSWINSZ as _, &ws);
        }

        let c_prog = CString::new(program)
            .map_err(|e| BackendError::InvalidConfig(format!("invalid program path: {e}")))?;
        let mut c_args = Vec::with_capacity(args.len() + 1);
        c_args.push(c_prog.clone());
        for a in args {
            c_args.push(
                CString::new(a.as_str())
                    .map_err(|e| BackendError::InvalidConfig(format!("invalid arg: {e}")))?,
            );
        }
        let mut arg_ptrs: Vec<*const libc::c_char> = c_args.iter().map(|s| s.as_ptr()).collect();
        arg_ptrs.push(std::ptr::null());

        let mut c_envs = Vec::with_capacity(envs.len());
        for (k, v) in envs {
            c_envs.push(
                CString::new(format!("{k}={v}"))
                    .map_err(|e| BackendError::InvalidConfig(format!("invalid env: {e}")))?,
            );
        }
        let mut env_ptrs: Vec<*const libc::c_char> = c_envs.iter().map(|s| s.as_ptr()).collect();
        env_ptrs.push(std::ptr::null());

        let c_cwd = match cwd {
            Some(dir) => Some(
                CString::new(dir.to_string_lossy().as_bytes())
                    .map_err(|e| BackendError::InvalidConfig(format!("invalid cwd path: {e}")))?,
            ),
            None => None,
        };

        let sys_open_max = unsafe { libc::sysconf(libc::_SC_OPEN_MAX) };
        let max_fd = if sys_open_max > 0 {
            (sys_open_max as libc::c_int).clamp(256, 4096)
        } else {
            1024
        };

        let pid = unsafe { libc::fork() };
        if pid < 0 {
            return Err(BackendError::Io(std::io::Error::last_os_error()));
        }
        if pid == 0 {
            unsafe {
                libc::setsid();
                let open_flags = if acquire_ctty {
                    libc::O_RDWR
                } else {
                    libc::O_RDWR | libc::O_NOCTTY
                };
                let slave = libc::open(name_buf.as_ptr(), open_flags);
                if slave < 0 {
                    libc::_exit(126);
                }
                if acquire_ctty {
                    libc::ioctl(slave, libc::TIOCSCTTY as _, 0);
                }
                libc::dup2(slave, 0);
                libc::dup2(slave, 1);
                libc::dup2(slave, 2);
                if slave > 2 {
                    libc::close(slave);
                }
                libc::close(master_raw);
                let keep_fd = if let Some((src_fd, dst_fd)) = inherit_fd {
                    if src_fd != dst_fd {
                        libc::dup2(src_fd, dst_fd);
                    }
                    libc::fcntl(dst_fd, libc::F_SETFD, 0);
                    Some(dst_fd)
                } else {
                    None
                };
                for fd in 3..max_fd {
                    if keep_fd != Some(fd) {
                        libc::close(fd);
                    }
                }
                if let Some(ref dir) = c_cwd {
                    libc::chdir(dir.as_ptr());
                }
                if envs.is_empty() {
                    libc::execv(c_prog.as_ptr(), arg_ptrs.as_ptr());
                } else {
                    libc::execve(c_prog.as_ptr(), arg_ptrs.as_ptr(), env_ptrs.as_ptr());
                }
                libc::_exit(127);
            }
        }

        let reader_fd = unsafe { libc::dup(master_raw) };
        if reader_fd < 0 {
            unsafe { libc::kill(pid, libc::SIGTERM) };
            return Err(BackendError::Io(std::io::Error::last_os_error()));
        }
        unsafe {
            libc::fcntl(reader_fd, libc::F_SETFD, libc::FD_CLOEXEC);
        }

        let state = Arc::new(Mutex::new(VmState::Running));
        let state_bg = Arc::clone(&state);
        let stopping = Arc::new(AtomicBool::new(false));
        let stopping_bg = Arc::clone(&stopping);
        std::thread::Builder::new()
            .name("terapp-pty-reader".into())
            .spawn(move || {
                let mut buf = [0u8; 4096];
                loop {
                    let n = unsafe {
                        libc::read(reader_fd, buf.as_mut_ptr().cast::<libc::c_void>(), buf.len())
                    };
                    if n > 0 {
                        if tx_out.send(buf[..n as usize].to_vec()).is_err() {
                            break;
                        }
                    } else if n == 0 {
                        break;
                    } else {
                        let err = std::io::Error::last_os_error();
                        if err.raw_os_error() == Some(libc::EINTR) {
                            continue;
                        }
                        break;
                    }
                }
                unsafe { libc::close(reader_fd) };
                if emit_exit_notice && !stopping_bg.load(Ordering::Acquire) {
                    let mut reason = "completed".to_string();
                    for _ in 0..10 {
                        if stopping_bg.load(Ordering::Acquire) {
                            break;
                        }
                        let mut status: libc::c_int = 0;
                        let rc = unsafe { libc::waitpid(pid, &mut status, libc::WNOHANG) };
                        if rc == pid {
                            if libc::WIFEXITED(status) {
                                reason = format!("code {}", libc::WEXITSTATUS(status));
                            } else if libc::WIFSIGNALED(status) {
                                reason = format!("signal {}", libc::WTERMSIG(status));
                            }
                            break;
                        }
                        if rc < 0 {
                            break;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(20));
                    }
                    if !stopping_bg.load(Ordering::Acquire) {
                        let msg = format!(
                            "\r\n\x1b[1;33m[Process completed ({reason}) - tekan Enter untuk mulai ulang]\x1b[0m\r\n"
                        );
                        let _ = tx_out.send(msg.into_bytes());
                    }
                }
                if let Ok(mut st) = state_bg.lock() {
                    *st = VmState::Stopped;
                }
            })?;

        Ok(Self {
            master,
            child_pid: pid,
            state,
            stopping,
        })
    }

    pub fn clone_writer(&self) -> Result<PtyWriter, BackendError> {
        use std::os::unix::io::AsRawFd;
        let dup_fd = unsafe { libc::dup(self.master.as_raw_fd()) };
        if dup_fd < 0 {
            return Err(BackendError::Io(std::io::Error::last_os_error()));
        }
        unsafe {
            libc::fcntl(dup_fd, libc::F_SETFD, libc::FD_CLOEXEC);
        }
        Ok(PtyWriter {
            fd: unsafe { OwnedFd::from_raw_fd(dup_fd) },
        })
    }

    pub fn write(&mut self, bytes: &[u8]) -> Result<(), BackendError> {
        use std::os::unix::io::AsRawFd;
        let fd = self.master.as_raw_fd();
        let mut off = 0;
        while off < bytes.len() {
            let n = unsafe {
                libc::write(
                    fd,
                    bytes[off..].as_ptr().cast::<libc::c_void>(),
                    bytes.len() - off,
                )
            };
            if n < 0 {
                let err = std::io::Error::last_os_error();
                if err.raw_os_error() == Some(libc::EINTR) {
                    continue;
                }
                return Err(BackendError::Io(err));
            }
            off += n as usize;
        }
        Ok(())
    }

    pub fn resize(&self, cols: usize, rows: usize) {
        use std::os::unix::io::AsRawFd;
        let ws = libc::winsize {
            ws_row: rows.max(1) as u16,
            ws_col: cols.max(1) as u16,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        unsafe {
            libc::ioctl(self.master.as_raw_fd(), libc::TIOCSWINSZ as _, &ws);
        }
    }

    pub fn try_wait(&mut self) -> bool {
        if self.child_pid <= 0 {
            return true;
        }
        let mut status: libc::c_int = 0;
        let rc = unsafe { libc::waitpid(self.child_pid, &mut status, libc::WNOHANG) };
        if rc == self.child_pid || rc < 0 {
            self.child_pid = 0;
            if let Ok(mut st) = self.state.lock() {
                *st = VmState::Stopped;
            }
            return true;
        }
        false
    }

    pub fn stop(&mut self) {
        self.stopping.store(true, Ordering::Release);
        if self.child_pid > 0 {
            let pid = self.child_pid;
            // Capture descendants (including setsid()'d libuml_kernel.so) before signaling parent.
            let descendants = collect_descendant_pids(pid);
            unsafe {
                libc::kill(-pid, libc::SIGTERM);
                for &d in &descendants {
                    libc::kill(d, libc::SIGTERM);
                }
            }
            for _ in 0..20 {
                let parent_done = self.try_wait();
                let kids_done = !descendants.iter().any(|&d| pid_exists(d));
                if parent_done && kids_done {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            unsafe {
                libc::kill(-pid, libc::SIGKILL);
                libc::kill(pid, libc::SIGKILL);
                for &d in &descendants {
                    if pid_exists(d) {
                        libc::kill(d, libc::SIGKILL);
                    }
                }
                if self.child_pid > 0 {
                    let mut status: libc::c_int = 0;
                    libc::waitpid(pid, &mut status, 0);
                }
            }
            for _ in 0..10 {
                if !descendants.iter().any(|&d| pid_exists(d)) {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            self.child_pid = 0;
        }
        if let Ok(mut st) = self.state.lock() {
            *st = VmState::Stopped;
        }
    }

    pub fn state(&self) -> VmState {
        self.state
            .lock()
            .map(|s| s.clone())
            .unwrap_or(VmState::Stopped)
    }
}

impl Drop for PtyProcess {
    fn drop(&mut self) {
        self.stop();
    }
}
