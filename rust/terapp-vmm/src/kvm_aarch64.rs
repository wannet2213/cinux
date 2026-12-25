use crate::{VmmConfig, VmmError};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Arc;

#[cfg(all(any(target_os = "linux", target_os = "android"), target_arch = "aarch64"))]
mod imp {
    use super::*;
    use crate::boot::{
        compute_boot_layout, Arm64KernelHeader, GIC_DIST_BASE, GIC_REDIST_BASE, GIC_V2_CPU_BASE,
        PL011_BASE, PL011_SIZE, PL011_SPI_IRQ, VIRTIO_MMIO_BASE, VIRTIO_MMIO_FIRST_SPI,
        VIRTIO_MMIO_STRIDE,
    };
    use crate::fdt::{build_arm64_virt_dtb, DtbConfig, VirtioMmioSlot};
    use crate::pl011::Pl011;
    use crate::virtio::blk::VirtioBlk;
    use crate::virtio::net::VirtioNet;
    use crate::virtio::rng::VirtioRng;
    use crate::virtio::{GuestMemory, VirtioMmioTransport};
    use std::fs::{File, OpenOptions};
    use std::io::Read;
    use std::os::unix::io::{AsRawFd, FromRawFd, OwnedFd};
    use std::ptr;
    use std::sync::atomic::Ordering;

    const KVMIO: u64 = 0xAE;
    const _IOC_NRBITS: u32 = 8;
    const _IOC_TYPEBITS: u32 = 8;
    const _IOC_SIZEBITS: u32 = 14;
    const _IOC_NRSHIFT: u32 = 0;
    const _IOC_TYPESHIFT: u32 = _IOC_NRSHIFT + _IOC_NRBITS;
    const _IOC_SIZESHIFT: u32 = _IOC_TYPESHIFT + _IOC_TYPEBITS;
    const _IOC_DIRSHIFT: u32 = _IOC_SIZESHIFT + _IOC_SIZEBITS;
    const _IOC_NONE: u64 = 0;
    const _IOC_WRITE: u64 = 1;
    const _IOC_READ: u64 = 2;

    const fn ioc(dir: u64, ty: u64, nr: u64, size: usize) -> u64 {
        (dir << _IOC_DIRSHIFT)
            | (ty << _IOC_TYPESHIFT)
            | (nr << _IOC_NRSHIFT)
            | ((size as u64) << _IOC_SIZESHIFT)
    }

    const fn kvm_io(nr: u64) -> u64 {
        ioc(_IOC_NONE, KVMIO, nr, 0)
    }
    const fn kvm_iow<T>(nr: u64) -> u64 {
        ioc(_IOC_WRITE, KVMIO, nr, std::mem::size_of::<T>())
    }
    const fn kvm_ior<T>(nr: u64) -> u64 {
        ioc(_IOC_READ, KVMIO, nr, std::mem::size_of::<T>())
    }
    const fn kvm_iowr<T>(nr: u64) -> u64 {
        ioc(_IOC_READ | _IOC_WRITE, KVMIO, nr, std::mem::size_of::<T>())
    }

    const KVM_GET_API_VERSION: u64 = kvm_io(0x00);
    const KVM_CREATE_VM: u64 = kvm_io(0x01);
    const KVM_GET_VCPU_MMAP_SIZE: u64 = kvm_io(0x04);
    const KVM_CREATE_VCPU: u64 = kvm_io(0x41);
    const KVM_SET_USER_MEMORY_REGION: u64 = kvm_iow::<KvmUserspaceMemoryRegion>(0x46);
    const KVM_IRQ_LINE: u64 = kvm_iow::<KvmIrqLevel>(0x61);
    const KVM_RUN: u64 = kvm_io(0x80);
    const KVM_SET_ONE_REG: u64 = kvm_iow::<KvmOneReg>(0xAC);
    const KVM_ARM_VCPU_INIT: u64 = kvm_iow::<KvmVcpuInit>(0xAE);
    const KVM_ARM_PREFERRED_TARGET: u64 = kvm_ior::<KvmVcpuInit>(0xAF);
    const KVM_CREATE_DEVICE: u64 = kvm_iowr::<KvmCreateDevice>(0xE0);
    const KVM_SET_DEVICE_ATTR: u64 = kvm_iow::<KvmDeviceAttr>(0xE1);

    const KVM_DEV_TYPE_ARM_VGIC_V2: u32 = 5;
    const KVM_DEV_TYPE_ARM_VGIC_V3: u32 = 7;
    const KVM_DEV_ARM_VGIC_GRP_ADDR: u32 = 0;
    const KVM_DEV_ARM_VGIC_GRP_CTRL: u32 = 4;
    const KVM_DEV_ARM_VGIC_CTRL_INIT: u64 = 0;
    const KVM_VGIC_V2_ADDR_TYPE_DIST: u64 = 0;
    const KVM_VGIC_V2_ADDR_TYPE_CPU: u64 = 1;
    const KVM_VGIC_V3_ADDR_TYPE_DIST: u64 = 2;
    const KVM_VGIC_V3_ADDR_TYPE_REDIST: u64 = 3;

    const KVM_EXIT_UNKNOWN: u32 = 0;
    const KVM_EXIT_MMIO: u32 = 6;
    const KVM_EXIT_SHUTDOWN: u32 = 8;
    const KVM_EXIT_SYSTEM_EVENT: u32 = 24;

    const KVM_REG_ARM64: u64 = 0x6000_0000_0000_0000;
    const KVM_REG_SIZE_U64: u64 = 0x0030_0000_0000_0000;
    const KVM_REG_ARM_CORE: u64 = 0x0010_0000;
    const ARM64_CORE_X0: u64 = KVM_REG_ARM64 | KVM_REG_SIZE_U64 | KVM_REG_ARM_CORE | 0;
    const ARM64_CORE_PC: u64 = KVM_REG_ARM64 | KVM_REG_SIZE_U64 | KVM_REG_ARM_CORE | 64;
    const ARM64_CORE_PSTATE: u64 = KVM_REG_ARM64 | KVM_REG_SIZE_U64 | KVM_REG_ARM_CORE | 66;
    const PSTATE_EL1H_DAIF: u64 = 0x3C5;

    #[repr(C)]
    struct KvmUserspaceMemoryRegion {
        slot: u32,
        flags: u32,
        guest_phys_addr: u64,
        memory_size: u64,
        userspace_addr: u64,
    }

    #[repr(C)]
    struct KvmIrqLevel {
        irq: u32,
        level: u32,
    }

    #[repr(C)]
    struct KvmOneReg {
        id: u64,
        addr: u64,
    }

    #[repr(C)]
    #[derive(Default)]
    struct KvmVcpuInit {
        target: u32,
        features: [u32; 7],
    }

    #[repr(C)]
    struct KvmCreateDevice {
        ty: u32,
        fd: u32,
        flags: u32,
    }

    #[repr(C)]
    struct KvmDeviceAttr {
        flags: u32,
        group: u32,
        attr: u64,
        addr: u64,
    }

    struct MmapGuestMemory {
        base: u64,
        ptr: *mut u8,
        len: usize,
    }

    unsafe impl Send for MmapGuestMemory {}

    impl MmapGuestMemory {
        fn new(base: u64, len: usize) -> Result<Self, VmmError> {
            let ptr = unsafe {
                libc::mmap(
                    ptr::null_mut(),
                    len,
                    libc::PROT_READ | libc::PROT_WRITE,
                    libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
                    -1,
                    0,
                )
            };
            if ptr == libc::MAP_FAILED {
                return Err(VmmError::Io(std::io::Error::last_os_error()));
            }
            Ok(Self {
                base,
                ptr: ptr.cast::<u8>(),
                len,
            })
        }

        fn as_u64_addr(&self) -> u64 {
            self.ptr as usize as u64
        }

        fn check(&self, addr: u64, n: usize) -> Result<usize, VmmError> {
            let off = addr
                .checked_sub(self.base)
                .ok_or_else(|| VmmError::MemoryFault(format!("addr 0x{addr:x} below RAM")))?
                as usize;
            let end = off
                .checked_add(n)
                .ok_or_else(|| VmmError::MemoryFault("overflow".into()))?;
            if end > self.len {
                return Err(VmmError::MemoryFault(format!("addr 0x{addr:x}+{n} OOB")));
            }
            Ok(off)
        }
    }

    impl Drop for MmapGuestMemory {
        fn drop(&mut self) {
            unsafe {
                libc::munmap(self.ptr.cast::<libc::c_void>(), self.len);
            }
        }
    }

    impl GuestMemory for MmapGuestMemory {
        fn read_bytes(&self, addr: u64, dst: &mut [u8]) -> Result<(), VmmError> {
            let off = self.check(addr, dst.len())?;
            unsafe {
                ptr::copy_nonoverlapping(self.ptr.add(off), dst.as_mut_ptr(), dst.len());
            }
            Ok(())
        }

        fn write_bytes(&mut self, addr: u64, src: &[u8]) -> Result<(), VmmError> {
            let off = self.check(addr, src.len())?;
            unsafe {
                ptr::copy_nonoverlapping(src.as_ptr(), self.ptr.add(off), src.len());
            }
            Ok(())
        }
    }

    fn set_spi_irq(vm_fd: &OwnedFd, spi: u32, level: bool) {
        // KVM_ARM_IRQ_TYPE_SPI = 1 << 24; INTID = spi + 32
        let irq = KvmIrqLevel {
            irq: (1u32 << 24) | (spi + 32),
            level: u32::from(level),
        };
        unsafe {
            libc::ioctl(vm_fd.as_raw_fd(), KVM_IRQ_LINE as _, &irq);
        }
    }

    fn init_vgic(vm_fd: &OwnedFd) -> Result<(OwnedFd, bool), VmmError> {
        let mut dev = KvmCreateDevice {
            ty: KVM_DEV_TYPE_ARM_VGIC_V3,
            fd: 0,
            flags: 0,
        };
        let mut use_gicv3 = true;
        let rc = unsafe { libc::ioctl(vm_fd.as_raw_fd(), KVM_CREATE_DEVICE as _, &mut dev) };
        if rc < 0 {
            use_gicv3 = false;
            dev = KvmCreateDevice {
                ty: KVM_DEV_TYPE_ARM_VGIC_V2,
                fd: 0,
                flags: 0,
            };
            let rc2 = unsafe { libc::ioctl(vm_fd.as_raw_fd(), KVM_CREATE_DEVICE as _, &mut dev) };
            if rc2 < 0 {
                return Err(VmmError::Kvm(format!(
                    "failed to create vGICv3 or vGICv2: {}",
                    std::io::Error::last_os_error()
                )));
            }
        }
        let gic_fd = unsafe { OwnedFd::from_raw_fd(dev.fd as i32) };

        let set_addr = |attr: u64, val: u64| -> Result<(), VmmError> {
            let da = KvmDeviceAttr {
                flags: 0,
                group: KVM_DEV_ARM_VGIC_GRP_ADDR,
                attr,
                addr: (&val as *const u64) as usize as u64,
            };
            let r = unsafe { libc::ioctl(gic_fd.as_raw_fd(), KVM_SET_DEVICE_ATTR as _, &da) };
            if r < 0 {
                return Err(VmmError::Kvm(format!(
                    "vGIC set_addr attr={attr} failed: {}",
                    std::io::Error::last_os_error()
                )));
            }
            Ok(())
        };

        if use_gicv3 {
            set_addr(KVM_VGIC_V3_ADDR_TYPE_DIST, GIC_DIST_BASE)?;
            set_addr(KVM_VGIC_V3_ADDR_TYPE_REDIST, GIC_REDIST_BASE)?;
        } else {
            set_addr(KVM_VGIC_V2_ADDR_TYPE_DIST, GIC_DIST_BASE)?;
            set_addr(KVM_VGIC_V2_ADDR_TYPE_CPU, GIC_V2_CPU_BASE)?;
        }

        let init = KvmDeviceAttr {
            flags: 0,
            group: KVM_DEV_ARM_VGIC_GRP_CTRL,
            attr: KVM_DEV_ARM_VGIC_CTRL_INIT,
            addr: 0,
        };
        let r = unsafe { libc::ioctl(gic_fd.as_raw_fd(), KVM_SET_DEVICE_ATTR as _, &init) };
        if r < 0 {
            return Err(VmmError::Kvm(format!(
                "vGIC init failed: {}",
                std::io::Error::last_os_error()
            )));
        }

        Ok((gic_fd, use_gicv3))
    }

    fn set_one_reg(vcpu_fd: &OwnedFd, id: u64, val: u64) -> Result<(), VmmError> {
        let reg = KvmOneReg {
            id,
            addr: (&val as *const u64) as usize as u64,
        };
        let r = unsafe { libc::ioctl(vcpu_fd.as_raw_fd(), KVM_SET_ONE_REG as _, &reg) };
        if r < 0 {
            return Err(VmmError::Kvm(format!(
                "KVM_SET_ONE_REG(0x{id:x}) failed: {}",
                std::io::Error::last_os_error()
            )));
        }
        Ok(())
    }

    pub fn run_kvm_vmm(
        cfg: VmmConfig,
        tx_out: Sender<Vec<u8>>,
        rx_in: Receiver<Vec<u8>>,
        stop_flag: Arc<AtomicBool>,
    ) -> Result<(), VmmError> {
        let kvm_file = OpenOptions::new()
            .read(true)
            .write(true)
            .open("/dev/kvm")
            .map_err(|e| VmmError::Kvm(format!("cannot open /dev/kvm: {e}")))?;

        let api_ver = unsafe { libc::ioctl(kvm_file.as_raw_fd(), KVM_GET_API_VERSION as _) };
        if api_ver != 12 {
            return Err(VmmError::Kvm(format!("unexpected KVM API version: {api_ver}")));
        }

        let vm_raw = unsafe { libc::ioctl(kvm_file.as_raw_fd(), KVM_CREATE_VM as _, 0) };
        if vm_raw < 0 {
            return Err(VmmError::Kvm(format!(
                "KVM_CREATE_VM failed: {}",
                std::io::Error::last_os_error()
            )));
        }
        let vm_fd = unsafe { OwnedFd::from_raw_fd(vm_raw) };

        let ram_bytes = (cfg.memory_mb as usize) * 1024 * 1024;
        let mut guest_mem = MmapGuestMemory::new(crate::boot::RAM_BASE, ram_bytes)?;

        let mem_region = KvmUserspaceMemoryRegion {
            slot: 0,
            flags: 0,
            guest_phys_addr: crate::boot::RAM_BASE,
            memory_size: ram_bytes as u64,
            userspace_addr: guest_mem.as_u64_addr(),
        };
        let rc = unsafe {
            libc::ioctl(
                vm_fd.as_raw_fd(),
                KVM_SET_USER_MEMORY_REGION as _,
                &mem_region,
            )
        };
        if rc < 0 {
            return Err(VmmError::Kvm(format!(
                "KVM_SET_USER_MEMORY_REGION failed: {}",
                std::io::Error::last_os_error()
            )));
        }

        // Load kernel Image
        let mut kernel_bytes = Vec::new();
        File::open(&cfg.kernel_path)?.read_to_end(&mut kernel_bytes)?;
        let header = Arm64KernelHeader::parse(&kernel_bytes)?;

        let initrd_bytes = if let Some(path) = &cfg.initrd_path {
            let mut b = Vec::new();
            File::open(path)?.read_to_end(&mut b)?;
            b
        } else {
            Vec::new()
        };

        let kernel_span = header.image_size.max(kernel_bytes.len() as u64);
        let layout = compute_boot_layout(
            ram_bytes as u64,
            header.text_offset,
            kernel_span,
            initrd_bytes.len() as u64,
        )?;
        guest_mem.write_bytes(layout.kernel_addr, &kernel_bytes)?;
        if let Some(initrd_addr) = layout.initrd_addr {
            guest_mem.write_bytes(initrd_addr, &initrd_bytes)?;
        }

        // Create vGIC and vCPU 0
        let (_gic_fd, use_gicv3) = init_vgic(&vm_fd)?;
        let vcpu_raw = unsafe { libc::ioctl(vm_fd.as_raw_fd(), KVM_CREATE_VCPU as _, 0) };
        if vcpu_raw < 0 {
            return Err(VmmError::Kvm(format!(
                "KVM_CREATE_VCPU failed: {}",
                std::io::Error::last_os_error()
            )));
        }
        let vcpu_fd = unsafe { OwnedFd::from_raw_fd(vcpu_raw) };

        let mut target = KvmVcpuInit::default();
        let rc = unsafe {
            libc::ioctl(vm_fd.as_raw_fd(), KVM_ARM_PREFERRED_TARGET as _, &mut target)
        };
        if rc < 0 {
            return Err(VmmError::Kvm(format!(
                "KVM_ARM_PREFERRED_TARGET failed: {}",
                std::io::Error::last_os_error()
            )));
        }
        let rc = unsafe { libc::ioctl(vcpu_fd.as_raw_fd(), KVM_ARM_VCPU_INIT as _, &target) };
        if rc < 0 {
            return Err(VmmError::Kvm(format!(
                "KVM_ARM_VCPU_INIT failed: {}",
                std::io::Error::last_os_error()
            )));
        }

        // Build virtio devices
        let mut virtio_devs: Vec<(u64, u32, VirtioMmioTransport)> = Vec::new();
        let mut virtio_slots = Vec::new();
        let mut push_dev = |dev: Box<dyn crate::virtio::VirtioDevice>| {
            let idx = virtio_devs.len() as u64;
            let base = VIRTIO_MMIO_BASE + idx * VIRTIO_MMIO_STRIDE;
            let spi = VIRTIO_MMIO_FIRST_SPI + idx as u32;
            virtio_slots.push(VirtioMmioSlot {
                base,
                size: VIRTIO_MMIO_STRIDE,
                spi_irq: spi,
            });
            virtio_devs.push((base, spi, VirtioMmioTransport::new(dev)));
        };

        if let Some(disk_path) = &cfg.disk_path {
            let f = OpenOptions::new().read(true).write(true).open(disk_path)?;
            push_dev(Box::new(VirtioBlk::new(f, "terapp-disk0")?));
        }
        push_dev(Box::new(VirtioRng::new()));
        push_dev(Box::new(VirtioNet::default()));

        let dtb = build_arm64_virt_dtb(&DtbConfig {
            vcpus: 1,
            ram_base: layout.ram_base,
            ram_size: layout.ram_size,
            bootargs: cfg.cmdline.clone(),
            initrd_start: layout.initrd_addr,
            initrd_end: layout.initrd_addr.map(|a| a + layout.initrd_size),
            use_gicv3,
            virtio_slots,
        });
        guest_mem.write_bytes(layout.dtb_addr, &dtb)?;

        // Initial ARM64 Linux boot register contract: X0 = DTB, PC = kernel, PSTATE = EL1h
        set_one_reg(&vcpu_fd, ARM64_CORE_X0, layout.dtb_addr)?;
        set_one_reg(&vcpu_fd, ARM64_CORE_PC, layout.kernel_addr)?;
        set_one_reg(&vcpu_fd, ARM64_CORE_PSTATE, PSTATE_EL1H_DAIF)?;

        let mmap_size =
            unsafe { libc::ioctl(kvm_file.as_raw_fd(), KVM_GET_VCPU_MMAP_SIZE as _) } as usize;
        if mmap_size < 128 {
            return Err(VmmError::Kvm("invalid KVM_GET_VCPU_MMAP_SIZE".into()));
        }
        let kvm_run_ptr = unsafe {
            libc::mmap(
                ptr::null_mut(),
                mmap_size,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                vcpu_fd.as_raw_fd(),
                0,
            )
        };
        if kvm_run_ptr == libc::MAP_FAILED {
            return Err(VmmError::Io(std::io::Error::last_os_error()));
        }
        let run_base = kvm_run_ptr.cast::<u8>();

        let mut pl011 = Pl011::new(Some(tx_out.clone()));
        let _ = tx_out.send(
            format!(
                "[terapp-vmm] KVM booted ARM64 kernel @ 0x{:x}, DTB @ 0x{:x} ({} MiB RAM, GICv{})\r\n",
                layout.kernel_addr,
                layout.dtb_addr,
                cfg.memory_mb,
                if use_gicv3 { 3 } else { 2 }
            )
            .into_bytes(),
        );

        while !stop_flag.load(Ordering::Relaxed) {
            while let Ok(bytes) = rx_in.try_recv() {
                pl011.enqueue_rx(&bytes);
                if pl011.irq_pending() {
                    set_spi_irq(&vm_fd, PL011_SPI_IRQ, true);
                }
            }

            let rc = unsafe { libc::ioctl(vcpu_fd.as_raw_fd(), KVM_RUN as _, 0) };
            if rc < 0 {
                let err = std::io::Error::last_os_error();
                if err.raw_os_error() == Some(libc::EINTR) {
                    continue;
                }
                unsafe { libc::munmap(kvm_run_ptr, mmap_size) };
                return Err(VmmError::Kvm(format!("KVM_RUN error: {err}")));
            }

            let exit_reason = unsafe { ptr::read_unaligned(run_base.add(8).cast::<u32>()) };
            match exit_reason {
                KVM_EXIT_MMIO => {
                    let phys_addr = unsafe { ptr::read_unaligned(run_base.add(32).cast::<u64>()) };
                    let data_ptr = unsafe { run_base.add(40) };
                    let len = unsafe { ptr::read_unaligned(run_base.add(48).cast::<u32>()) }
                        .min(8) as usize;
                    let is_write = unsafe { ptr::read_unaligned(run_base.add(52)) } != 0;

                    if (PL011_BASE..PL011_BASE + PL011_SIZE).contains(&phys_addr) {
                        let off = phys_addr - PL011_BASE;
                        if is_write {
                            let mut buf = [0u8; 4];
                            unsafe {
                                ptr::copy_nonoverlapping(
                                    data_ptr,
                                    buf.as_mut_ptr(),
                                    len.min(4),
                                );
                            }
                            pl011.write(off, u32::from_le_bytes(buf));
                        } else {
                            let val = pl011.read(off).to_le_bytes();
                            unsafe {
                                ptr::copy_nonoverlapping(val.as_ptr(), data_ptr, len.min(4));
                            }
                        }
                        set_spi_irq(&vm_fd, PL011_SPI_IRQ, pl011.irq_pending());
                    } else if let Some((base, spi, dev)) = virtio_devs
                        .iter_mut()
                        .find(|(b, _, _)| (phys_addr >= *b) && (phys_addr < *b + VIRTIO_MMIO_STRIDE))
                    {
                        let off = phys_addr - *base;
                        if is_write {
                            let mut buf = [0u8; 4];
                            unsafe {
                                ptr::copy_nonoverlapping(
                                    data_ptr,
                                    buf.as_mut_ptr(),
                                    len.min(4),
                                );
                            }
                            if dev.write(off, u32::from_le_bytes(buf), &mut guest_mem)? {
                                set_spi_irq(&vm_fd, *spi, true);
                                set_spi_irq(&vm_fd, *spi, false);
                            }
                        } else {
                            let mut buf = [0u8; 8];
                            dev.read(off, &mut buf[..len]);
                            unsafe {
                                ptr::copy_nonoverlapping(buf.as_ptr(), data_ptr, len);
                            }
                        }
                    }
                }
                KVM_EXIT_SHUTDOWN | KVM_EXIT_SYSTEM_EVENT => {
                    let _ = tx_out.send(b"\r\n[terapp-vmm] guest requested shutdown.\r\n".to_vec());
                    break;
                }
                KVM_EXIT_UNKNOWN => {
                    let _ = tx_out.send(b"\r\n[terapp-vmm] KVM_EXIT_UNKNOWN.\r\n".to_vec());
                    break;
                }
                _ => {}
            }
        }

        unsafe {
            libc::munmap(kvm_run_ptr, mmap_size);
        }
        Ok(())
    }
}

#[cfg(not(all(any(target_os = "linux", target_os = "android"), target_arch = "aarch64")))]
mod imp {
    use super::*;

    pub fn run_kvm_vmm(
        _cfg: VmmConfig,
        _tx_out: Sender<Vec<u8>>,
        _rx_in: Receiver<Vec<u8>>,
        _stop_flag: Arc<AtomicBool>,
    ) -> Result<(), VmmError> {
        Err(VmmError::UnsupportedArchitecture)
    }
}

pub use imp::run_kvm_vmm;
