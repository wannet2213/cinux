use crate::backend::{BackendError, VmBackend, VmState};
use crate::config::{BackendKind, VmProfile};
use crate::remote::{
    host_port_key, lookup_known_host, touch_known_host, trust_known_host, RemoteHostProfile,
    SshSecrets,
};
use russh::client::{self, Handle, KeyboardInteractiveAuthResponse, Msg};
use russh::keys::{self, HashAlg, PrivateKeyWithHashAlg, PublicKey, PublicKeyOrCertificate};
use russh::{ChannelMsg, Disconnect};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc as tokio_mpsc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostKeyPolicy {
    Ask,
    TrustAndSave,
    ReplaceAndSave,
}

impl HostKeyPolicy {
    pub fn from_str_lossy(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "trust" | "trust_and_save" => HostKeyPolicy::TrustAndSave,
            "replace" | "replace_and_save" => HostKeyPolicy::ReplaceAndSave,
            _ => HostKeyPolicy::Ask,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum HostKeyCheckOutcome {
    Matched,
    Unknown {
        host_port: String,
        algorithm: String,
        fingerprint: String,
    },
    Mismatch {
        host_port: String,
        algorithm: String,
        fingerprint: String,
        expected_fingerprint: String,
    },
}

#[derive(Debug, Clone)]
pub enum SshConnectError {
    HostKeyRejected(HostKeyCheckOutcome),
    Message(String),
}

impl SshConnectError {
    pub fn message(&self) -> String {
        match self {
            SshConnectError::HostKeyRejected(HostKeyCheckOutcome::Unknown {
                host_port,
                fingerprint,
                ..
            }) => format!("Host key baru untuk {host_port} ({fingerprint}) belum dipercaya."),
            SshConnectError::HostKeyRejected(HostKeyCheckOutcome::Mismatch {
                host_port,
                fingerprint,
                expected_fingerprint,
                ..
            }) => format!(
                "PERINGATAN: Host key {host_port} berubah! Diterima {fingerprint}, tersimpan {expected_fingerprint}."
            ),
            SshConnectError::HostKeyRejected(HostKeyCheckOutcome::Matched) => {
                "Verifikasi host key gagal.".into()
            }
            SshConnectError::Message(m) => m.clone(),
        }
    }
}

pub struct SshClientHandler {
    data_dir: PathBuf,
    host_port: String,
    policy: HostKeyPolicy,
    outcome: Arc<Mutex<Option<HostKeyCheckOutcome>>>,
}

impl client::Handler for SshClientHandler {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        server_public_key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        let pk = server_public_key.public_key();
        let fingerprint = pk.fingerprint(HashAlg::Sha256).to_string();
        let algorithm = pk.algorithm().as_str().to_owned();

        match lookup_known_host(&self.data_dir, &self.host_port) {
            Some(existing) if existing.fingerprint_sha256 == fingerprint => {
                touch_known_host(&self.data_dir, &self.host_port);
                if let Ok(mut g) = self.outcome.lock() {
                    *g = Some(HostKeyCheckOutcome::Matched);
                }
                Ok(true)
            }
            Some(existing) => {
                if self.policy == HostKeyPolicy::ReplaceAndSave {
                    let _ = trust_known_host(&self.data_dir, &self.host_port, &algorithm, &fingerprint);
                    if let Ok(mut g) = self.outcome.lock() {
                        *g = Some(HostKeyCheckOutcome::Matched);
                    }
                    Ok(true)
                } else {
                    if let Ok(mut g) = self.outcome.lock() {
                        *g = Some(HostKeyCheckOutcome::Mismatch {
                            host_port: self.host_port.clone(),
                            algorithm,
                            fingerprint,
                            expected_fingerprint: existing.fingerprint_sha256,
                        });
                    }
                    Ok(false)
                }
            }
            None => {
                if self.policy == HostKeyPolicy::TrustAndSave {
                    let _ = trust_known_host(&self.data_dir, &self.host_port, &algorithm, &fingerprint);
                    if let Ok(mut g) = self.outcome.lock() {
                        *g = Some(HostKeyCheckOutcome::Matched);
                    }
                    Ok(true)
                } else {
                    if let Ok(mut g) = self.outcome.lock() {
                        *g = Some(HostKeyCheckOutcome::Unknown {
                            host_port: self.host_port.clone(),
                            algorithm,
                            fingerprint,
                        });
                    }
                    Ok(false)
                }
            }
        }
    }
}

pub async fn connect_and_authenticate(
    data_dir: &Path,
    profile: &RemoteHostProfile,
    secrets: &SshSecrets,
    host_key_policy: HostKeyPolicy,
) -> Result<Handle<SshClientHandler>, SshConnectError> {
    let keepalive_secs = profile.keepalive_secs.clamp(5, 300) as u64;
    let mut cfg = client::Config::default();
    cfg.keepalive_interval = Some(Duration::from_secs(keepalive_secs));
    cfg.keepalive_max = 3;
    cfg.nodelay = true;
    cfg.inactivity_timeout = None;
    let config = Arc::new(cfg);

    let outcome = Arc::new(Mutex::new(None));
    let handler = SshClientHandler {
        data_dir: data_dir.to_path_buf(),
        host_port: host_port_key(&profile.host, profile.port),
        policy: host_key_policy,
        outcome: Arc::clone(&outcome),
    };

    let addr = (profile.host.as_str(), profile.port);
    let mut handle = match tokio::time::timeout(
        Duration::from_secs(15),
        client::connect(config, addr, handler),
    )
    .await
    {
        Ok(Ok(h)) => h,
        Ok(Err(err)) => {
            if let Ok(g) = outcome.lock() {
                if let Some(rej @ (HostKeyCheckOutcome::Unknown { .. } | HostKeyCheckOutcome::Mismatch { .. })) =
                    g.clone()
                {
                    return Err(SshConnectError::HostKeyRejected(rej));
                }
            }
            return Err(SshConnectError::Message(format!(
                "Koneksi SSH ke {}:{} gagal: {err}",
                profile.host, profile.port
            )));
        }
        Err(_) => {
            return Err(SshConnectError::Message(format!(
                "Timeout saat menghubungkan ke {}:{} (15 detik).",
                profile.host, profile.port
            )));
        }
    };

    let auth_type = profile.auth_type.as_str();
    let user = profile.username.as_str();
    let mut authed = false;
    let mut last_auth_err: Option<String> = None;

    if auth_type == "key" || auth_type == "key_and_password" {
        if let Some(pem) = secrets.private_key_pem.as_ref() {
            let opt_pass = secrets.passphrase.as_ref().map(|s| s.as_str());
            match keys::decode_secret_key(pem.as_str(), opt_pass) {
                Ok(key_pair) => {
                    let rsa_hash = handle
                        .best_supported_rsa_hash()
                        .await
                        .ok()
                        .flatten()
                        .flatten();
                    match handle
                        .authenticate_publickey(
                            user,
                            PrivateKeyWithHashAlg::new(Arc::new(key_pair), rsa_hash),
                        )
                        .await
                    {
                        Ok(res) if res.success() => authed = true,
                        Ok(_) => {
                            last_auth_err = Some("SSH key ditolak oleh server.".into());
                        }
                        Err(e) => {
                            last_auth_err = Some(format!("Autentikasi SSH key gagal: {e}"));
                        }
                    }
                }
                Err(e) => {
                    last_auth_err = Some(if matches!(e, keys::Error::KeyIsEncrypted) {
                        "SSH key membutuhkan passphrase.".into()
                    } else {
                        format!("Gagal membaca SSH key: {e}")
                    });
                }
            }
        } else if auth_type == "key" {
            return Err(SshConnectError::Message(
                "SSH key belum tersedia di Vault untuk host ini.".into(),
            ));
        }
    }

    if !authed && (auth_type == "password" || auth_type == "prompt" || auth_type == "key_and_password")
    {
        if let Some(pw) = secrets.password.as_ref() {
            match handle.authenticate_password(user, pw.as_str()).await {
                Ok(res) if res.success() => authed = true,
                Ok(_) => {
                    // Fallback for servers configured with PAM keyboard-interactive only.
                    if let Ok(resp) = handle
                        .authenticate_keyboard_interactive_start(user, None)
                        .await
                    {
                        authed = resolve_keyboard_interactive(&mut handle, resp, pw.as_str()).await;
                    }
                    if !authed {
                        last_auth_err = Some("Username atau password salah / ditolak server.".into());
                    }
                }
                Err(e) => {
                    last_auth_err = Some(format!("Autentikasi password gagal: {e}"));
                }
            }
        } else if auth_type == "password" || auth_type == "prompt" {
            return Err(SshConnectError::Message(
                "Password SSH kosong. Isi password terlebih dahulu.".into(),
            ));
        }
    }

    if !authed {
        let _ = handle.disconnect(Disconnect::ByApplication, "", "en").await;
        return Err(SshConnectError::Message(
            last_auth_err.unwrap_or_else(|| "Autentikasi SSH gagal.".into()),
        ));
    }

    Ok(handle)
}

async fn resolve_keyboard_interactive(
    handle: &mut Handle<SshClientHandler>,
    mut resp: KeyboardInteractiveAuthResponse,
    password: &str,
) -> bool {
    for _ in 0..3 {
        match resp {
            KeyboardInteractiveAuthResponse::Success => return true,
            KeyboardInteractiveAuthResponse::Failure { .. } => return false,
            KeyboardInteractiveAuthResponse::InfoRequest { prompts, .. } => {
                if prompts.is_empty() {
                    match handle.authenticate_keyboard_interactive_respond(vec![]).await {
                        Ok(next) => resp = next,
                        Err(_) => return false,
                    }
                } else {
                    let answers = prompts.iter().map(|_| password.to_owned()).collect();
                    match handle.authenticate_keyboard_interactive_respond(answers).await {
                        Ok(next) => resp = next,
                        Err(_) => return false,
                    }
                }
            }
        }
    }
    false
}

enum SshCmd {
    Input(Vec<u8>),
    Resize(u32, u32),
    Disconnect,
}

pub struct SshBackend {
    cmd_tx: Option<tokio_mpsc::UnboundedSender<SshCmd>>,
    state: Arc<Mutex<VmState>>,
}

impl SshBackend {
    pub fn connect_session(
        tokio_rt: &tokio::runtime::Runtime,
        data_dir: &Path,
        profile: &RemoteHostProfile,
        secrets: &SshSecrets,
        host_key_policy: HostKeyPolicy,
        tx_out: Sender<Vec<u8>>,
        cols: usize,
        rows: usize,
    ) -> Result<Self, SshConnectError> {
        let handle = tokio_rt.block_on(connect_and_authenticate(
            data_dir,
            profile,
            secrets,
            host_key_policy,
        ))?;

        let init_cols = cols.max(20) as u32;
        let init_rows = rows.max(5) as u32;
        let channel = tokio_rt
            .block_on(async {
                let ch = handle
                    .channel_open_session()
                    .await
                    .map_err(|e| format!("Gagal membuka channel SSH: {e}"))?;
                ch.request_pty(false, "xterm-256color", init_cols, init_rows, 0, 0, &[])
                    .await
                    .map_err(|e| format!("Gagal meminta PTY SSH: {e}"))?;
                ch.request_shell(false)
                    .await
                    .map_err(|e| format!("Gagal menjalankan shell SSH: {e}"))?;
                Ok::<russh::Channel<Msg>, String>(ch)
            })
            .map_err(SshConnectError::Message)?;

        let (cmd_tx, mut cmd_rx) = tokio_mpsc::unbounded_channel::<SshCmd>();
        let state = Arc::new(Mutex::new(VmState::Running));
        let state_bg = Arc::clone(&state);

        let _ = tx_out.send(
            format!(
                "\x1b[32m[Terhubung ke {}@{}:{}]\x1b[0m\r\n",
                profile.username, profile.host, profile.port
            )
            .into_bytes(),
        );

        tokio_rt.spawn(async move {
            let mut ch = channel;
            loop {
                tokio::select! {
                    msg = ch.wait() => {
                        match msg {
                            Some(ChannelMsg::Data { data }) => {
                                if tx_out.send(data.to_vec()).is_err() {
                                    break;
                                }
                            }
                            Some(ChannelMsg::ExtendedData { data, .. }) => {
                                if tx_out.send(data.to_vec()).is_err() {
                                    break;
                                }
                            }
                            Some(ChannelMsg::ExitStatus { .. }) => {}
                            Some(ChannelMsg::Eof) | Some(ChannelMsg::Close) | None => {
                                break;
                            }
                            _ => {}
                        }
                    }
                    cmd = cmd_rx.recv() => {
                        match cmd {
                            Some(SshCmd::Input(bytes)) => {
                                if ch.data(&bytes[..]).await.is_err() {
                                    break;
                                }
                            }
                            Some(SshCmd::Resize(c, r)) => {
                                let _ = ch.window_change(c.max(1), r.max(1), 0, 0).await;
                            }
                            Some(SshCmd::Disconnect) | None => {
                                let _ = ch.eof().await;
                                let _ = ch.close().await;
                                break;
                            }
                        }
                    }
                }
            }
            let _ = handle.disconnect(Disconnect::ByApplication, "", "en").await;
            if let Ok(mut st) = state_bg.lock() {
                *st = VmState::Stopped;
            }
            let _ = tx_out.send(b"\r\n\x1b[33m[SSH terputus]\x1b[0m\r\n".to_vec());
        });

        Ok(Self {
            cmd_tx: Some(cmd_tx),
            state,
        })
    }
}

impl VmBackend for SshBackend {
    fn kind(&self) -> BackendKind {
        BackendKind::RemoteSsh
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
            tx.send(SshCmd::Input(bytes.to_vec()))
                .map_err(|_| BackendError::Unavailable("Sesi SSH sudah berakhir".into()))?;
        }
        Ok(())
    }

    fn resize(&mut self, cols: usize, rows: usize) {
        if let Some(tx) = self.cmd_tx.as_ref() {
            let _ = tx.send(SshCmd::Resize(cols.max(1) as u32, rows.max(1) as u32));
        }
    }

    fn stop(&mut self) {
        if let Some(tx) = self.cmd_tx.take() {
            let _ = tx.send(SshCmd::Disconnect);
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
}

impl Drop for SshBackend {
    fn drop(&mut self) {
        self.stop();
    }
}

fn sh_single_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\"'\"'"))
}

pub fn deploy_ssh_public_key(
    tokio_rt: &tokio::runtime::Runtime,
    data_dir: &Path,
    profile: &RemoteHostProfile,
    secrets: &SshSecrets,
    host_key_policy: HostKeyPolicy,
    public_key_line: &str,
) -> Result<String, SshConnectError> {
    let trimmed = public_key_line.trim();
    if trimmed.contains('\n') || trimmed.contains('\r') {
        return Err(SshConnectError::Message(
            "Public key tidak boleh multi-baris.".into(),
        ));
    }
    let parsed = PublicKey::from_openssh(trimmed)
        .map_err(|e| SshConnectError::Message(format!("Public key tidak valid: {e}")))?;
    let canonical = parsed
        .to_openssh()
        .map_err(|e| SshConnectError::Message(format!("Gagal encoding public key: {e}")))?;
    let quoted = sh_single_quote(&canonical);
    let remote_cmd = format!(
        "umask 077 && mkdir -p ~/.ssh && chmod 700 ~/.ssh && touch ~/.ssh/authorized_keys && chmod 600 ~/.ssh/authorized_keys && (grep -qxF {quoted} ~/.ssh/authorized_keys || printf '%s\\n' {quoted} >> ~/.ssh/authorized_keys)"
    );

    let handle = tokio_rt.block_on(connect_and_authenticate(
        data_dir,
        profile,
        secrets,
        host_key_policy,
    ))?;

    let result = tokio_rt.block_on(async {
        let mut ch = handle
            .channel_open_session()
            .await
            .map_err(|e| format!("Gagal membuka channel exec: {e}"))?;
        ch.exec(true, remote_cmd.as_bytes())
            .await
            .map_err(|e| format!("Gagal menjalankan deploy key: {e}"))?;

        let mut stderr_buf = Vec::new();
        let mut exit_code: Option<u32> = None;
        while let Some(msg) = ch.wait().await {
            match msg {
                ChannelMsg::ExtendedData { data, .. } => stderr_buf.extend_from_slice(&data),
                ChannelMsg::ExitStatus { exit_status } => exit_code = Some(exit_status),
                ChannelMsg::Close => break,
                _ => {}
            }
        }
        let _ = handle.disconnect(Disconnect::ByApplication, "", "en").await;
        match exit_code {
            Some(0) | None => Ok(format!(
                "Public key berhasil dipasang di {}@{}:~/.ssh/authorized_keys",
                profile.username, profile.host
            )),
            Some(code) => {
                let err_txt = String::from_utf8_lossy(&stderr_buf).trim().to_owned();
                if err_txt.is_empty() {
                    Err(format!("Deploy key gagal (exit code {code})."))
                } else {
                    Err(format!("Deploy key gagal (exit code {code}): {err_txt}"))
                }
            }
        }
    });

    result.map_err(SshConnectError::Message)
}
