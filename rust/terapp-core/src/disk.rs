use flate2::read::GzDecoder;
use lzma_rust2::XzReader;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{File, OpenOptions};
use std::io::{BufReader, Read, Seek, SeekFrom, Write};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveKind {
    None,
    Gzip,
    Xz,
    Qcow2,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiskInfo {
    pub path: String,
    pub exists: bool,
    pub size_bytes: u64,
    pub size_mb: u64,
    pub allocated_bytes: u64,
    pub format: String,
    #[serde(default)]
    pub root_partition: Option<u32>,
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
    file.sync_all()?;
    drop(file);
    let _ = expand_root_partition_if_needed(path);
    Ok(inspect_disk(path))
}

fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            if (crc & 1) != 0 {
                crc = (crc >> 1) ^ 0xEDB8_8320;
            } else {
                crc >>= 1;
            }
        }
    }
    !crc
}

pub fn expand_root_partition_if_needed(path: &Path) -> std::io::Result<bool> {
    let Some(format) = detect_disk_format(path) else {
        return Ok(false);
    };
    match format.as_str() {
        "GPT (raw)" => expand_gpt_root_partition(path),
        "MBR (raw)" => expand_mbr_root_partition(path),
        _ => Ok(false),
    }
}

fn expand_gpt_root_partition(path: &Path) -> std::io::Result<bool> {
    let mut file = OpenOptions::new().read(true).write(true).open(path)?;
    let file_len = file.metadata()?.len();
    let total_lba = file_len / 512;
    if total_lba < 128 {
        return Ok(false);
    }

    let mut mbr = [0u8; 512];
    file.seek(SeekFrom::Start(0))?;
    file.read_exact(&mut mbr)?;

    let mut pri_hdr = [0u8; 512];
    file.seek(SeekFrom::Start(512))?;
    file.read_exact(&mut pri_hdr)?;
    if &pri_hdr[0..8] != b"EFI PART" {
        return Ok(false);
    }
    let header_size = u32::from_le_bytes(pri_hdr[12..16].try_into().unwrap()) as usize;
    if !(92..=512).contains(&header_size) {
        return Ok(false);
    }
    let stored_hdr_crc = u32::from_le_bytes(pri_hdr[16..20].try_into().unwrap());
    let mut hdr_check = pri_hdr[..header_size].to_vec();
    hdr_check[16..20].fill(0);
    if crc32_ieee(&hdr_check) != stored_hdr_crc {
        return Ok(false);
    }

    let my_lba = u64::from_le_bytes(pri_hdr[24..32].try_into().unwrap());
    if my_lba != 1 {
        return Ok(false);
    }
    let old_alternate_lba = u64::from_le_bytes(pri_hdr[32..40].try_into().unwrap());
    let entries_lba = u64::from_le_bytes(pri_hdr[72..80].try_into().unwrap());
    let num_entries = u32::from_le_bytes(pri_hdr[80..84].try_into().unwrap()) as usize;
    let entry_size = u32::from_le_bytes(pri_hdr[84..88].try_into().unwrap()) as usize;
    let stored_entries_crc = u32::from_le_bytes(pri_hdr[88..92].try_into().unwrap());

    if !(1..=1024).contains(&num_entries) || !(128..=512).contains(&entry_size) {
        return Ok(false);
    }
    let Some(table_len) = num_entries.checked_mul(entry_size) else {
        return Ok(false);
    };
    let Some(table_off) = entries_lba.checked_mul(512) else {
        return Ok(false);
    };
    if table_off.saturating_add(table_len as u64) > file_len {
        return Ok(false);
    }

    let mut table = vec![0u8; table_len];
    file.seek(SeekFrom::Start(table_off))?;
    file.read_exact(&mut table)?;
    if crc32_ieee(&table) != stored_entries_crc {
        return Ok(false);
    }

    let mut root_idx: Option<usize> = None;
    let mut root_first_lba = 0u64;
    let mut root_last_lba = 0u64;
    let mut root_sectors = 0u64;
    let mut active_starts = Vec::new();

    for i in 0..num_entries {
        let e = &table[i * entry_size..(i + 1) * entry_size];
        if e[0..16].iter().all(|&b| b == 0) {
            continue;
        }
        let first_lba = u64::from_le_bytes(e[32..40].try_into().unwrap());
        let last_lba = u64::from_le_bytes(e[40..48].try_into().unwrap());
        if first_lba == 0 || last_lba < first_lba {
            continue;
        }
        active_starts.push(first_lba);
        if let Some(part_off) = first_lba.checked_mul(512) {
            if has_ext4_magic_at(&mut file, part_off) {
                let sectors = last_lba.saturating_sub(first_lba).saturating_add(1);
                if root_idx.is_none() || sectors > root_sectors {
                    root_idx = Some(i);
                    root_first_lba = first_lba;
                    root_last_lba = last_lba;
                    root_sectors = sectors;
                }
            }
        }
    }

    let Some(root_i) = root_idx else {
        return Ok(false);
    };
    if active_starts.iter().any(|&s| s > root_first_lba) {
        return Ok(false);
    }

    let entries_sectors = (table.len() as u64).div_ceil(512);
    let new_backup_hdr_lba = total_lba - 1;
    let Some(new_backup_entries_lba) = new_backup_hdr_lba.checked_sub(entries_sectors) else {
        return Ok(false);
    };
    let Some(new_last_usable_lba) = new_backup_entries_lba.checked_sub(1) else {
        return Ok(false);
    };
    if new_last_usable_lba <= root_first_lba {
        return Ok(false);
    }

    let aligned_sectors = (new_last_usable_lba - root_first_lba + 1) & !7u64;
    if aligned_sectors == 0 {
        return Ok(false);
    }
    let new_root_last_lba = root_first_lba + aligned_sectors - 1;
    if new_root_last_lba <= root_last_lba.saturating_add(2048)
        && old_alternate_lba == new_backup_hdr_lba
    {
        return Ok(false);
    }
    if new_root_last_lba < root_last_lba {
        return Ok(false);
    }

    let entry_mut = &mut table[root_i * entry_size..(root_i + 1) * entry_size];
    entry_mut[40..48].copy_from_slice(&new_root_last_lba.to_le_bytes());

    let new_entries_crc = crc32_ieee(&table);
    pri_hdr[32..40].copy_from_slice(&new_backup_hdr_lba.to_le_bytes());
    pri_hdr[48..56].copy_from_slice(&new_last_usable_lba.to_le_bytes());
    pri_hdr[88..92].copy_from_slice(&new_entries_crc.to_le_bytes());
    pri_hdr[16..20].fill(0);
    let new_pri_crc = crc32_ieee(&pri_hdr[..header_size]);
    pri_hdr[16..20].copy_from_slice(&new_pri_crc.to_le_bytes());

    let mut bak_hdr = pri_hdr;
    bak_hdr[24..32].copy_from_slice(&new_backup_hdr_lba.to_le_bytes());
    bak_hdr[32..40].copy_from_slice(&1u64.to_le_bytes());
    bak_hdr[72..80].copy_from_slice(&new_backup_entries_lba.to_le_bytes());
    bak_hdr[16..20].fill(0);
    let new_bak_crc = crc32_ieee(&bak_hdr[..header_size]);
    bak_hdr[16..20].copy_from_slice(&new_bak_crc.to_le_bytes());

    file.seek(SeekFrom::Start(new_backup_entries_lba * 512))?;
    file.write_all(&table)?;
    file.seek(SeekFrom::Start(new_backup_hdr_lba * 512))?;
    file.write_all(&bak_hdr)?;
    file.seek(SeekFrom::Start(table_off))?;
    file.write_all(&table)?;
    file.seek(SeekFrom::Start(512))?;
    file.write_all(&pri_hdr)?;

    let mut mbr_changed = false;
    let pmbr_sectors = (total_lba - 1).min(0xFFFF_FFFF) as u32;
    for i in 0..4 {
        let e = &mut mbr[446 + i * 16..446 + (i + 1) * 16];
        if e[4] == 0xEE {
            e[12..16].copy_from_slice(&pmbr_sectors.to_le_bytes());
            mbr_changed = true;
            break;
        }
    }
    if mbr_changed {
        file.seek(SeekFrom::Start(0))?;
        file.write_all(&mbr)?;
    }

    file.sync_all()?;
    Ok(true)
}

fn expand_mbr_root_partition(path: &Path) -> std::io::Result<bool> {
    let mut file = OpenOptions::new().read(true).write(true).open(path)?;
    let file_len = file.metadata()?.len();
    let max_lba = (file_len / 512).min(0xFFFF_FFFF);
    if max_lba < 128 {
        return Ok(false);
    }

    let mut mbr = [0u8; 512];
    file.seek(SeekFrom::Start(0))?;
    file.read_exact(&mut mbr)?;
    if mbr[510] != 0x55 || mbr[511] != 0xAA {
        return Ok(false);
    }

    let mut root_idx: Option<usize> = None;
    let mut root_first_lba = 0u64;
    let mut root_sectors = 0u64;
    let mut active_starts = Vec::new();

    for i in 0..4 {
        let e = &mbr[446 + i * 16..446 + (i + 1) * 16];
        let part_type = e[4];
        if part_type == 0xEE || part_type == 0x05 || part_type == 0x0F {
            return Ok(false);
        }
        let first_lba = u32::from_le_bytes(e[8..12].try_into().unwrap()) as u64;
        let sectors = u32::from_le_bytes(e[12..16].try_into().unwrap()) as u64;
        if part_type == 0 || first_lba == 0 || sectors == 0 {
            continue;
        }
        active_starts.push(first_lba);
        if part_type == 0x83 {
            if let Some(part_off) = first_lba.checked_mul(512) {
                if has_ext4_magic_at(&mut file, part_off)
                    && (root_idx.is_none() || sectors > root_sectors)
                {
                    root_idx = Some(i);
                    root_first_lba = first_lba;
                    root_sectors = sectors;
                }
            }
        }
    }

    let Some(root_i) = root_idx else {
        return Ok(false);
    };
    if active_starts.iter().any(|&s| s > root_first_lba) {
        return Ok(false);
    }
    if max_lba <= root_first_lba {
        return Ok(false);
    }

    let new_sectors = (max_lba - root_first_lba) & !7u64;
    if new_sectors <= root_sectors.saturating_add(2048) {
        return Ok(false);
    }

    let e = &mut mbr[446 + root_i * 16..446 + (root_i + 1) * 16];
    e[5..8].copy_from_slice(&[0xFE, 0xFF, 0xFF]);
    e[12..16].copy_from_slice(&(new_sectors as u32).to_le_bytes());

    file.seek(SeekFrom::Start(0))?;
    file.write_all(&mbr)?;
    file.sync_all()?;
    Ok(true)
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
            root_partition: None,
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
    let root_partition = detect_root_partition(path, &format);
    DiskInfo {
        path: path_str,
        exists: true,
        size_bytes: meta.len(),
        size_mb: meta.len() / (1024 * 1024),
        allocated_bytes,
        format,
        root_partition,
    }
}

pub fn detect_magic_kind(path: &Path) -> ArchiveKind {
    let Ok(mut f) = File::open(path) else {
        return ArchiveKind::None;
    };
    let mut head = [0u8; 6];
    let Ok(n) = f.read(&mut head) else {
        return ArchiveKind::None;
    };
    if n >= 6 && head[..6] == [0xFD, 0x37, 0x7A, 0x58, 0x5A, 0x00] {
        ArchiveKind::Xz
    } else if n >= 2 && head[..2] == [0x1F, 0x8B] {
        ArchiveKind::Gzip
    } else if n >= 4 && head[..4] == [b'Q', b'F', b'I', 0xFB] {
        ArchiveKind::Qcow2
    } else {
        ArchiveKind::None
    }
}

fn has_ext4_magic_at(file: &mut File, part_offset: u64) -> bool {
    let magic_off = match part_offset.checked_add(1024 + 0x38) {
        Some(v) => v,
        None => return false,
    };
    if file.seek(SeekFrom::Start(magic_off)).is_err() {
        return false;
    }
    let mut magic = [0u8; 2];
    file.read_exact(&mut magic).is_ok() && u16::from_le_bytes(magic) == 0xEF53
}

pub fn detect_root_partition(path: &Path, format: &str) -> Option<u32> {
    let mut f = File::open(path).ok()?;
    match format {
        "GPT (raw)" => {
            if f.seek(SeekFrom::Start(512)).is_err() {
                return Some(1);
            }
            let mut hdr = [0u8; 92];
            if f.read_exact(&mut hdr).is_err() || &hdr[0..8] != b"EFI PART" {
                return Some(1);
            }
            let entries_lba = u64::from_le_bytes(hdr[72..80].try_into().ok()?);
            let num_entries = u32::from_le_bytes(hdr[80..84].try_into().ok()?).min(128) as usize;
            let entry_size = u32::from_le_bytes(hdr[84..88].try_into().ok()?) as usize;
            if !(128..=512).contains(&entry_size) {
                return Some(1);
            }
            let table_off = entries_lba.checked_mul(512)?;
            let mut table = vec![0u8; num_entries * entry_size];
            if f.seek(SeekFrom::Start(table_off)).is_err() || f.read_exact(&mut table).is_err() {
                return Some(1);
            }
            let mut best: Option<(u32, u64)> = None;
            for i in 0..num_entries {
                let e = &table[i * entry_size..(i + 1) * entry_size];
                if e[0..16].iter().all(|&b| b == 0) {
                    continue;
                }
                let first_lba = u64::from_le_bytes(e[32..40].try_into().ok()?);
                let last_lba = u64::from_le_bytes(e[40..48].try_into().ok()?);
                if first_lba == 0 || last_lba < first_lba {
                    continue;
                }
                if let Some(part_off) = first_lba.checked_mul(512) {
                    if has_ext4_magic_at(&mut f, part_off) {
                        let sectors = last_lba.saturating_sub(first_lba).saturating_add(1);
                        if best.is_none_or(|(_, best_sectors)| sectors > best_sectors) {
                            best = Some(((i + 1) as u32, sectors));
                        }
                    }
                }
            }
            best.map(|(part, _)| part).or(Some(1))
        }
        "MBR (raw)" => {
            if f.seek(SeekFrom::Start(446)).is_err() {
                return Some(1);
            }
            let mut entries = [0u8; 64];
            if f.read_exact(&mut entries).is_err() {
                return Some(1);
            }
            let mut best: Option<(u32, u64)> = None;
            for i in 0..4 {
                let e = &entries[i * 16..(i + 1) * 16];
                let part_type = e[4];
                let first_lba = u32::from_le_bytes(e[8..12].try_into().ok()?) as u64;
                let sectors = u32::from_le_bytes(e[12..16].try_into().ok()?) as u64;
                if part_type == 0 || first_lba == 0 {
                    continue;
                }
                if let Some(part_off) = first_lba.checked_mul(512) {
                    if has_ext4_magic_at(&mut f, part_off)
                        && best.is_none_or(|(_, best_sectors)| sectors > best_sectors)
                    {
                        best = Some(((i + 1) as u32, sectors));
                    }
                }
            }
            best.map(|(part, _)| part).or(Some(1))
        }
        _ => None,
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

pub fn sparse_copy_file(src: &Path, dst: &Path) -> std::io::Result<DiskInfo> {
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp_path = dst.with_extension("copy.tmp");
    let mut reader = File::open(src)?;
    let mut writer = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .open(&tmp_path)?;

    let mut buf = vec![0u8; 64 * 1024];
    let mut total_bytes: u64 = 0;
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        let chunk = &buf[..n];
        if chunk.iter().all(|&b| b == 0) {
            writer.seek(SeekFrom::Current(n as i64))?;
        } else {
            writer.write_all(chunk)?;
        }
        total_bytes += n as u64;
    }
    writer.set_len(total_bytes)?;
    writer.flush()?;
    drop(writer);
    std::fs::rename(&tmp_path, dst)?;
    Ok(inspect_disk(dst))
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
    let mut total_bytes: u64 = 0;
    loop {
        let n = decoder.read(&mut buf)?;
        if n == 0 {
            break;
        }
        let chunk = &buf[..n];
        if chunk.iter().all(|&b| b == 0) {
            dst.seek(SeekFrom::Current(n as i64))?;
        } else {
            dst.write_all(chunk)?;
        }
        total_bytes += n as u64;
    }
    dst.set_len(total_bytes)?;
    dst.flush()?;
    drop(dst);
    std::fs::rename(&tmp_path, out_path)?;
    Ok(inspect_disk(out_path))
}

pub fn extract_xz_disk(xz_path: &Path, out_path: &Path) -> std::io::Result<DiskInfo> {
    if let Some(parent) = out_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp_path = out_path.with_extension("extract.tmp");
    let src = BufReader::new(File::open(xz_path)?);
    let mut decoder = XzReader::new(src, true);
    let mut dst = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .open(&tmp_path)?;
    let mut buf = vec![0u8; 64 * 1024];
    let mut total_bytes: u64 = 0;
    loop {
        let n = decoder.read(&mut buf)?;
        if n == 0 {
            break;
        }
        let chunk = &buf[..n];
        if chunk.iter().all(|&b| b == 0) {
            dst.seek(SeekFrom::Current(n as i64))?;
        } else {
            dst.write_all(chunk)?;
        }
        total_bytes += n as u64;
    }
    dst.set_len(total_bytes)?;
    dst.flush()?;
    drop(dst);
    std::fs::rename(&tmp_path, out_path)?;
    Ok(inspect_disk(out_path))
}
