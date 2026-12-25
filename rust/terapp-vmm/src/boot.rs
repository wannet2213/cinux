use crate::VmmError;

pub const ARM64_IMAGE_MAGIC: u32 = 0x644D_5241; // "ARM\x64" LE

pub const GIC_DIST_BASE: u64 = 0x0800_0000;
pub const GIC_DIST_SIZE: u64 = 0x0001_0000;
pub const GIC_REDIST_BASE: u64 = 0x080A_0000;
pub const GIC_REDIST_SIZE_PER_CPU: u64 = 0x0002_0000;
pub const GIC_V2_CPU_BASE: u64 = 0x0801_0000;
pub const GIC_V2_CPU_SIZE: u64 = 0x0001_0000;

pub const PL011_BASE: u64 = 0x0900_0000;
pub const PL011_SIZE: u64 = 0x1000;
pub const PL011_SPI_IRQ: u32 = 1; // INTID 33

pub const VIRTIO_MMIO_BASE: u64 = 0x0A00_0000;
pub const VIRTIO_MMIO_STRIDE: u64 = 0x200;
pub const VIRTIO_MMIO_FIRST_SPI: u32 = 16; // INTID 48+

pub const RAM_BASE: u64 = 0x4000_0000;
pub const ALIGN_2MB: u64 = 0x0020_0000;
pub const DEFAULT_KERNEL_OFFSET: u64 = 0x0008_0000;
pub const MAX_DTB_SIZE: u64 = 0x0020_0000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Arm64KernelHeader {
    pub code0: u32,
    pub code1: u32,
    pub text_offset: u64,
    pub image_size: u64,
    pub flags: u64,
    pub magic: u32,
}

impl Arm64KernelHeader {
    pub fn parse(bytes: &[u8]) -> Result<Self, VmmError> {
        if bytes.len() < 64 {
            return Err(VmmError::InvalidKernelImage(
                "kernel image shorter than 64-byte ARM64 header".into(),
            ));
        }
        let rd32 = |off: usize| u32::from_le_bytes(bytes[off..off + 4].try_into().unwrap());
        let rd64 = |off: usize| u64::from_le_bytes(bytes[off..off + 8].try_into().unwrap());

        let magic = rd32(56);
        if magic != ARM64_IMAGE_MAGIC {
            return Err(VmmError::InvalidKernelImage(format!(
                "bad ARM64 Image magic: expected 0x{ARM64_IMAGE_MAGIC:08x}, got 0x{magic:08x}"
            )));
        }

        let image_size = rd64(16);
        let text_offset = if image_size == 0 {
            DEFAULT_KERNEL_OFFSET
        } else {
            rd64(8)
        };

        Ok(Self {
            code0: rd32(0),
            code1: rd32(4),
            text_offset,
            image_size,
            flags: rd64(24),
            magic,
        })
    }

    pub fn is_big_endian(&self) -> bool {
        (self.flags & 0x1) != 0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BootLayout {
    pub ram_base: u64,
    pub ram_size: u64,
    pub kernel_addr: u64,
    pub initrd_addr: Option<u64>,
    pub initrd_size: u64,
    pub dtb_addr: u64,
}

pub fn align_up(val: u64, align: u64) -> u64 {
    debug_assert!(align.is_power_of_two());
    (val + align - 1) & !(align - 1)
}

pub fn align_down(val: u64, align: u64) -> u64 {
    debug_assert!(align.is_power_of_two());
    val & !(align - 1)
}

pub fn compute_boot_layout(
    ram_size: u64,
    kernel_text_offset: u64,
    kernel_span: u64,
    initrd_size: u64,
) -> Result<BootLayout, VmmError> {
    if ram_size < 64 * 1024 * 1024 {
        return Err(VmmError::InvalidConfig(
            "guest RAM must be at least 64 MiB".into(),
        ));
    }

    let kernel_offset = if kernel_text_offset == 0 {
        DEFAULT_KERNEL_OFFSET
    } else {
        kernel_text_offset
    };
    let kernel_addr = RAM_BASE + kernel_offset;
    let kernel_end = align_up(kernel_addr + kernel_span.max(0x0100_0000), ALIGN_2MB);

    let ram_end = RAM_BASE + ram_size;
    let dtb_addr = align_down(ram_end.saturating_sub(MAX_DTB_SIZE), ALIGN_2MB);
    if dtb_addr <= kernel_end {
        return Err(VmmError::InvalidConfig(format!(
            "guest RAM ({} MiB) too small for kernel image span",
            ram_size / (1024 * 1024)
        )));
    }

    let initrd_addr = if initrd_size > 0 {
        let addr = kernel_end;
        if addr + initrd_size > dtb_addr {
            return Err(VmmError::InvalidConfig(
                "initrd does not fit between kernel and DTB".into(),
            ));
        }
        Some(addr)
    } else {
        None
    };

    Ok(BootLayout {
        ram_base: RAM_BASE,
        ram_size,
        kernel_addr,
        initrd_addr,
        initrd_size,
        dtb_addr,
    })
}
