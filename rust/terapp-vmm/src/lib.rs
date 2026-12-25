pub mod boot;
pub mod fdt;
pub mod kvm_aarch64;
pub mod pl011;
pub mod virtio;

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Arc;
use thiserror::Error;

pub use kvm_aarch64::run_kvm_vmm;
pub use pl011::Pl011;
pub use virtio::{GuestMemory, VecGuestMemory};

#[derive(Debug, Error)]
pub enum VmmError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid ARM64 kernel image: {0}")]
    InvalidKernelImage(String),
    #[error("invalid VMM configuration: {0}")]
    InvalidConfig(String),
    #[error("guest memory fault: {0}")]
    MemoryFault(String),
    #[error("KVM error: {0}")]
    Kvm(String),
    #[error("direct KVM ARM64 backend is only supported on Linux/Android aarch64")]
    UnsupportedArchitecture,
}

#[derive(Debug, Clone)]
pub struct VmmConfig {
    pub vcpus: u32,
    pub memory_mb: u64,
    pub kernel_path: PathBuf,
    pub initrd_path: Option<PathBuf>,
    pub disk_path: Option<PathBuf>,
    pub cmdline: String,
}

pub struct Arm64KvmVmm;

impl Arm64KvmVmm {
    pub fn run(
        cfg: VmmConfig,
        tx_out: Sender<Vec<u8>>,
        rx_in: Receiver<Vec<u8>>,
        stop_flag: Arc<AtomicBool>,
    ) -> Result<(), VmmError> {
        run_kvm_vmm(cfg, tx_out, rx_in, stop_flag)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boot::{
        compute_boot_layout, Arm64KernelHeader, ARM64_IMAGE_MAGIC, PL011_BASE, RAM_BASE,
        VIRTIO_MMIO_BASE, VIRTIO_MMIO_FIRST_SPI, VIRTIO_MMIO_STRIDE,
    };
    use crate::fdt::{build_arm64_virt_dtb, parse_node_names, DtbConfig, VirtioMmioSlot};
    use crate::virtio::blk::VirtioBlk;
    use crate::virtio::net::{VirtioNet, GATEWAY_IP, GATEWAY_MAC, GUEST_IP, VIRTIO_NET_HDR_LEN};
    use crate::virtio::rng::VirtioRng;
    use crate::virtio::{VirtioMmioTransport, VRING_DESC_F_NEXT, VRING_DESC_F_WRITE};
    use std::io::Write;
    use std::sync::mpsc;

    #[test]
    fn arm64_kernel_header_and_boot_layout() {
        let mut hdr = [0u8; 64];
        hdr[8..16].copy_from_slice(&0x80000u64.to_le_bytes());
        hdr[16..24].copy_from_slice(&(16 * 1024 * 1024u64).to_le_bytes());
        hdr[56..60].copy_from_slice(&ARM64_IMAGE_MAGIC.to_le_bytes());

        let parsed = Arm64KernelHeader::parse(&hdr).unwrap();
        assert_eq!(parsed.text_offset, 0x80000);
        assert!(!parsed.is_big_endian());

        let layout =
            compute_boot_layout(512 * 1024 * 1024, parsed.text_offset, parsed.image_size, 0)
                .unwrap();
        assert_eq!(layout.kernel_addr, RAM_BASE + 0x80000);
        assert!(layout.dtb_addr > layout.kernel_addr);
        assert_eq!(layout.dtb_addr % 0x20_0000, 0);
    }

    #[test]
    fn dtb_builder_emits_valid_arm64_virt_tree() {
        let dtb = build_arm64_virt_dtb(&DtbConfig {
            vcpus: 2,
            ram_base: RAM_BASE,
            ram_size: 512 * 1024 * 1024,
            bootargs: "console=ttyAMA0 root=/dev/vda rw".into(),
            initrd_start: None,
            initrd_end: None,
            use_gicv3: true,
            virtio_slots: vec![VirtioMmioSlot {
                base: VIRTIO_MMIO_BASE,
                size: VIRTIO_MMIO_STRIDE,
                spi_irq: VIRTIO_MMIO_FIRST_SPI,
            }],
        });
        let nodes = parse_node_names(&dtb).unwrap();
        assert!(nodes.contains(&"chosen".into()));
        assert!(nodes.contains(&"cpus".into()));
        assert!(nodes.contains(&"cpu@0".into()));
        assert!(nodes.contains(&"cpu@1".into()));
        assert!(nodes.contains(&format!("pl011@{PL011_BASE:x}")));
        assert!(nodes.contains(&format!("virtio_mmio@{VIRTIO_MMIO_BASE:x}")));
    }

    #[test]
    fn pl011_tx_rx_and_primecell_id() {
        let (tx, rx) = mpsc::channel();
        let mut uart = Pl011::new(Some(tx));
        assert_eq!(uart.read(0xFE0), 0x11);
        assert_eq!(uart.read(0xFFC), 0xB1);
        uart.write(0x038, 1 << 4); // enable RX irq
        uart.enqueue_rx(b"hi");
        assert!(uart.irq_pending());
        assert_eq!(uart.read(0x000) as u8, b'h');
        assert_eq!(uart.read(0x000) as u8, b'i');
        assert!(!uart.irq_pending());
        uart.write(0x000, u32::from(b'Z'));
        assert_eq!(rx.recv().unwrap(), vec![b'Z']);
    }

    fn setup_queue(transport: &mut VirtioMmioTransport, mem: &mut VecGuestMemory, qidx: u32, desc: u64, drv: u64, dev: u64) {
        transport.write(0x030, qidx, mem).unwrap();
        transport.write(0x038, 16, mem).unwrap();
        transport.write(0x080, desc as u32, mem).unwrap();
        transport.write(0x084, (desc >> 32) as u32, mem).unwrap();
        transport.write(0x090, drv as u32, mem).unwrap();
        transport.write(0x094, (drv >> 32) as u32, mem).unwrap();
        transport.write(0x0A0, dev as u32, mem).unwrap();
        transport.write(0x0A4, (dev >> 32) as u32, mem).unwrap();
        transport.write(0x044, 1, mem).unwrap();
    }

    fn write_desc(mem: &mut VecGuestMemory, desc_base: u64, idx: u64, addr: u64, len: u32, flags: u16, next: u16) {
        let off = desc_base + idx * 16;
        mem.write_bytes(off, &addr.to_le_bytes()).unwrap();
        mem.write_u32(off + 8, len).unwrap();
        mem.write_u16(off + 12, flags).unwrap();
        mem.write_u16(off + 14, next).unwrap();
    }

    #[test]
    fn virtio_blk_read_write_roundtrip() {
        let mut tmp = tempfile::tempfile().unwrap();
        tmp.write_all(&vec![0u8; 4096]).unwrap();
        let blk = VirtioBlk::new(tmp, "test-disk").unwrap();
        let mut mmio = VirtioMmioTransport::new(Box::new(blk));
        let mut mem = VecGuestMemory::new(0, 0x10_000);
        setup_queue(&mut mmio, &mut mem, 0, 0x1000, 0x2000, 0x3000);

        // Write sector 1
        let mut hdr = [0u8; 16];
        hdr[0..4].copy_from_slice(&1u32.to_le_bytes()); // OUT
        hdr[8..16].copy_from_slice(&1u64.to_le_bytes()); // sector 1
        mem.write_bytes(0x4000, &hdr).unwrap();
        mem.write_bytes(0x4100, b"Armbian-ARM64-OK").unwrap();
        mem.write_bytes(0x4400, &[0xFF]).unwrap();

        write_desc(&mut mem, 0x1000, 0, 0x4000, 16, VRING_DESC_F_NEXT, 1);
        write_desc(&mut mem, 0x1000, 1, 0x4100, 16, VRING_DESC_F_NEXT, 2);
        write_desc(&mut mem, 0x1000, 2, 0x4400, 1, VRING_DESC_F_WRITE, 0);
        mem.write_u16(0x2004, 0).unwrap();
        mem.write_u16(0x2002, 1).unwrap();
        assert!(mmio.write(0x050, 0, &mut mem).unwrap());
        let mut status = [0xFFu8];
        mem.read_bytes(0x4400, &mut status).unwrap();
        assert_eq!(status[0], 0);

        // Read back sector 1
        hdr[0..4].copy_from_slice(&0u32.to_le_bytes()); // IN
        mem.write_bytes(0x5000, &hdr).unwrap();
        mem.write_bytes(0x5400, &[0xFF]).unwrap();
        write_desc(&mut mem, 0x1000, 0, 0x5000, 16, VRING_DESC_F_NEXT, 1);
        write_desc(&mut mem, 0x1000, 1, 0x5100, 16, VRING_DESC_F_NEXT | VRING_DESC_F_WRITE, 2);
        write_desc(&mut mem, 0x1000, 2, 0x5400, 1, VRING_DESC_F_WRITE, 0);
        mem.write_u16(0x2006, 0).unwrap();
        mem.write_u16(0x2002, 2).unwrap();
        assert!(mmio.write(0x050, 0, &mut mem).unwrap());

        let mut out = [0u8; 16];
        mem.read_bytes(0x5100, &mut out).unwrap();
        assert_eq!(&out, b"Armbian-ARM64-OK");
    }

    #[test]
    fn virtio_rng_fills_guest_buffer() {
        let mut mmio = VirtioMmioTransport::new(Box::new(VirtioRng::new()));
        let mut mem = VecGuestMemory::new(0, 0x10_000);
        setup_queue(&mut mmio, &mut mem, 0, 0x1000, 0x2000, 0x3000);
        write_desc(&mut mem, 0x1000, 0, 0x4000, 32, VRING_DESC_F_WRITE, 0);
        mem.write_u16(0x2004, 0).unwrap();
        mem.write_u16(0x2002, 1).unwrap();
        assert!(mmio.write(0x050, 0, &mut mem).unwrap());
        let mut buf = [0u8; 32];
        mem.read_bytes(0x4000, &mut buf).unwrap();
        assert!(buf.iter().any(|&b| b != 0));
    }

    #[test]
    fn virtio_net_arp_and_icmp_echo_reply() {
        let mut net = VirtioNet::default();
        // ARP request for gateway 10.0.2.2
        let mut arp = vec![0u8; 42];
        arp[0..6].fill(0xFF);
        arp[6..12].copy_from_slice(&[0x52, 0x54, 0x00, 0x12, 0x34, 0x56]);
        arp[12..14].copy_from_slice(&0x0806u16.to_be_bytes());
        arp[14..16].copy_from_slice(&1u16.to_be_bytes());
        arp[16..18].copy_from_slice(&0x0800u16.to_be_bytes());
        arp[18] = 6;
        arp[19] = 4;
        arp[20..22].copy_from_slice(&1u16.to_be_bytes()); // request
        arp[22..28].copy_from_slice(&[0x52, 0x54, 0x00, 0x12, 0x34, 0x56]);
        arp[28..32].copy_from_slice(&GUEST_IP);
        arp[38..42].copy_from_slice(&GATEWAY_IP);

        net.handle_tx_frame(&arp);
        let reply = net.pop_rx_frame().unwrap();
        assert_eq!(&reply[6..12], &GATEWAY_MAC);
        assert_eq!(u16::from_be_bytes([reply[20], reply[21]]), 2);

        // ICMP echo request
        let mut ping = vec![0u8; 14 + 20 + 8];
        ping[0..6].copy_from_slice(&GATEWAY_MAC);
        ping[6..12].copy_from_slice(&[0x52, 0x54, 0x00, 0x12, 0x34, 0x56]);
        ping[12..14].copy_from_slice(&0x0800u16.to_be_bytes());
        ping[14] = 0x45;
        ping[23] = 1; // ICMP
        ping[26..30].copy_from_slice(&GUEST_IP);
        ping[30..34].copy_from_slice(&GATEWAY_IP);
        ping[34] = 8; // Echo Request
        net.handle_tx_frame(&ping);
        let pong = net.pop_rx_frame().unwrap();
        assert_eq!(pong[34], 0); // Echo Reply

        // Deliver via VirtIO RX queue
        let mut mmio = VirtioMmioTransport::new(Box::new(net));
        let mut mem = VecGuestMemory::new(0, 0x10_000);
        // Re-inject ARP frame via TX queue
        setup_queue(&mut mmio, &mut mem, 0, 0x1000, 0x2000, 0x3000);
        setup_queue(&mut mmio, &mut mem, 1, 0x4000, 0x5000, 0x6000);
        let mut tx_pkt = vec![0u8; VIRTIO_NET_HDR_LEN + arp.len()];
        tx_pkt[VIRTIO_NET_HDR_LEN..].copy_from_slice(&arp);
        mem.write_bytes(0x7000, &tx_pkt).unwrap();
        write_desc(&mut mem, 0x4000, 0, 0x7000, tx_pkt.len() as u32, 0, 0);
        mem.write_u16(0x5004, 0).unwrap();
        mem.write_u16(0x5002, 1).unwrap();
        mmio.write(0x050, 1, &mut mem).unwrap();

        write_desc(&mut mem, 0x1000, 0, 0x8000, 256, VRING_DESC_F_WRITE, 0);
        mem.write_u16(0x2004, 0).unwrap();
        mem.write_u16(0x2002, 1).unwrap();
        assert!(mmio.write(0x050, 0, &mut mem).unwrap());
        let mut rx_eth = [0u8; 42];
        mem.read_bytes(0x8000 + VIRTIO_NET_HDR_LEN as u64, &mut rx_eth).unwrap();
        assert_eq!(u16::from_be_bytes([rx_eth[20], rx_eth[21]]), 2);
    }
}
