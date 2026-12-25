use crate::virtio::{GuestMemory, SplitQueue, VirtioDevice};
use crate::VmmError;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};

pub const VIRTIO_ID_BLK: u32 = 2;
pub const VIRTIO_BLK_F_FLUSH: u64 = 1 << 9;

const VIRTIO_BLK_T_IN: u32 = 0;
const VIRTIO_BLK_T_OUT: u32 = 1;
const VIRTIO_BLK_T_FLUSH: u32 = 4;
const VIRTIO_BLK_T_GET_ID: u32 = 8;

const VIRTIO_BLK_S_OK: u8 = 0;
const VIRTIO_BLK_S_IOERR: u8 = 1;
const VIRTIO_BLK_S_UNSUPP: u8 = 2;

const SECTOR_SIZE: u64 = 512;

pub struct VirtioBlk {
    file: File,
    sectors: u64,
    id: [u8; 20],
    queue_sizes: [u16; 1],
}

impl VirtioBlk {
    pub fn new(file: File, disk_id: &str) -> Result<Self, VmmError> {
        let len = file.metadata()?.len();
        let mut id = [0u8; 20];
        let b = disk_id.as_bytes();
        let copy = b.len().min(id.len());
        id[..copy].copy_from_slice(&b[..copy]);
        Ok(Self {
            file,
            sectors: len / SECTOR_SIZE,
            id,
            queue_sizes: [128],
        })
    }

    pub fn sectors(&self) -> u64 {
        self.sectors
    }
}

impl VirtioDevice for VirtioBlk {
    fn device_id(&self) -> u32 {
        VIRTIO_ID_BLK
    }

    fn device_features(&self) -> u64 {
        VIRTIO_BLK_F_FLUSH
    }

    fn queue_sizes(&self) -> &[u16] {
        &self.queue_sizes
    }

    fn read_config(&self, offset: usize, dst: &mut [u8]) {
        let cap = self.sectors.to_le_bytes();
        for (i, byte) in dst.iter_mut().enumerate() {
            let idx = offset + i;
            *byte = cap.get(idx).copied().unwrap_or(0);
        }
    }

    fn process_queue(
        &mut self,
        _queue_idx: usize,
        queue: &mut SplitQueue,
        mem: &mut dyn GuestMemory,
    ) -> Result<bool, VmmError> {
        let mut used_any = false;
        while let Some(head) = queue.pop_avail(mem)? {
            let chain = queue.read_chain(mem, head)?;
            if chain.len() < 2 {
                queue.push_used(mem, head, 0)?;
                used_any = true;
                continue;
            }

            let req_desc = &chain[0];
            let status_desc = chain.last().unwrap();
            let mut req_hdr = [0u8; 16];
            if req_desc.len < 16 {
                mem.write_bytes(status_desc.addr, &[VIRTIO_BLK_S_IOERR])?;
                queue.push_used(mem, head, 1)?;
                used_any = true;
                continue;
            }
            mem.read_bytes(req_desc.addr, &mut req_hdr)?;
            let req_type = u32::from_le_bytes(req_hdr[0..4].try_into().unwrap());
            let sector = u64::from_le_bytes(req_hdr[8..16].try_into().unwrap());
            let data_descs = &chain[1..chain.len() - 1];

            let mut written: u32 = 0;
            let status = match req_type {
                VIRTIO_BLK_T_IN => {
                    let mut off = sector.saturating_mul(SECTOR_SIZE);
                    let mut ok = true;
                    for d in data_descs {
                        if !d.is_write_only() {
                            continue;
                        }
                        let mut buf = vec![0u8; d.len as usize];
                        if self.file.seek(SeekFrom::Start(off)).is_err()
                            || self.file.read_exact(&mut buf).is_err()
                        {
                            ok = false;
                            break;
                        }
                        mem.write_bytes(d.addr, &buf)?;
                        written = written.saturating_add(d.len);
                        off = off.saturating_add(u64::from(d.len));
                    }
                    if ok {
                        VIRTIO_BLK_S_OK
                    } else {
                        VIRTIO_BLK_S_IOERR
                    }
                }
                VIRTIO_BLK_T_OUT => {
                    let mut off = sector.saturating_mul(SECTOR_SIZE);
                    let mut ok = true;
                    for d in data_descs {
                        let mut buf = vec![0u8; d.len as usize];
                        mem.read_bytes(d.addr, &mut buf)?;
                        if self.file.seek(SeekFrom::Start(off)).is_err()
                            || self.file.write_all(&buf).is_err()
                        {
                            ok = false;
                            break;
                        }
                        off = off.saturating_add(u64::from(d.len));
                    }
                    if ok {
                        VIRTIO_BLK_S_OK
                    } else {
                        VIRTIO_BLK_S_IOERR
                    }
                }
                VIRTIO_BLK_T_FLUSH => {
                    if self.file.sync_data().is_ok() {
                        VIRTIO_BLK_S_OK
                    } else {
                        VIRTIO_BLK_S_IOERR
                    }
                }
                VIRTIO_BLK_T_GET_ID => {
                    if let Some(d) = data_descs.first() {
                        let n = (d.len as usize).min(self.id.len());
                        mem.write_bytes(d.addr, &self.id[..n])?;
                        written = n as u32;
                    }
                    VIRTIO_BLK_S_OK
                }
                _ => VIRTIO_BLK_S_UNSUPP,
            };

            mem.write_bytes(status_desc.addr, &[status])?;
            written = written.saturating_add(1);
            queue.push_used(mem, head, written)?;
            used_any = true;
        }
        Ok(used_any)
    }
}
