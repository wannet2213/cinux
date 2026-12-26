use crate::backend::ssh::{connect_and_authenticate, HostKeyPolicy, SshClientHandler, SshConnectError};
use crate::remote::{generate_id, RemoteHostProfile, SshSecrets};
use russh::client::Handle;
use russh::Disconnect;
use russh_sftp::client::SftpSession;
use russh_sftp::protocol::{FileAttributes, OpenFlags};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::UNIX_EPOCH;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const MAX_EDIT_BYTES: usize = 512 * 1024;
const STREAM_CHUNK_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SftpEntryInfo {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub is_symlink: bool,
    pub size: u64,
    pub permissions: u32,
    pub modified_epoch: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SftpTransferSnapshot {
    pub id: String,
    pub direction: String,
    pub local_path: String,
    pub remote_path: String,
    pub bytes_done: u64,
    pub total_bytes: u64,
    pub status: String,
    pub error: Option<String>,
}

struct SftpTransferState {
    id: String,
    direction: String,
    local_path: String,
    remote_path: String,
    bytes_done: AtomicU64,
    total_bytes: AtomicU64,
    status: Mutex<String>,
    error: Mutex<Option<String>>,
    cancel: Arc<AtomicBool>,
}

impl SftpTransferState {
    fn snapshot(&self) -> SftpTransferSnapshot {
        SftpTransferSnapshot {
            id: self.id.clone(),
            direction: self.direction.clone(),
            local_path: self.local_path.clone(),
            remote_path: self.remote_path.clone(),
            bytes_done: self.bytes_done.load(Ordering::Relaxed),
            total_bytes: self.total_bytes.load(Ordering::Relaxed),
            status: self.status.lock().map(|g| g.clone()).unwrap_or_default(),
            error: self.error.lock().map(|g| g.clone()).unwrap_or(None),
        }
    }

    fn set_done(&self) {
        if let Ok(mut st) = self.status.lock() {
            *st = "completed".into();
        }
    }

    fn set_cancelled(&self) {
        if let Ok(mut st) = self.status.lock() {
            *st = "cancelled".into();
        }
    }

    fn set_failed(&self, err: String) {
        if let Ok(mut e) = self.error.lock() {
            *e = Some(err);
        }
        if let Ok(mut st) = self.status.lock() {
            *st = "failed".into();
        }
    }
}

struct SftpActiveSession {
    host_id: String,
    sftp: Arc<SftpSession>,
    handle: Handle<SshClientHandler>,
}

#[derive(Default)]
pub struct SftpManager {
    sessions: Mutex<HashMap<String, SftpActiveSession>>,
    transfers: Mutex<HashMap<String, Arc<SftpTransferState>>>,
}

fn join_remote_path(base: &str, name: &str) -> String {
    if base == "/" {
        format!("/{name}")
    } else {
        format!("{}/{name}", base.trim_end_matches('/'))
    }
}

fn is_dangerous_root_path(path: &str) -> bool {
    let t = path.trim();
    t.is_empty() || t == "/" || t == "." || t == ".."
}

impl SftpManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn connect(
        &self,
        tokio_rt: &tokio::runtime::Runtime,
        data_dir: &Path,
        profile: &RemoteHostProfile,
        secrets: &SshSecrets,
        host_key_policy: HostKeyPolicy,
    ) -> Result<(String, String), SshConnectError> {
        let handle = tokio_rt.block_on(connect_and_authenticate(
            data_dir,
            profile,
            secrets,
            host_key_policy,
        ))?;

        let (sftp, cwd) = tokio_rt
            .block_on(async {
                let channel = handle
                    .channel_open_session()
                    .await
                    .map_err(|e| format!("Gagal membuka channel SFTP: {e}"))?;
                channel
                    .request_subsystem(true, "sftp")
                    .await
                    .map_err(|e| format!("Server tidak mendukung subsystem SFTP: {e}"))?;
                let sftp = SftpSession::new(channel.into_stream())
                    .await
                    .map_err(|e| format!("Gagal inisialisasi sesi SFTP: {e}"))?;
                let cwd = sftp.canonicalize(".").await.unwrap_or_else(|_| "/".into());
                Ok::<(SftpSession, String), String>((sftp, cwd))
            })
            .map_err(SshConnectError::Message)?;

        let session_id = generate_id("sftp");
        if let Ok(mut map) = self.sessions.lock() {
            map.insert(
                session_id.clone(),
                SftpActiveSession {
                    host_id: profile.id.clone(),
                    sftp: Arc::new(sftp),
                    handle,
                },
            );
        }
        Ok((session_id, cwd))
    }

    pub fn disconnect(&self, tokio_rt: &tokio::runtime::Runtime, session_id: &str) {
        let removed = self.sessions.lock().ok().and_then(|mut m| m.remove(session_id));
        if let Some(sess) = removed {
            tokio_rt.spawn(async move {
                let _ = sess.sftp.close().await;
                let _ = sess.handle.disconnect(Disconnect::ByApplication, "", "en").await;
            });
        }
    }

    pub fn disconnect_all(&self, tokio_rt: &tokio::runtime::Runtime) {
        let drained: Vec<SftpActiveSession> = self
            .sessions
            .lock()
            .map(|mut m| m.drain().map(|(_, v)| v).collect())
            .unwrap_or_default();
        for sess in drained {
            tokio_rt.spawn(async move {
                let _ = sess.sftp.close().await;
                let _ = sess.handle.disconnect(Disconnect::ByApplication, "", "en").await;
            });
        }
    }

    pub fn host_id_of(&self, session_id: &str) -> Option<String> {
        self.sessions
            .lock()
            .ok()
            .and_then(|m| m.get(session_id).map(|s| s.host_id.clone()))
    }

    fn get_sftp(&self, session_id: &str) -> Result<Arc<SftpSession>, String> {
        self.sessions
            .lock()
            .ok()
            .and_then(|m| m.get(session_id).map(|s| Arc::clone(&s.sftp)))
            .ok_or_else(|| "Sesi SFTP tidak aktif atau sudah terputus.".into())
    }

    pub fn list_dir(
        &self,
        tokio_rt: &tokio::runtime::Runtime,
        session_id: &str,
        path: &str,
    ) -> Result<(String, Vec<SftpEntryInfo>), String> {
        let sftp = self.get_sftp(session_id)?;
        let req_path = if path.trim().is_empty() { "." } else { path.trim() };

        tokio_rt.block_on(async {
            let resolved = sftp
                .canonicalize(req_path)
                .await
                .unwrap_or_else(|_| req_path.to_owned());
            let dir = sftp
                .read_dir(&resolved)
                .await
                .map_err(|e| format!("Gagal membaca folder {resolved}: {e}"))?;
            let mut entries = Vec::new();
            for item in dir {
                let name = item.file_name();
                if name == "." || name == ".." {
                    continue;
                }
                let meta = item.metadata();
                let ftype = meta.file_type();
                let is_symlink = ftype.is_symlink();
                let full_path = join_remote_path(&resolved, &name);
                let is_dir = if is_symlink {
                    sftp.metadata(&full_path)
                        .await
                        .map(|m| m.file_type().is_dir())
                        .unwrap_or(false)
                } else {
                    ftype.is_dir()
                };
                let modified_epoch = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                entries.push(SftpEntryInfo {
                    name,
                    path: full_path,
                    is_dir,
                    is_symlink,
                    size: meta.len(),
                    permissions: meta.permissions.unwrap_or(0) & 0o7777,
                    modified_epoch,
                });
            }
            entries.sort_by(|a, b| {
                b.is_dir
                    .cmp(&a.is_dir)
                    .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
            });
            Ok((resolved, entries))
        })
    }

    pub fn mkdir(
        &self,
        tokio_rt: &tokio::runtime::Runtime,
        session_id: &str,
        path: &str,
    ) -> Result<(), String> {
        let sftp = self.get_sftp(session_id)?;
        let clean = path.trim();
        if clean.is_empty() {
            return Err("Path folder kosong.".into());
        }
        tokio_rt.block_on(async {
            sftp.create_dir(clean)
                .await
                .map_err(|e| format!("Gagal membuat folder {clean}: {e}"))
        })
    }

    pub fn rename(
        &self,
        tokio_rt: &tokio::runtime::Runtime,
        session_id: &str,
        old_path: &str,
        new_path: &str,
    ) -> Result<(), String> {
        let sftp = self.get_sftp(session_id)?;
        let old_c = old_path.trim();
        let new_c = new_path.trim();
        if is_dangerous_root_path(old_c) || new_c.is_empty() {
            return Err("Path rename tidak valid.".into());
        }
        tokio_rt.block_on(async {
            sftp.rename(old_c, new_c)
                .await
                .map_err(|e| format!("Gagal mengganti nama: {e}"))
        })
    }

    pub fn chmod(
        &self,
        tokio_rt: &tokio::runtime::Runtime,
        session_id: &str,
        path: &str,
        mode: u32,
    ) -> Result<(), String> {
        let sftp = self.get_sftp(session_id)?;
        let clean = path.trim();
        if clean.is_empty() {
            return Err("Path tidak valid.".into());
        }
        let attrs = FileAttributes {
            permissions: Some(mode & 0o7777),
            ..FileAttributes::empty()
        };
        tokio_rt.block_on(async {
            sftp.set_metadata(clean, attrs)
                .await
                .map_err(|e| format!("Gagal mengubah izin file: {e}"))
        })
    }

    pub fn delete(
        &self,
        tokio_rt: &tokio::runtime::Runtime,
        session_id: &str,
        path: &str,
        is_dir: bool,
    ) -> Result<(), String> {
        let sftp = self.get_sftp(session_id)?;
        let clean = path.trim().to_owned();
        if is_dangerous_root_path(&clean) {
            return Err("Tidak diizinkan menghapus root atau path tidak valid.".into());
        }
        tokio_rt.block_on(async move {
            if is_dir {
                remove_dir_recursive(&sftp, &clean).await
            } else {
                sftp.remove_file(&clean)
                    .await
                    .map_err(|e| format!("Gagal menghapus file {clean}: {e}"))
            }
        })
    }

    pub fn read_text(
        &self,
        tokio_rt: &tokio::runtime::Runtime,
        session_id: &str,
        path: &str,
        max_bytes: usize,
    ) -> Result<String, String> {
        let sftp = self.get_sftp(session_id)?;
        let limit = max_bytes.clamp(1024, MAX_EDIT_BYTES);
        let clean = path.trim();
        tokio_rt.block_on(async {
            let meta = sftp
                .metadata(clean)
                .await
                .map_err(|e| format!("Gagal membaca metadata file: {e}"))?;
            if meta.len() as usize > limit {
                return Err(format!(
                    "File terlalu besar untuk editor cepat ({} KB, maks {} KB).",
                    meta.len() / 1024,
                    limit / 1024
                ));
            }
            let bytes = sftp
                .read(clean)
                .await
                .map_err(|e| format!("Gagal membaca file {clean}: {e}"))?;
            if bytes.len() > limit {
                return Err("File melebihi batas ukuran editor cepat.".into());
            }
            if bytes.contains(&0) {
                return Err("File biner tidak dapat dibuka di editor teks.".into());
            }
            String::from_utf8(bytes)
                .map_err(|_| "File bukan teks UTF-8 yang valid.".into())
        })
    }

    pub fn write_text(
        &self,
        tokio_rt: &tokio::runtime::Runtime,
        session_id: &str,
        path: &str,
        content: &str,
    ) -> Result<(), String> {
        let sftp = self.get_sftp(session_id)?;
        let clean = path.trim();
        if clean.is_empty() {
            return Err("Path file kosong.".into());
        }
        let bytes = content.as_bytes();
        tokio_rt.block_on(async {
            sftp.write(clean, bytes)
                .await
                .map_err(|e| format!("Gagal menyimpan file {clean}: {e}"))
        })
    }

    pub fn start_upload(
        &self,
        tokio_rt: &tokio::runtime::Runtime,
        session_id: &str,
        local_path: &str,
        remote_path: &str,
    ) -> Result<String, String> {
        let sftp = self.get_sftp(session_id)?;
        let meta = std::fs::metadata(local_path)
            .map_err(|e| format!("File lokal tidak dapat dibaca: {e}"))?;
        if !meta.is_file() {
            return Err("Path lokal bukan file.".into());
        }
        let total = meta.len();
        let transfer_id = generate_id("tx");
        let cancel = Arc::new(AtomicBool::new(false));
        let state = Arc::new(SftpTransferState {
            id: transfer_id.clone(),
            direction: "upload".into(),
            local_path: local_path.to_owned(),
            remote_path: remote_path.to_owned(),
            bytes_done: AtomicU64::new(0),
            total_bytes: AtomicU64::new(total),
            status: Mutex::new("running".into()),
            error: Mutex::new(None),
            cancel: Arc::clone(&cancel),
        });
        if let Ok(mut m) = self.transfers.lock() {
            m.insert(transfer_id.clone(), Arc::clone(&state));
        }

        let local = local_path.to_owned();
        let remote = remote_path.to_owned();
        tokio_rt.spawn(async move {
            let mut src = match tokio::fs::File::open(&local).await {
                Ok(f) => f,
                Err(e) => {
                    state.set_failed(format!("Gagal membuka file lokal: {e}"));
                    return;
                }
            };
            let mut dst = match sftp
                .open_with_flags(
                    &remote,
                    OpenFlags::CREATE | OpenFlags::TRUNCATE | OpenFlags::WRITE,
                )
                .await
            {
                Ok(f) => f,
                Err(e) => {
                    state.set_failed(format!("Gagal membuka tujuan remote: {e}"));
                    return;
                }
            };
            let mut buf = vec![0u8; STREAM_CHUNK_BYTES];
            let mut done = 0u64;
            loop {
                if cancel.load(Ordering::Relaxed) {
                    let _ = dst.shutdown().await;
                    state.set_cancelled();
                    return;
                }
                match src.read(&mut buf).await {
                    Ok(0) => break,
                    Ok(n) => {
                        if let Err(e) = dst.write_all(&buf[..n]).await {
                            state.set_failed(format!("Gagal menulis ke remote: {e}"));
                            return;
                        }
                        done += n as u64;
                        state.bytes_done.store(done, Ordering::Relaxed);
                    }
                    Err(e) => {
                        state.set_failed(format!("Gagal membaca file lokal: {e}"));
                        return;
                    }
                }
            }
            if let Err(e) = dst.flush().await {
                state.set_failed(format!("Gagal flush file remote: {e}"));
                return;
            }
            let _ = dst.shutdown().await;
            state.set_done();
        });

        Ok(transfer_id)
    }

    pub fn start_download(
        &self,
        tokio_rt: &tokio::runtime::Runtime,
        session_id: &str,
        remote_path: &str,
        local_path: &str,
    ) -> Result<String, String> {
        let sftp = self.get_sftp(session_id)?;
        let remote_meta = tokio_rt
            .block_on(sftp.metadata(remote_path))
            .map_err(|e| format!("Gagal membaca info file remote: {e}"))?;
        let total = remote_meta.len();
        if let Some(parent) = Path::new(local_path).parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Gagal membuat folder lokal: {e}"))?;
        }

        let transfer_id = generate_id("tx");
        let cancel = Arc::new(AtomicBool::new(false));
        let state = Arc::new(SftpTransferState {
            id: transfer_id.clone(),
            direction: "download".into(),
            local_path: local_path.to_owned(),
            remote_path: remote_path.to_owned(),
            bytes_done: AtomicU64::new(0),
            total_bytes: AtomicU64::new(total),
            status: Mutex::new("running".into()),
            error: Mutex::new(None),
            cancel: Arc::clone(&cancel),
        });
        if let Ok(mut m) = self.transfers.lock() {
            m.insert(transfer_id.clone(), Arc::clone(&state));
        }

        let remote = remote_path.to_owned();
        let local = local_path.to_owned();
        tokio_rt.spawn(async move {
            let mut src = match sftp.open(&remote).await {
                Ok(f) => f,
                Err(e) => {
                    state.set_failed(format!("Gagal membuka file remote: {e}"));
                    return;
                }
            };
            let mut dst = match tokio::fs::File::create(&local).await {
                Ok(f) => f,
                Err(e) => {
                    state.set_failed(format!("Gagal membuat file lokal: {e}"));
                    return;
                }
            };
            let mut buf = vec![0u8; STREAM_CHUNK_BYTES];
            let mut done = 0u64;
            loop {
                if cancel.load(Ordering::Relaxed) {
                    let _ = dst.shutdown().await;
                    let _ = tokio::fs::remove_file(&local).await;
                    state.set_cancelled();
                    return;
                }
                match src.read(&mut buf).await {
                    Ok(0) => break,
                    Ok(n) => {
                        if let Err(e) = dst.write_all(&buf[..n]).await {
                            state.set_failed(format!("Gagal menulis file lokal: {e}"));
                            return;
                        }
                        done += n as u64;
                        state.bytes_done.store(done, Ordering::Relaxed);
                    }
                    Err(e) => {
                        state.set_failed(format!("Gagal membaca file remote: {e}"));
                        return;
                    }
                }
            }
            if let Err(e) = dst.flush().await {
                state.set_failed(format!("Gagal menyimpan file lokal: {e}"));
                return;
            }
            state.set_done();
        });

        Ok(transfer_id)
    }

    pub fn transfer_status(&self, transfer_id: &str) -> Option<SftpTransferSnapshot> {
        self.transfers
            .lock()
            .ok()
            .and_then(|m| m.get(transfer_id).map(|s| s.snapshot()))
    }

    pub fn cancel_transfer(&self, transfer_id: &str) -> bool {
        if let Some(st) = self
            .transfers
            .lock()
            .ok()
            .and_then(|m| m.get(transfer_id).cloned())
        {
            st.cancel.store(true, Ordering::Relaxed);
            true
        } else {
            false
        }
    }
}

async fn remove_dir_recursive(sftp: &SftpSession, root: &str) -> Result<(), String> {
    let mut stack: Vec<(String, bool)> = vec![(root.to_owned(), false)];
    while let Some((path, ready_to_remove)) = stack.pop() {
        if ready_to_remove {
            sftp.remove_dir(&path)
                .await
                .map_err(|e| format!("Gagal menghapus folder {path}: {e}"))?;
            continue;
        }
        let dir = sftp
            .read_dir(&path)
            .await
            .map_err(|e| format!("Gagal membaca folder {path}: {e}"))?;
        stack.push((path.clone(), true));
        for entry in dir {
            let name = entry.file_name();
            if name == "." || name == ".." {
                continue;
            }
            let child = join_remote_path(&path, &name);
            let meta = entry.metadata();
            let ftype = meta.file_type();
            if ftype.is_dir() && !ftype.is_symlink() {
                stack.push((child, false));
            } else {
                sftp.remove_file(&child)
                    .await
                    .map_err(|e| format!("Gagal menghapus {child}: {e}"))?;
            }
        }
    }
    Ok(())
}
