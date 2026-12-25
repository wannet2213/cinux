use crate::virtio::{GuestMemory, SplitQueue, VirtioDevice};
use crate::VmmError;
use std::fs::File;
use std::io::Read;

pub const VIRTIO_ID_RNG: u32 = 4;

pub struct VirtioRng {
    queue_sizes: [u16; 1],
    fallback_state: u64,
}

impl Default for VirtioRng {
    fn default() -> Self {
        Self::new()
    }
}

impl VirtioRng {
    pub fn new() -> Self {
        Self {
            queue_sizes: [16],
            fallback_state: 0x9E37_79B9_7F4A_7C15,
        }
    }

    fn fill_random(&mut self, dst: &mut [u8]) {
        if let Ok(mut f) = File::open("/dev/urandom") {
            if f.read_exact(dst).is_ok() {
                return;
            }
        }
        for b in dst.iter_mut() {
            // xorshift64 fallback
            let mut x = self.fallback_state;
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            self.fallback_state = x;
            *b = (x & 0xFF) as u8;
        }
    }
}

impl VirtioDevice for VirtioRng {
    fn device_id(&self) -> u32 {
        VIRTIO_ID_RNG
    }

    fn device_features(&self) -> u64 {
        0
    }

    fn queue_sizes(&self) -> &[u16] {
        &self.queue_sizes
    }

    fn read_config(&self, _offset: usize, dst: &mut [u8]) {
        dst.fill(0);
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
            let mut written = 0u32;
            for d in &chain {
                if d.is_write_only() && d.len > 0 {
                    let mut buf = vec![0u8; d.len as usize];
                    self.fill_random(&mut buf);
                    mem.write_bytes(d.addr, &buf)?;
                    written = written.saturating_add(d.len);
                }
            }
            queue.push_used(mem, head, written)?;
            used_any = true;
        }
        Ok(used_any)
    }
}
