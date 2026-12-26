use crate::backend::ssh::{connect_and_authenticate, HostKeyPolicy, SshConnectError};
use crate::backend::{BackendError, VmBackend, VmState};
use crate::config::{BackendKind, VmProfile};
use crate::remote::{RemoteHostProfile, SshSecrets};
use mosh_rs::{Base64Key, DisplayPreference, MoshSession};
use russh::{ChannelMsg, Disconnect};
use std::os::fd::RawFd;
use std::path::Path;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub enum MoshBootstrapError {
    Ssh(SshConnectError),
    ServerMissing(String),
    Fatal(String),
}

pub fn parse_mosh_connect(output: &str) -> Result<(u16, String), String> {
    for line in output.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("MOSH CONNECT ") {
            let mut parts = rest.split_whitespace();
            let port_str = parts
                .next()
                .ok_or_else(|| "Baris MOSH CONNECT tidak memiliki port UDP.".to_owned())?;
            let key_str = parts
                .next()
                .ok_or_else(|| "Baris MOSH CONNECT tidak memiliki kunci sesi.".to_owned())?;
            let port = port_str
                .parse::<u16>()
                .ok()
                .filter(|&p| p >= 1)
                .ok_or_else(|| format!("Port UDP Mosh tidak valid: {port_str}"))?;
            Base64Key::from_printable(key_str)
                .map_err(|_| "Kunci sesi MOSH CONNECT tidak valid.".to_owned())?;
            return Ok((port, key_str.to_owned()));
        }
    }
    Err("Output server tidak memuat 'MOSH CONNECT'.".into())
}

fn validate_mosh_server_path(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok("mosh-server".into());
    }
    let ok = trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '_' | '-' | '+'));
    if !ok {
        return Err("Path mosh-server mengandung karakter yang tidak diizinkan.".into());
    }
    Ok(trimmed.to_owned())
}

fn validate_mosh_udp_port(raw: &str) -> Result<Option<String>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if let Some((start_s, end_s)) = trimmed.split_once(':') {
        let a = start_s
            .parse::<u16>()
            .ok()
            .filter(|&p| p >= 1)
            .ok_or_else(|| format!("Rentang port UDP Mosh tidak valid: {trimmed}"))?;
        let b = end_s
            .parse::<u16>()
            .ok()
            .filter(|&p| p >= a)
            .ok_or_else(|| format!("Rentang port UDP Mosh tidak valid: {trimmed}"))?;
        Ok(Some(format!("{a}:{b}")))
    } else {
        let p = trimmed
            .parse::<u16>()
            .ok()
            .filter(|&p| p >= 1)
            .ok_or_else(|| format!("Port UDP Mosh tidak valid: {trimmed}"))?;
        Ok(Some(p.to_string()))
    }
}

pub fn bootstrap_mosh_via_ssh(
    tokio_rt: &tokio::runtime::Runtime,
    data_dir: &Path,
    profile: &RemoteHostProfile,
    secrets: &SshSecrets,
    host_key_policy: HostKeyPolicy,
) -> Result<(u16, String), MoshBootstrapError> {
    let mosh_bin = validate_mosh_server_path(&profile.mosh_server_path)
        .map_err(MoshBootstrapError::Fatal)?;
    let port_spec = validate_mosh_udp_port(&profile.mosh_udp_port)
        .map_err(MoshBootstrapError::Fatal)?;

    let mut cmd = format!(
        "export PATH=\"$PATH:/usr/local/bin:/opt/homebrew/bin\"; {mosh_bin} new -s -c 256 -l LANG=en_US.UTF-8"
    );
    if let Some(p) = port_spec {
        cmd.push_str(" -p ");
        cmd.push_str(&p);
    }

    let handle = tokio_rt
        .block_on(connect_and_authenticate(
            data_dir,
            profile,
            secrets,
            host_key_policy,
        ))
        .map_err(MoshBootstrapError::Ssh)?;

    let exec_res = tokio_rt.block_on(async {
        let mut ch = handle
            .channel_open_session()
            .await
            .map_err(|e| MoshBootstrapError::Fatal(format!("Gagal membuka channel bootstrap Mosh: {e}")))?;
        ch.exec(true, cmd.as_bytes())
            .await
            .map_err(|e| MoshBootstrapError::Fatal(format!("Gagal menjalankan mosh-server via SSH: {e}")))?;

        let mut stdout_buf = Vec::new();
        let mut stderr_buf = Vec::new();
        let mut exit_code: Option<u32> = None;

        let read_fut = async {
            while let Some(msg) = ch.wait().await {
                match msg {
                    ChannelMsg::Data { data } => {
                        stdout_buf.extend_from_slice(&data);
                        if stdout_buf.len() > 16 * 1024 {
                            break;
                        }
                    }
                    ChannelMsg::ExtendedData { data, .. } => {
                        stderr_buf.extend_from_slice(&data);
                        if stderr_buf.len() > 16 * 1024 {
                            break;
                        }
                    }
                    ChannelMsg::ExitStatus { exit_status } => exit_code = Some(exit_status),
                    ChannelMsg::Close => break,
                    _ => {}
                }
            }
        };
        let _ = tokio::time::timeout(Duration::from_secs(10), read_fut).await;
        let _ = ch.close().await;
        let _ = handle.disconnect(Disconnect::ByApplication, "", "en").await;

        let combined = format!(
            "{}\n{}",
            String::from_utf8_lossy(&stdout_buf),
            String::from_utf8_lossy(&stderr_buf)
        );
        match parse_mosh_connect(&combined) {
            Ok(parsed) => Ok(parsed),
            Err(parse_err) => {
                let err_txt = String::from_utf8_lossy(&stderr_buf).trim().to_owned();
                let detail = if exit_code == Some(127)
                    || combined.to_ascii_lowercase().contains("not found")
                    || combined.to_ascii_lowercase().contains("no such file")
                {
                    "mosh-server belum terpasang di server.".to_owned()
                } else if !err_txt.is_empty() {
                    format!("{parse_err} ({err_txt})")
                } else {
                    parse_err
                };
                Err(MoshBootstrapError::ServerMissing(detail))
            }
        }
    });

    exec_res
}

enum MoshCmd {
    Input(Vec<u8>),
    Resize(i32, i32),
    RoamNow,
    Disconnect,
}

struct WakePipe {
    read_fd: RawFd,
    write_fd: RawFd,
}

impl WakePipe {
    fn new() -> Result<Self, String> {
        let mut fds = [0 as RawFd; 2];
        if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
            return Err("Gagal membuat pipe wakeup Mosh.".into());
        }
        for fd in fds {
            let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
            if flags >= 0 {
                unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) };
            }
            unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) };
        }
        Ok(Self {
            read_fd: fds[0],
            write_fd: fds[1],
        })
    }

    fn wake(&self) {
        let b = [1u8];
        unsafe {
            libc::write(self.write_fd, b.as_ptr().cast(), 1);
        }
    }

    fn drain(&self) {
        let mut buf = [0u8; 64];
        loop {
            let n = unsafe { libc::read(self.read_fd, buf.as_mut_ptr().cast(), buf.len()) };
            if n <= 0 {
                break;
            }
        }
    }
}

impl Drop for WakePipe {
    fn drop(&mut self) {
        unsafe {
            libc::close(self.read_fd);
            libc::close(self.write_fd);
        }
    }
}

pub struct MoshBackend {
    cmd_tx: Option<Sender<MoshCmd>>,
    wake: Arc<WakePipe>,
    state: Arc<Mutex<VmState>>,
}

impl MoshBackend {
    pub fn connect_session(
        tokio_rt: &tokio::runtime::Runtime,
        data_dir: &Path,
        profile: &RemoteHostProfile,
        secrets: &SshSecrets,
        host_key_policy: HostKeyPolicy,
        tx_out: Sender<Vec<u8>>,
        cols: usize,
        rows: usize,
    ) -> Result<Self, MoshBootstrapError> {
        let (udp_port, key_str) =
            bootstrap_mosh_via_ssh(tokio_rt, data_dir, profile, secrets, host_key_policy)?;
        let key = Base64Key::from_printable(&key_str)
            .map_err(|_| MoshBootstrapError::Fatal("Kunci sesi Mosh tidak valid.".into()))?;
        let init_cols = cols.clamp(20, u16::MAX as usize) as u16;
        let init_rows = rows.clamp(5, u16::MAX as usize) as u16;

        let mut session =
            MoshSession::connect_with_size(&profile.host, udp_port, &key, init_cols, init_rows)
                .map_err(|e| MoshBootstrapError::Fatal(format!("Gagal membuka soket UDP Mosh: {e}")))?;
        session
            .prediction_mut()
            .set_display_preference(DisplayPreference::Adaptive);
        session.send_resize(init_cols as i32, init_rows as i32);

        let wake = Arc::new(WakePipe::new().map_err(MoshBootstrapError::Fatal)?);
        let wake_bg = Arc::clone(&wake);
        let (cmd_tx, cmd_rx) = mpsc::channel::<MoshCmd>();
        let state = Arc::new(Mutex::new(VmState::Running));
        let state_bg = Arc::clone(&state);

        let _ = tx_out.send(
            format!(
                "\x1b[32m[Mosh UDP terhubung ke {}@{}:{udp_port} (roaming aktif)]\x1b[0m\r\n",
                profile.username, profile.host
            )
            .into_bytes(),
        );

        let _ = std::thread::Builder::new()
            .name("cinux-mosh-loop".into())
            .spawn(move || {
                let mut shutting_down_at: Option<Instant> = None;
                let mut poll_fds: Vec<libc::pollfd> = Vec::with_capacity(12);

                loop {
                    wake_bg.drain();
                    while let Ok(cmd) = cmd_rx.try_recv() {
                        match cmd {
                            MoshCmd::Input(bytes) => {
                                session.send_input(&bytes);
                                let predicted = session.render();
                                if !predicted.is_empty() && tx_out.send(predicted).is_err() {
                                    shutting_down_at = Some(Instant::now());
                                }
                            }
                            MoshCmd::Resize(c, r) => {
                                session.send_resize(c.max(1), r.max(1));
                            }
                            MoshCmd::RoamNow => {
                                session.roam_now();
                            }
                            MoshCmd::Disconnect => {
                                if shutting_down_at.is_none() {
                                    session.shutdown();
                                    shutting_down_at = Some(Instant::now());
                                }
                            }
                        }
                    }

                    if session.pump_ready().is_err() {
                        break;
                    }
                    let frame = session.render();
                    if !frame.is_empty() && tx_out.send(frame).is_err() {
                        break;
                    }

                    if session.finished() {
                        break;
                    }
                    if let Some(started) = shutting_down_at {
                        if started.elapsed() >= Duration::from_millis(400) {
                            break;
                        }
                    }

                    poll_fds.clear();
                    poll_fds.push(libc::pollfd {
                        fd: wake_bg.read_fd,
                        events: libc::POLLIN,
                        revents: 0,
                    });
                    for fd in session.socket_handles() {
                        poll_fds.push(libc::pollfd {
                            fd,
                            events: libc::POLLIN,
                            revents: 0,
                        });
                    }
                    let mut wait_ms = session.wait_time_ms().clamp(5, 50) as i32;
                    if let Some(pw) = session.prediction_wait_ms() {
                        wait_ms = wait_ms.min(pw.clamp(5, 50) as i32);
                    }
                    unsafe {
                        libc::poll(poll_fds.as_mut_ptr(), poll_fds.len() as libc::nfds_t, wait_ms);
                    }
                }

                if let Ok(mut st) = state_bg.lock() {
                    *st = VmState::Stopped;
                }
                let _ = tx_out.send(b"\r\n\x1b[33m[Mosh terputus]\x1b[0m\r\n".to_vec());
            });

        Ok(Self {
            cmd_tx: Some(cmd_tx),
            wake,
            state,
        })
    }
}

impl VmBackend for MoshBackend {
    fn kind(&self) -> BackendKind {
        BackendKind::RemoteMosh
    }

    fn start(
        &mut self,
        _profile: &VmProfile,
        _tx_out: Sender<Vec<u8>>,
        _cols: usize,
        _rows: usize,
    ) -> Result<(), BackendError> {
        Ok(())
    }

    fn write_input(&mut self, bytes: &[u8]) -> Result<(), BackendError> {
        if let Some(tx) = self.cmd_tx.as_ref() {
            tx.send(MoshCmd::Input(bytes.to_vec()))
                .map_err(|_| BackendError::Unavailable("Sesi Mosh sudah berakhir".into()))?;
            self.wake.wake();
        }
        Ok(())
    }

    fn resize(&mut self, cols: usize, rows: usize) {
        if let Some(tx) = self.cmd_tx.as_ref() {
            let _ = tx.send(MoshCmd::Resize(cols.max(1) as i32, rows.max(1) as i32));
            self.wake.wake();
        }
    }

    fn stop(&mut self) {
        if let Some(tx) = self.cmd_tx.take() {
            let _ = tx.send(MoshCmd::Disconnect);
            self.wake.wake();
        }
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

    fn notify_network_changed(&mut self) {
        if let Some(tx) = self.cmd_tx.as_ref() {
            let _ = tx.send(MoshCmd::RoamNow);
            self.wake.wake();
        }
    }
}

impl Drop for MoshBackend {
    fn drop(&mut self) {
        self.stop();
    }
}
