pub mod blk;
pub mod net;
pub mod rng;

use crate::VmmError;

// VirtIO-MMIO v2 register offsets
const REG_MAGIC: u64 = 0x000;
const REG_VERSION: u64 = 0x004;
const REG_DEVICE_ID: u64 = 0x008;
const REG_VENDOR_ID: u64 = 0x00C;
const REG_DEVICE_FEATURES: u64 = 0x010;
const REG_DEVICE_FEATURES_SEL: u64 = 0x014;
const REG_DRIVER_FEATURES: u64 = 0x020;
const REG_DRIVER_FEATURES_SEL: u64 = 0x024;
const REG_QUEUE_SEL: u64 = 0x030;
const REG_QUEUE_NUM_MAX: u64 = 0x034;
const REG_QUEUE_NUM: u64 = 0x038;
const REG_QUEUE_READY: u64 = 0x044;
const REG_QUEUE_NOTIFY: u64 = 0x050;
const REG_INTERRUPT_STATUS: u64 = 0x060;
const REG_INTERRUPT_ACK: u64 = 0x064;
const REG_STATUS: u64 = 0x070;
const REG_QUEUE_DESC_LOW: u64 = 0x080;
const REG_QUEUE_DESC_HIGH: u64 = 0x084;
const REG_QUEUE_DRIVER_LOW: u64 = 0x090;
const REG_QUEUE_DRIVER_HIGH: u64 = 0x094;
const REG_QUEUE_DEVICE_LOW: u64 = 0x0A0;
const REG_QUEUE_DEVICE_HIGH: u64 = 0x0A4;
const REG_CONFIG_GEN: u64 = 0x0FC;
const REG_CONFIG_BASE: u64 = 0x100;

pub const VIRTIO_MMIO_MAGIC: u32 = 0x7472_6976; // "virt"
pub const VIRTIO_VENDOR_ID: u32 = 0x5445_5241; // "TERA"
pub const VIRTIO_INT_VRING: u32 = 1 << 0;

pub const VRING_DESC_F_NEXT: u16 = 1;
pub const VRING_DESC_F_WRITE: u16 = 2;

pub const VIRTIO_F_VERSION_1: u64 = 1 << 32;

pub trait GuestMemory {
    fn read_bytes(&self, addr: u64, dst: &mut [u8]) -> Result<(), VmmError>;
    fn write_bytes(&mut self, addr: u64, src: &[u8]) -> Result<(), VmmError>;

    fn read_u16(&self, addr: u64) -> Result<u16, VmmError> {
        let mut buf = [0u8; 2];
        self.read_bytes(addr, &mut buf)?;
        Ok(u16::from_le_bytes(buf))
    }

    fn read_u32(&self, addr: u64) -> Result<u32, VmmError> {
        let mut buf = [0u8; 4];
        self.read_bytes(addr, &mut buf)?;
        Ok(u32::from_le_bytes(buf))
    }

    fn read_u64(&self, addr: u64) -> Result<u64, VmmError> {
        let mut buf = [0u8; 8];
        self.read_bytes(addr, &mut buf)?;
        Ok(u64::from_le_bytes(buf))
    }

    fn write_u16(&mut self, addr: u64, val: u16) -> Result<(), VmmError> {
        self.write_bytes(addr, &val.to_le_bytes())
    }

    fn write_u32(&mut self, addr: u64, val: u32) -> Result<(), VmmError> {
        self.write_bytes(addr, &val.to_le_bytes())
    }
}

pub struct VecGuestMemory {
    base: u64,
    data: Vec<u8>,
}

impl VecGuestMemory {
    pub fn new(base: u64, size: usize) -> Self {
        Self {
            base,
            data: vec![0u8; size],
        }
    }

    fn range(&self, addr: u64, len: usize) -> Result<std::ops::Range<usize>, VmmError> {
        let off = addr
            .checked_sub(self.base)
            .ok_or_else(|| VmmError::MemoryFault(format!("addr 0x{addr:x} below base")))?
            as usize;
        let end = off
            .checked_add(len)
            .ok_or_else(|| VmmError::MemoryFault("address overflow".into()))?;
        if end > self.data.len() {
            return Err(VmmError::MemoryFault(format!(
                "range 0x{addr:x}+{len} exceeds RAM size {}",
                self.data.len()
            )));
        }
        Ok(off..end)
    }
}

impl GuestMemory for VecGuestMemory {
    fn read_bytes(&self, addr: u64, dst: &mut [u8]) -> Result<(), VmmError> {
        let r = self.range(addr, dst.len())?;
        dst.copy_from_slice(&self.data[r]);
        Ok(())
    }

    fn write_bytes(&mut self, addr: u64, src: &[u8]) -> Result<(), VmmError> {
        let r = self.range(addr, src.len())?;
        self.data[r].copy_from_slice(src);
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct Descriptor {
    pub addr: u64,
    pub len: u32,
    pub flags: u16,
    pub next: u16,
}

impl Descriptor {
    pub fn is_write_only(&self) -> bool {
        (self.flags & VRING_DESC_F_WRITE) != 0
    }
}

#[derive(Debug, Clone, Default)]
pub struct SplitQueue {
    pub max_size: u16,
    pub size: u16,
    pub ready: bool,
    pub desc_addr: u64,
    pub driver_addr: u64,
    pub device_addr: u64,
    pub next_avail: u16,
    pub next_used: u16,
}

impl SplitQueue {
    pub fn new(max_size: u16) -> Self {
        Self {
            max_size,
            ..Self::default()
        }
    }

    pub fn pop_avail(&mut self, mem: &dyn GuestMemory) -> Result<Option<u16>, VmmError> {
        if !self.ready || self.size == 0 {
            return Ok(None);
        }
        let avail_idx = mem.read_u16(self.driver_addr + 2)?;
        if self.next_avail == avail_idx {
            return Ok(None);
        }
        let slot = (self.next_avail % self.size) as u64;
        let head = mem.read_u16(self.driver_addr + 4 + slot * 2)?;
        self.next_avail = self.next_avail.wrapping_add(1);
        Ok(Some(head))
    }

    pub fn read_chain(&self, mem: &dyn GuestMemory, head: u16) -> Result<Vec<Descriptor>, VmmError> {
        let mut chain = Vec::new();
        let mut idx = head;
        let limit = self.size.max(1) as usize;
        for _ in 0..limit {
            let base = self.desc_addr + u64::from(idx) * 16;
            let addr = mem.read_u64(base)?;
            let len = mem.read_u32(base + 8)?;
            let flags = mem.read_u16(base + 12)?;
            let next = mem.read_u16(base + 14)?;
            chain.push(Descriptor {
                addr,
                len,
                flags,
                next,
            });
            if (flags & VRING_DESC_F_NEXT) == 0 {
                break;
            }
            idx = next;
        }
        Ok(chain)
    }

    pub fn push_used(
        &mut self,
        mem: &mut dyn GuestMemory,
        head: u16,
        written: u32,
    ) -> Result<(), VmmError> {
        if !self.ready || self.size == 0 {
            return Ok(());
        }
        let slot = (self.next_used % self.size) as u64;
        let elem_addr = self.device_addr + 4 + slot * 8;
        mem.write_u32(elem_addr, u32::from(head))?;
        mem.write_u32(elem_addr + 4, written)?;
        self.next_used = self.next_used.wrapping_add(1);
        mem.write_u16(self.device_addr + 2, self.next_used)?;
        Ok(())
    }
}

pub trait VirtioDevice: Send {
    fn device_id(&self) -> u32;
    fn device_features(&self) -> u64;
    fn queue_sizes(&self) -> &[u16];
    fn read_config(&self, offset: usize, dst: &mut [u8]);
    fn process_queue(
        &mut self,
        queue_idx: usize,
        queue: &mut SplitQueue,
        mem: &mut dyn GuestMemory,
    ) -> Result<bool, VmmError>;
    fn reset(&mut self) {}
}

pub struct VirtioMmioTransport {
    device: Box<dyn VirtioDevice>,
    queues: Vec<SplitQueue>,
    device_features_sel: u32,
    driver_features_sel: u32,
    driver_features: u64,
    queue_sel: usize,
    interrupt_status: u32,
    status: u32,
}

impl VirtioMmioTransport {
    pub fn new(device: Box<dyn VirtioDevice>) -> Self {
        let queues = device
            .queue_sizes()
            .iter()
            .map(|&s| SplitQueue::new(s))
            .collect();
        Self {
            device,
            queues,
            device_features_sel: 0,
            driver_features_sel: 0,
            driver_features: 0,
            queue_sel: 0,
            interrupt_status: 0,
            status: 0,
        }
    }

    pub fn irq_pending(&self) -> bool {
        self.interrupt_status != 0
    }

    pub fn read(&self, offset: u64, data: &mut [u8]) {
        if offset >= REG_CONFIG_BASE {
            self.device
                .read_config((offset - REG_CONFIG_BASE) as usize, data);
            return;
        }
        let val: u32 = match offset {
            REG_MAGIC => VIRTIO_MMIO_MAGIC,
            REG_VERSION => 2,
            REG_DEVICE_ID => self.device.device_id(),
            REG_VENDOR_ID => VIRTIO_VENDOR_ID,
            REG_DEVICE_FEATURES => {
                let feats = self.device.device_features() | VIRTIO_F_VERSION_1;
                if self.device_features_sel == 0 {
                    feats as u32
                } else if self.device_features_sel == 1 {
                    (feats >> 32) as u32
                } else {
                    0
                }
            }
            REG_QUEUE_NUM_MAX => self
                .queues
                .get(self.queue_sel)
                .map(|q| u32::from(q.max_size))
                .unwrap_or(0),
            REG_QUEUE_READY => self
                .queues
                .get(self.queue_sel)
                .map(|q| u32::from(q.ready))
                .unwrap_or(0),
            REG_INTERRUPT_STATUS => self.interrupt_status,
            REG_STATUS => self.status,
            REG_CONFIG_GEN => 0,
            _ => 0,
        };
        let bytes = val.to_le_bytes();
        let n = data.len().min(4);
        data[..n].copy_from_slice(&bytes[..n]);
    }

    pub fn write(&mut self, offset: u64, val: u32, mem: &mut dyn GuestMemory) -> Result<bool, VmmError> {
        let mut raise_irq = false;
        match offset {
            REG_DEVICE_FEATURES_SEL => self.device_features_sel = val,
            REG_DRIVER_FEATURES => {
                if self.driver_features_sel == 0 {
                    self.driver_features =
                        (self.driver_features & 0xFFFF_FFFF_0000_0000) | u64::from(val);
                } else if self.driver_features_sel == 1 {
                    self.driver_features =
                        (self.driver_features & 0x0000_0000_FFFF_FFFF) | (u64::from(val) << 32);
                }
            }
            REG_DRIVER_FEATURES_SEL => self.driver_features_sel = val,
            REG_QUEUE_SEL => self.queue_sel = val as usize,
            REG_QUEUE_NUM => {
                if let Some(q) = self.queues.get_mut(self.queue_sel) {
                    q.size = (val as u16).min(q.max_size);
                }
            }
            REG_QUEUE_READY => {
                if let Some(q) = self.queues.get_mut(self.queue_sel) {
                    q.ready = val != 0;
                }
            }
            REG_QUEUE_DESC_LOW => {
                if let Some(q) = self.queues.get_mut(self.queue_sel) {
                    q.desc_addr = (q.desc_addr & 0xFFFF_FFFF_0000_0000) | u64::from(val);
                }
            }
            REG_QUEUE_DESC_HIGH => {
                if let Some(q) = self.queues.get_mut(self.queue_sel) {
                    q.desc_addr = (q.desc_addr & 0x0000_0000_FFFF_FFFF) | (u64::from(val) << 32);
                }
            }
            REG_QUEUE_DRIVER_LOW => {
                if let Some(q) = self.queues.get_mut(self.queue_sel) {
                    q.driver_addr = (q.driver_addr & 0xFFFF_FFFF_0000_0000) | u64::from(val);
                }
            }
            REG_QUEUE_DRIVER_HIGH => {
                if let Some(q) = self.queues.get_mut(self.queue_sel) {
                    q.driver_addr =
                        (q.driver_addr & 0x0000_0000_FFFF_FFFF) | (u64::from(val) << 32);
                }
            }
            REG_QUEUE_DEVICE_LOW => {
                if let Some(q) = self.queues.get_mut(self.queue_sel) {
                    q.device_addr = (q.device_addr & 0xFFFF_FFFF_0000_0000) | u64::from(val);
                }
            }
            REG_QUEUE_DEVICE_HIGH => {
                if let Some(q) = self.queues.get_mut(self.queue_sel) {
                    q.device_addr =
                        (q.device_addr & 0x0000_0000_FFFF_FFFF) | (u64::from(val) << 32);
                }
            }
            REG_QUEUE_NOTIFY => {
                let qidx = val as usize;
                if let Some(q) = self.queues.get_mut(qidx) {
                    if self.device.process_queue(qidx, q, mem)? {
                        self.interrupt_status |= VIRTIO_INT_VRING;
                        raise_irq = true;
                    }
                }
            }
            REG_INTERRUPT_ACK => self.interrupt_status &= !val,
            REG_STATUS => {
                if val == 0 {
                    self.status = 0;
                    self.interrupt_status = 0;
                    for q in &mut self.queues {
                        *q = SplitQueue::new(q.max_size);
                    }
                    self.device.reset();
                } else {
                    self.status = val;
                }
            }
            _ => {}
        }
        Ok(raise_irq)
    }
}
