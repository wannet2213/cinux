use flate2::read::GzDecoder;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiskInfo {
    pub path: String,
    pub exists: bool,
    pub size_bytes: u64,
    pub size_mb: u64,
    pub allocated_bytes: u64,
    pub format: String,
}

pub fn create_sparse_disk(path: &Path, size_mb: u64) -> std::io::Result<DiskInfo> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let bytes = size_mb.max(16) * 1024 * 1024;
    let file = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .read(true)
        .open(path)?;
    file.set_len(bytes)?;
    drop(file);
    Ok(inspect_disk(path))
}

pub fn resize_disk(path: &Path, new_size_mb: u64) -> std::io::Result<DiskInfo> {
    let bytes = new_size_mb.max(16) * 1024 * 1024;
    let file = OpenOptions::new().read(true).write(true).open(path)?;
    file.set_len(bytes)?;
    drop(file);
    Ok(inspect_disk(path))
}

pub fn inspect_disk(path: &Path) -> DiskInfo {
    let path_str = path.to_string_lossy().into_owned();
    let Ok(meta) = std::fs::metadata(path) else {
        return DiskInfo {
            path: path_str,
            exists: false,
            size_bytes: 0,
            size_mb: 0,
            allocated_bytes: 0,
            format: "Missing".into(),
        };
    };

    #[cfg(unix)]
    let allocated_bytes = {
        use std::os::unix::fs::MetadataExt;
        meta.blocks().saturating_mul(512)
    };
    #[cfg(not(unix))]
    let allocated_bytes = meta.len();

    let format = detect_disk_format(path).unwrap_or_else(|| "Unknown".into());
    DiskInfo {
        path: path_str,
        exists: true,
        size_bytes: meta.len(),
        size_mb: meta.len() / (1024 * 1024),
        allocated_bytes,
        format,
    }
}

fn detect_disk_format(path: &Path) -> Option<String> {
    let mut f = File::open(path).ok()?;
    let mut head = [0u8; 2048];
    let n = f.read(&mut head).ok()?;
    if n >= 4 && &head[0..4] == b"QFI\xfb" {
        return Some("QCOW2".into());
    }
    if n >= 1024 + 0x3A {
        let ext_magic = u16::from_le_bytes([head[1024 + 0x38], head[1024 + 0x39]]);
        if ext_magic == 0xEF53 {
            return Some("ext4".into());
        }
    }
    if n >= 520 && &head[512..520] == b"EFI PART" {
        return Some("GPT (raw)".into());
    }
    if n >= 512 && head[510] == 0x55 && head[511] == 0xAA {
        return Some("MBR (raw)".into());
    }
    if f.seek(SeekFrom::Start(0)).is_ok() && head[..n].iter().all(|&b| b == 0) {
        return Some("Empty/Sparse".into());
    }
    Some("Raw".into())
}

pub fn sha256_file(path: &Path) -> std::io::Result<String> {
    let mut f = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

pub fn extract_gzip_disk(gz_path: &Path, out_path: &Path) -> std::io::Result<DiskInfo> {
    if let Some(parent) = out_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp_path = out_path.with_extension("extract.tmp");
    let src = File::open(gz_path)?;
    let mut decoder = GzDecoder::new(src);
    let mut dst = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .open(&tmp_path)?;
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = decoder.read(&mut buf)?;
        if n == 0 {
            break;
        }
        dst.write_all(&buf[..n])?;
    }
    dst.flush()?;
    drop(dst);
    std::fs::rename(&tmp_path, out_path)?;
    Ok(inspect_disk(out_path))
}
