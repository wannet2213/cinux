use crate::boot::{
    GIC_DIST_BASE, GIC_DIST_SIZE, GIC_REDIST_BASE, GIC_REDIST_SIZE_PER_CPU, GIC_V2_CPU_BASE,
    GIC_V2_CPU_SIZE, PL011_BASE, PL011_SIZE, PL011_SPI_IRQ,
};

const FDT_MAGIC: u32 = 0xD00D_FEED;
const FDT_VERSION: u32 = 17;
const FDT_LAST_COMP_VERSION: u32 = 16;

const FDT_BEGIN_NODE: u32 = 0x0000_0001;
const FDT_END_NODE: u32 = 0x0000_0002;
const FDT_PROP: u32 = 0x0000_0003;
const FDT_END: u32 = 0x0000_0009;

const GIC_SPI: u32 = 0;
const GIC_PPI: u32 = 1;
const IRQ_TYPE_LEVEL_HIGH: u32 = 4;
const IRQ_TYPE_EDGE_RISING: u32 = 1;
const IRQ_TYPE_LEVEL_LOW: u32 = 8;

const PHANDLE_INTC: u32 = 1;
const PHANDLE_CLK: u32 = 2;

#[derive(Debug, Clone)]
pub struct VirtioMmioSlot {
    pub base: u64,
    pub size: u64,
    pub spi_irq: u32,
}

#[derive(Debug, Clone)]
pub struct DtbConfig {
    pub vcpus: u32,
    pub ram_base: u64,
    pub ram_size: u64,
    pub bootargs: String,
    pub initrd_start: Option<u64>,
    pub initrd_end: Option<u64>,
    pub use_gicv3: bool,
    pub virtio_slots: Vec<VirtioMmioSlot>,
}

pub struct FdtBuilder {
    struct_buf: Vec<u8>,
    strings_buf: Vec<u8>,
    strings_map: Vec<(String, u32)>,
}

impl Default for FdtBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl FdtBuilder {
    pub fn new() -> Self {
        Self {
            struct_buf: Vec::with_capacity(4096),
            strings_buf: Vec::with_capacity(1024),
            strings_map: Vec::new(),
        }
    }

    fn align4(&mut self) {
        while self.struct_buf.len() % 4 != 0 {
            self.struct_buf.push(0);
        }
    }

    fn push_u32(&mut self, v: u32) {
        self.struct_buf.extend_from_slice(&v.to_be_bytes());
    }

    fn intern_string(&mut self, name: &str) -> u32 {
        for (k, off) in &self.strings_map {
            if k == name {
                return *off;
            }
        }
        let off = self.strings_buf.len() as u32;
        self.strings_buf.extend_from_slice(name.as_bytes());
        self.strings_buf.push(0);
        self.strings_map.push((name.to_owned(), off));
        off
    }

    pub fn begin_node(&mut self, name: &str) {
        self.push_u32(FDT_BEGIN_NODE);
        self.struct_buf.extend_from_slice(name.as_bytes());
        self.struct_buf.push(0);
        self.align4();
    }

    pub fn end_node(&mut self) {
        self.push_u32(FDT_END_NODE);
    }

    pub fn prop_bytes(&mut self, name: &str, data: &[u8]) {
        let nameoff = self.intern_string(name);
        self.push_u32(FDT_PROP);
        self.push_u32(data.len() as u32);
        self.push_u32(nameoff);
        self.struct_buf.extend_from_slice(data);
        self.align4();
    }

    pub fn prop_empty(&mut self, name: &str) {
        self.prop_bytes(name, &[]);
    }

    pub fn prop_u32(&mut self, name: &str, v: u32) {
        self.prop_bytes(name, &v.to_be_bytes());
    }

    pub fn prop_u64(&mut self, name: &str, v: u64) {
        self.prop_bytes(name, &v.to_be_bytes());
    }

    pub fn prop_u32_array(&mut self, name: &str, vals: &[u32]) {
        let mut bytes = Vec::with_capacity(vals.len() * 4);
        for v in vals {
            bytes.extend_from_slice(&v.to_be_bytes());
        }
        self.prop_bytes(name, &bytes);
    }

    pub fn prop_u64_array(&mut self, name: &str, vals: &[u64]) {
        let mut bytes = Vec::with_capacity(vals.len() * 8);
        for v in vals {
            bytes.extend_from_slice(&v.to_be_bytes());
        }
        self.prop_bytes(name, &bytes);
    }

    pub fn prop_str(&mut self, name: &str, val: &str) {
        let mut bytes = Vec::with_capacity(val.len() + 1);
        bytes.extend_from_slice(val.as_bytes());
        bytes.push(0);
        self.prop_bytes(name, &bytes);
    }

    pub fn prop_str_list(&mut self, name: &str, vals: &[&str]) {
        let mut bytes = Vec::new();
        for v in vals {
            bytes.extend_from_slice(v.as_bytes());
            bytes.push(0);
        }
        self.prop_bytes(name, &bytes);
    }

    pub fn finish(mut self) -> Vec<u8> {
        self.push_u32(FDT_END);

        let header_size: u32 = 40;
        let off_mem_rsvmap: u32 = 40;
        let mem_rsvmap_size: u32 = 16; // single zero terminator entry (u64, u64)
        let off_dt_struct: u32 = off_mem_rsvmap + mem_rsvmap_size;
        let size_dt_struct: u32 = self.struct_buf.len() as u32;
        let off_dt_strings: u32 = off_dt_struct + size_dt_struct;
        let size_dt_strings: u32 = self.strings_buf.len() as u32;
        let totalsize: u32 = off_dt_strings + size_dt_strings;

        let mut out = Vec::with_capacity(totalsize as usize);
        out.extend_from_slice(&FDT_MAGIC.to_be_bytes());
        out.extend_from_slice(&totalsize.to_be_bytes());
        out.extend_from_slice(&off_dt_struct.to_be_bytes());
        out.extend_from_slice(&off_dt_strings.to_be_bytes());
        out.extend_from_slice(&off_mem_rsvmap.to_be_bytes());
        out.extend_from_slice(&FDT_VERSION.to_be_bytes());
        out.extend_from_slice(&FDT_LAST_COMP_VERSION.to_be_bytes());
        out.extend_from_slice(&0u32.to_be_bytes()); // boot_cpuid_phys
        out.extend_from_slice(&size_dt_strings.to_be_bytes());
        out.extend_from_slice(&size_dt_struct.to_be_bytes());

        debug_assert_eq!(out.len(), header_size as usize);
        out.extend_from_slice(&[0u8; 16]); // mem_rsvmap terminator
        out.extend_from_slice(&self.struct_buf);
        out.extend_from_slice(&self.strings_buf);
        debug_assert_eq!(out.len(), totalsize as usize);
        out
    }
}

pub fn build_arm64_virt_dtb(cfg: &DtbConfig) -> Vec<u8> {
    let vcpus = cfg.vcpus.max(1);
    let mut fdt = FdtBuilder::new();

    fdt.begin_node("");
    fdt.prop_str("compatible", "linux,dummy-virt");
    fdt.prop_u32("#address-cells", 2);
    fdt.prop_u32("#size-cells", 2);
    fdt.prop_u32("interrupt-parent", PHANDLE_INTC);

    // /chosen
    fdt.begin_node("chosen");
    fdt.prop_str("bootargs", &cfg.bootargs);
    fdt.prop_str("stdout-path", &format!("/pl011@{PL011_BASE:x}"));
    if let (Some(start), Some(end)) = (cfg.initrd_start, cfg.initrd_end) {
        fdt.prop_u64("linux,initrd-start", start);
        fdt.prop_u64("linux,initrd-end", end);
    }
    fdt.end_node();

    // /memory
    fdt.begin_node(&format!("memory@{:x}", cfg.ram_base));
    fdt.prop_str("device_type", "memory");
    fdt.prop_u64_array("reg", &[cfg.ram_base, cfg.ram_size]);
    fdt.end_node();

    // /cpus
    fdt.begin_node("cpus");
    fdt.prop_u32("#address-cells", 1);
    fdt.prop_u32("#size-cells", 0);
    for cpu in 0..vcpus {
        fdt.begin_node(&format!("cpu@{cpu}"));
        fdt.prop_str("device_type", "cpu");
        fdt.prop_str("compatible", "arm,arm-v8");
        fdt.prop_u32("reg", cpu);
        fdt.prop_str("enable-method", "psci");
        fdt.end_node();
    }
    fdt.end_node();

    // /psci
    fdt.begin_node("psci");
    fdt.prop_str_list("compatible", &["arm,psci-1.0", "arm,psci-0.2"]);
    fdt.prop_str("method", "hvc");
    fdt.end_node();

    // /intc (GICv3 or GICv2)
    fdt.begin_node(&format!("intc@{GIC_DIST_BASE:x}"));
    fdt.prop_u32("#interrupt-cells", 3);
    fdt.prop_u32("#address-cells", 2);
    fdt.prop_u32("#size-cells", 2);
    fdt.prop_empty("interrupt-controller");
    fdt.prop_u32("phandle", PHANDLE_INTC);
    if cfg.use_gicv3 {
        fdt.prop_str("compatible", "arm,gic-v3");
        fdt.prop_u64_array(
            "reg",
            &[
                GIC_DIST_BASE,
                GIC_DIST_SIZE,
                GIC_REDIST_BASE,
                GIC_REDIST_SIZE_PER_CPU * u64::from(vcpus),
            ],
        );
    } else {
        fdt.prop_str("compatible", "arm,cortex-a15-gic");
        fdt.prop_u64_array(
            "reg",
            &[
                GIC_DIST_BASE,
                GIC_DIST_SIZE,
                GIC_V2_CPU_BASE,
                GIC_V2_CPU_SIZE,
            ],
        );
    }
    fdt.end_node();

    // /timer
    fdt.begin_node("timer");
    fdt.prop_str("compatible", "arm,armv8-timer");
    fdt.prop_empty("always-on");
    let timer_flags = IRQ_TYPE_LEVEL_LOW | (0xff << 8);
    fdt.prop_u32_array(
        "interrupts",
        &[
            GIC_PPI, 13, timer_flags, // Secure physical timer
            GIC_PPI, 14, timer_flags, // Non-secure physical timer
            GIC_PPI, 11, timer_flags, // Virtual timer
            GIC_PPI, 10, timer_flags, // Hypervisor timer
        ],
    );
    fdt.end_node();

    // /apb-pclk (24 MHz fixed clock for PL011)
    fdt.begin_node("apb-pclk");
    fdt.prop_str("compatible", "fixed-clock");
    fdt.prop_u32("#clock-cells", 0);
    fdt.prop_u32("clock-frequency", 24_000_000);
    fdt.prop_str("clock-output-names", "clk24mhz");
    fdt.prop_u32("phandle", PHANDLE_CLK);
    fdt.end_node();

    // /pl011 serial console
    fdt.begin_node(&format!("pl011@{PL011_BASE:x}"));
    fdt.prop_str_list("compatible", &["arm,pl011", "arm,primecell"]);
    fdt.prop_u64_array("reg", &[PL011_BASE, PL011_SIZE]);
    fdt.prop_u32_array("interrupts", &[GIC_SPI, PL011_SPI_IRQ, IRQ_TYPE_LEVEL_HIGH]);
    fdt.prop_u32_array("clocks", &[PHANDLE_CLK, PHANDLE_CLK]);
    fdt.prop_str_list("clock-names", &["uartclk", "apb_pclk"]);
    fdt.end_node();

    // /virtio_mmio nodes
    for slot in &cfg.virtio_slots {
        fdt.begin_node(&format!("virtio_mmio@{:x}", slot.base));
        fdt.prop_str("compatible", "virtio,mmio");
        fdt.prop_u64_array("reg", &[slot.base, slot.size]);
        fdt.prop_u32_array(
            "interrupts",
            &[GIC_SPI, slot.spi_irq, IRQ_TYPE_EDGE_RISING],
        );
        fdt.prop_empty("dma-coherent");
        fdt.end_node();
    }

    fdt.end_node();
    fdt.finish()
}

/// Validates basic FDT v17 structure and collects node names for testing/diagnostics.
pub fn parse_node_names(dtb: &[u8]) -> Result<Vec<String>, &'static str> {
    if dtb.len() < 40 {
        return Err("DTB shorter than 40-byte header");
    }
    let rd32 = |off: usize| u32::from_be_bytes(dtb[off..off + 4].try_into().unwrap());
    if rd32(0) != FDT_MAGIC {
        return Err("bad FDT magic");
    }
    let total = rd32(4) as usize;
    if total != dtb.len() {
        return Err("DTB totalsize mismatch");
    }
    let off_struct = rd32(8) as usize;
    let size_struct = rd32(36) as usize;
    let off_strings = rd32(12) as usize;
    let size_strings = rd32(32) as usize;
    if off_struct + size_struct > dtb.len() || off_strings + size_strings > dtb.len() {
        return Err("DTB block out of bounds");
    }

    let mut nodes = Vec::new();
    let mut pos = off_struct;
    let end = off_struct + size_struct;
    while pos + 4 <= end {
        let tok = rd32(pos);
        pos += 4;
        match tok {
            FDT_BEGIN_NODE => {
                let start = pos;
                while pos < end && dtb[pos] != 0 {
                    pos += 1;
                }
                if pos >= end {
                    return Err("unterminated node name");
                }
                let name = String::from_utf8_lossy(&dtb[start..pos]).into_owned();
                nodes.push(name);
                pos = (pos + 1 + 3) & !3;
            }
            FDT_END_NODE => {}
            FDT_PROP => {
                if pos + 8 > end {
                    return Err("truncated prop header");
                }
                let len = rd32(pos) as usize;
                let nameoff = rd32(pos + 4) as usize;
                pos += 8;
                if nameoff >= size_strings || pos + len > end {
                    return Err("prop out of bounds");
                }
                pos = (pos + len + 3) & !3;
            }
            FDT_END => return Ok(nodes),
            _ => return Err("unknown FDT token"),
        }
    }
    Err("missing FDT_END")
}
