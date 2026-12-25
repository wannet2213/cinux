pub mod backend;
pub mod config;
pub mod disk;
pub mod probe;
pub mod session;

pub use config::{
    build_umnet_fwd_spec, builtin_distro_catalog, default_port_forwards, normalize_port_forwards,
    parse_port_forward_rules, BackendKind, DistroCatalogEntry, PortForwardRule, VmProfile,
};
pub use probe::{DeviceProbe, ProbeInput};
pub use session::{ActiveStateSnapshot, StartVmResponse, TerAppRuntime};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::qemu::build_qemu_args;
    use crate::backend::uml::build_uml_invocation;
    use crate::disk::{create_sparse_disk, extract_gzip_disk, inspect_disk};
    use flate2::write::GzEncoder;
    use flate2::Compression;
    use std::io::{Seek, SeekFrom, Write};
    use std::time::Duration;

    fn test_probe_input(dir: &str) -> ProbeInput {
        ProbeInput {
            native_lib_dir: dir.into(),
            sdk_int: 36,
            device_model: "TestPhone-ARM64".into(),
            avf_available: false,
            avf_perm_granted: false,
            avf_reason: "test mode".into(),
        }
    }

    #[test]
    fn sparse_disk_creation_and_ext4_detection() {
        let dir = tempfile::tempdir().unwrap();
        let disk = dir.path().join("test.raw");
        let info = create_sparse_disk(&disk, 32).unwrap();
        assert!(info.exists);
        assert_eq!(info.size_mb, 32);
        assert_eq!(info.format, "Empty/Sparse");

        let mut f = std::fs::OpenOptions::new().write(true).open(&disk).unwrap();
        f.seek(SeekFrom::Start(1024 + 0x38)).unwrap();
        f.write_all(&0xEF53u16.to_le_bytes()).unwrap();
        drop(f);

        let info2 = inspect_disk(&disk);
        assert_eq!(info2.format, "ext4");
    }

    #[test]
    fn gzip_disk_extraction_detects_ext4() {
        let dir = tempfile::tempdir().unwrap();
        let gz_path = dir.path().join("rootfs.ext4.gz");
        let out_path = dir.path().join("rootfs.ext4");

        let mut raw = vec![0u8; 4096];
        raw[1024 + 0x38..1024 + 0x3A].copy_from_slice(&0xEF53u16.to_le_bytes());

        let file = std::fs::File::create(&gz_path).unwrap();
        let mut enc = GzEncoder::new(file, Compression::fast());
        enc.write_all(&raw).unwrap();
        enc.finish().unwrap();

        let info = extract_gzip_disk(&gz_path, &out_path).unwrap();
        assert!(info.exists);
        assert_eq!(info.format, "ext4");
        assert_eq!(info.size_bytes, 4096);
    }

    #[test]
    fn uml_invocation_initramfs_and_ext4_with_umnet() {
        let dir = tempfile::tempdir().unwrap();
        let lib_dir = dir.path().join("libs");
        let data_dir = dir.path().join("data");
        std::fs::create_dir_all(&lib_dir).unwrap();
        std::fs::create_dir_all(&data_dir).unwrap();

        for name in [
            "libuml_kernel.so",
            "libuml_stub.so",
            "libuml_umnet.so",
            "libuml_passt.so",
        ] {
            std::fs::write(lib_dir.join(name), b"stub").unwrap();
        }
        let initrd = data_dir.join("initramfs.cpio.gz");
        std::fs::write(&initrd, b"gz").unwrap();

        // Initramfs mode (offline)
        let alpine = VmProfile {
            id: "alpine-uml-instant".into(),
            name: "Alpine".into(),
            distro_id: "alpine-uml-instant".into(),
            backend: BackendKind::UmlArm64,
            vcpus: 1,
            memory_mb: 512,
            disk_size_mb: 0,
            disk_path: String::new(),
            kernel_path: None,
            initrd_path: Some(initrd.to_string_lossy().into_owned()),
            cmdline: "rdinit=/bin/sh".into(),
            net_enabled: false,
            port_forwards: default_port_forwards(),
            lan_expose: false,
            created_at_epoch: 0,
            status: "stopped".into(),
        };
        let (prog, args, envs) = build_uml_invocation(
            &alpine,
            &lib_dir.to_string_lossy(),
            &data_dir.to_string_lossy(),
        )
        .unwrap();
        assert!(prog.ends_with("libuml_kernel.so"));
        assert!(args.iter().any(|a| a.starts_with("initrd=")));
        assert!(args.contains(&"rdinit=/bin/sh".to_string()));
        assert!(args.iter().any(|a| a.starts_with("stub_exe=")));
        assert!(args.contains(&"con0=fd:0,fd:1".to_string()));
        assert!(envs.iter().any(|(k, _)| k == "TMPDIR"));

        // ext4 + umnet/passt mode
        let ext4 = data_dir.join("debian.ext4");
        let mut raw = vec![0u8; 4096];
        raw[1024 + 0x38..1024 + 0x3A].copy_from_slice(&0xEF53u16.to_le_bytes());
        std::fs::write(&ext4, raw).unwrap();

        let deb = VmProfile {
            id: "deb".into(),
            name: "Debian".into(),
            distro_id: "debian-12-uml-docker".into(),
            backend: BackendKind::UmlArm64,
            vcpus: 1,
            memory_mb: 1024,
            disk_size_mb: 2048,
            disk_path: ext4.to_string_lossy().into_owned(),
            kernel_path: None,
            initrd_path: None,
            cmdline: "init=/umarm-init".into(),
            net_enabled: true,
            port_forwards: default_port_forwards(),
            lan_expose: false,
            created_at_epoch: 0,
            status: "stopped".into(),
        };
        let (prog2, args2, _) = build_uml_invocation(
            &deb,
            &lib_dir.to_string_lossy(),
            &data_dir.to_string_lossy(),
        )
        .unwrap();
        assert!(prog2.ends_with("libuml_umnet.so"));
        assert!(args2.contains(&"--passt".to_string()));
        assert!(args2.contains(&"root=/dev/ubda".to_string()));
        assert!(args2.contains(&"init=/umarm-init".to_string()));
    }

    #[test]
    fn qemu_argv_generation() {
        let vm = VmProfile {
            id: "vm1".into(),
            name: "Armbian".into(),
            distro_id: "armbian-bookworm-minimal".into(),
            backend: BackendKind::Auto,
            vcpus: 2,
            memory_mb: 1024,
            disk_size_mb: 4096,
            disk_path: "/data/disk.raw".into(),
            kernel_path: Some("/data/Image".into()),
            initrd_path: None,
            cmdline: "console=ttyAMA0 root=/dev/vda1 rw".into(),
            net_enabled: true,
            port_forwards: "3000,8080:80".into(),
            lan_expose: false,
            created_at_epoch: 0,
            status: "stopped".into(),
        };
        let qemu_args = build_qemu_args(&vm);
        assert!(qemu_args.contains(&"virt".to_string()));
        assert!(qemu_args.contains(&"/data/Image".to_string()));
        assert!(qemu_args.contains(&"file=/data/disk.raw,format=raw,if=virtio".to_string()));
        assert!(qemu_args.iter().any(|a| {
            a.contains("hostfwd=tcp:127.0.0.1:3000-:3000")
                && a.contains("hostfwd=tcp:127.0.0.1:8080-:80")
        }));
    }

    #[test]
    fn runtime_diag_shell_and_vm_persistence() {
        let dir = tempfile::tempdir().unwrap();
        let initrd = dir.path().join("initramfs.cpio.gz");
        std::fs::write(&initrd, b"dummy").unwrap();
        let rt = TerAppRuntime::init(
            dir.path().to_path_buf(),
            test_probe_input("/nonexistent"),
            Some(initrd.to_string_lossy().into_owned()),
        );
        assert!(rt.list_vms().iter().any(|v| v.id == "alpine-uml-instant"));

        let created = rt
            .create_vm(
                "Debian Test",
                "debian-12-nocloud-arm64",
                BackendKind::Auto,
                2,
                512,
                64,
            )
            .unwrap();
        assert_eq!(created.memory_mb, 512);

        let reloaded = VmProfile::load_all(dir.path());
        assert!(reloaded.iter().any(|v| v.id == created.id));

        rt.write_input(b"dtb-check\r");
        std::thread::sleep(Duration::from_millis(80));
        let txt = rt.visible_text();
        assert!(txt.contains("DTB OK"), "expected DTB OK in:\n{txt}");

        let snap = rt.poll_snapshot(0);
        assert!(snap.is_some());
    }

    #[test]
    fn gpt_raw_image_auto_migrates_and_boots_ubda1() {
        let dir = tempfile::tempdir().unwrap();
        let lib_dir = dir.path().join("libs");
        let dl_dir = dir.path().join("downloads");
        std::fs::create_dir_all(&lib_dir).unwrap();
        std::fs::create_dir_all(&dl_dir).unwrap();
        std::fs::write(lib_dir.join("libuml_kernel.so"), b"stub").unwrap();
        std::fs::write(lib_dir.join("libuml_stub.so"), b"stub").unwrap();

        let raw_path = dl_dir.join("debian-13-nocloud-arm64.raw");
        let f = std::fs::File::create(&raw_path).unwrap();
        f.set_len(16 * 1024 * 1024).unwrap();
        drop(f);
        let mut f = std::fs::OpenOptions::new().write(true).open(&raw_path).unwrap();
        f.seek(SeekFrom::Start(512)).unwrap();
        f.write_all(b"EFI PART").unwrap();
        drop(f);

        let rt = TerAppRuntime::init(
            dir.path().to_path_buf(),
            test_probe_input(&lib_dir.to_string_lossy()),
            None,
        );

        let expected_disk = dir.path().join("disks").join("debian-13-nocloud-arm64.raw");
        assert!(expected_disk.exists(), "raw image should migrate to disks/");
        assert!(!raw_path.exists(), "source file in downloads/ should be moved");

        let vm = rt
            .list_vms()
            .into_iter()
            .find(|v| v.id == "debian-13-nocloud-arm64")
            .expect("auto-registered debian-13 VM profile");
        assert_eq!(vm.disk_path, expected_disk.to_string_lossy());

        let cat = rt
            .distro_catalog()
            .into_iter()
            .find(|c| c.id == "debian-13-nocloud-arm64")
            .unwrap();
        assert!(cat.downloaded);
        assert_eq!(cat.local_path.as_deref(), Some(expected_disk.to_string_lossy().as_ref()));

        let (_, args, _) = build_uml_invocation(
            &vm,
            &lib_dir.to_string_lossy(),
            &dir.path().to_string_lossy(),
        )
        .unwrap();
        assert!(args.contains(&"root=/dev/ubda1".to_string()));
        assert!(args.contains(&"rootwait".to_string()));
        assert!(args.contains(&"init=/bin/bash".to_string()));
    }

    #[test]
    fn port_forward_validation_and_normalization() {
        assert_eq!(normalize_port_forwards("").unwrap(), "");
        assert_eq!(normalize_port_forwards(" , ").unwrap(), "");
        assert_eq!(
            normalize_port_forwards("3000, 8080:80, 3000, 3001-3003, 9000-9002:4000-4002").unwrap(),
            "3000,8080:80,3001-3003,9000-9002:4000-4002"
        );

        let err_low = normalize_port_forwards("80").unwrap_err();
        assert!(err_low.contains("1024") && err_low.contains("8080:80"), "{err_low}");
        assert!(normalize_port_forwards("0").is_err());
        assert!(normalize_port_forwards("8080:0").is_err());
        assert!(normalize_port_forwards("abc").is_err());
        assert!(normalize_port_forwards("3005-3001").is_err());
        assert!(normalize_port_forwards("3000-3002:8080-8081").is_err());
        assert!(normalize_port_forwards("1024-2000").is_err());
        assert!(normalize_port_forwards("8080:80:90").is_err());
    }

    #[test]
    fn uml_invocation_includes_fwd_spec() {
        let dir = tempfile::tempdir().unwrap();
        let lib_dir = dir.path().join("libs");
        let data_dir = dir.path().join("data");
        std::fs::create_dir_all(&lib_dir).unwrap();
        std::fs::create_dir_all(&data_dir).unwrap();
        for name in [
            "libuml_kernel.so",
            "libuml_stub.so",
            "libuml_umnet.so",
            "libuml_passt.so",
        ] {
            std::fs::write(lib_dir.join(name), b"stub").unwrap();
        }
        let ext4 = data_dir.join("debian.ext4");
        let mut raw = vec![0u8; 4096];
        raw[1024 + 0x38..1024 + 0x3A].copy_from_slice(&0xEF53u16.to_le_bytes());
        std::fs::write(&ext4, raw).unwrap();

        let mut vm = VmProfile {
            id: "deb".into(),
            name: "Debian".into(),
            distro_id: "debian-12-uml-docker".into(),
            backend: BackendKind::UmlArm64,
            vcpus: 1,
            memory_mb: 1024,
            disk_size_mb: 2048,
            disk_path: ext4.to_string_lossy().into_owned(),
            kernel_path: None,
            initrd_path: None,
            cmdline: "init=/umarm-init".into(),
            net_enabled: true,
            port_forwards: "3000,5173,8000,8080".into(),
            lan_expose: false,
            created_at_epoch: 0,
            status: "stopped".into(),
        };

        let (_, args_local, _) = build_uml_invocation(
            &vm,
            &lib_dir.to_string_lossy(),
            &data_dir.to_string_lossy(),
        )
        .unwrap();
        let fwd_idx = args_local.iter().position(|a| a == "--fwd").unwrap();
        assert_eq!(args_local[fwd_idx + 1], "127.0.0.1/3000,5173,8000,8080");

        vm.port_forwards = "8080:80".into();
        vm.lan_expose = true;
        let (_, args_lan, _) = build_uml_invocation(
            &vm,
            &lib_dir.to_string_lossy(),
            &data_dir.to_string_lossy(),
        )
        .unwrap();
        let fwd_idx_lan = args_lan.iter().position(|a| a == "--fwd").unwrap();
        assert_eq!(args_lan[fwd_idx_lan + 1], "0.0.0.0/8080:80");

        vm.port_forwards.clear();
        let (_, args_none, _) = build_uml_invocation(
            &vm,
            &lib_dir.to_string_lossy(),
            &data_dir.to_string_lossy(),
        )
        .unwrap();
        assert!(!args_none.iter().any(|a| a == "--fwd"));
    }

    #[test]
    fn vm_profile_backward_compat_deserialization_and_update() {
        let legacy_json = r#"[
          {
            "id": "legacy-vm",
            "name": "Legacy Debian",
            "distro_id": "debian-13-nocloud-arm64",
            "backend": "uml_arm64",
            "vcpus": 1,
            "memory_mb": 1024,
            "disk_size_mb": 3072,
            "disk_path": "/tmp/legacy.raw",
            "kernel_path": null,
            "initrd_path": null,
            "cmdline": "root=/dev/vda1",
            "net_enabled": false,
            "created_at_epoch": 1,
            "status": "stopped"
          }
        ]"#;
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(VmProfile::store_path(dir.path()), legacy_json).unwrap();

        let rt = TerAppRuntime::init(
            dir.path().to_path_buf(),
            test_probe_input("/nonexistent"),
            None,
        );
        let vm = rt
            .list_vms()
            .into_iter()
            .find(|v| v.id == "legacy-vm")
            .expect("legacy vm loaded");
        assert_eq!(vm.port_forwards, default_port_forwards());
        assert!(!vm.lan_expose);

        assert!(rt.set_vm_port_forwards("legacy-vm", "80", false).is_err());

        let updated = rt
            .set_vm_port_forwards("legacy-vm", "3000, 8081:80", true)
            .unwrap();
        assert_eq!(updated.port_forwards, "3000,8081:80");
        assert!(updated.lan_expose);

        let reloaded = VmProfile::load_all(dir.path());
        let persisted = reloaded.iter().find(|v| v.id == "legacy-vm").unwrap();
        assert_eq!(persisted.port_forwards, "3000,8081:80");
        assert!(persisted.lan_expose);
    }

    #[test]
    fn proc_stat_parser_handles_comm_and_extracts_ppid_pgrp() {
        use crate::backend::parse_proc_stat_ppid_pgrp;
        assert_eq!(
            parse_proc_stat_ppid_pgrp("11788 (libuml_kernel.s) S 11785 11788 11788 0 -1"),
            Some((11785, 11788))
        );
        assert_eq!(
            parse_proc_stat_ppid_pgrp("42 (weird (proc) name) R 7 9 9 0"),
            Some((7, 9))
        );
        assert_eq!(parse_proc_stat_ppid_pgrp("broken"), None);
    }

    #[test]
    fn pty_process_stop_kills_setsid_grandchild() {
        use crate::backend::PtyProcess;
        let dir = tempfile::tempdir().unwrap();
        let pid_file = dir.path().join("detached.pid");
        let cmd = format!(
            "setsid sleep 30 >/dev/null 2>&1 & echo $! > '{}'; wait",
            pid_file.display()
        );
        let (tx, _rx) = std::sync::mpsc::channel();
        let mut proc = PtyProcess::spawn(
            "/bin/sh",
            &["-c".into(), cmd],
            &[],
            80,
            24,
            tx,
        )
        .unwrap();

        let mut detached_pid: i32 = 0;
        for _ in 0..40 {
            if let Ok(s) = std::fs::read_to_string(&pid_file) {
                if let Ok(p) = s.trim().parse::<i32>() {
                    detached_pid = p;
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(detached_pid > 0, "detached setsid child did not start");
        assert!(
            std::path::Path::new(&format!("/proc/{detached_pid}")).exists(),
            "detached child should be alive before stop()"
        );

        proc.stop();
        std::thread::sleep(Duration::from_millis(80));
        let still_running = std::fs::read_to_string(format!("/proc/{detached_pid}/stat"))
            .ok()
            .and_then(|s| {
                let idx = s.rfind(')')?;
                s.get(idx + 1..)?.split_whitespace().next().map(str::to_owned)
            })
            .is_some_and(|st| st != "Z");
        assert!(
            !still_running,
            "detached setsid child {detached_pid} should be terminated by PtyProcess::stop()"
        );
    }

    #[test]
    fn uml_boot_script_and_hostfs_arg() {
        use crate::backend::uml::{build_uml_invocation, generate_uml_boot_script};
        let dir = tempfile::tempdir().unwrap();
        let lib_dir = dir.path().join("libs");
        let data_dir = dir.path().join("data");
        std::fs::create_dir_all(&lib_dir).unwrap();
        std::fs::create_dir_all(&data_dir).unwrap();
        for name in ["libuml_kernel.so", "libuml_stub.so"] {
            std::fs::write(lib_dir.join(name), b"stub").unwrap();
        }
        let initrd = data_dir.join("initramfs.cpio");
        std::fs::write(&initrd, b"cpio").unwrap();
        let vm = VmProfile {
            id: "alpine-uml-instant".into(),
            name: "Alpine".into(),
            distro_id: "alpine-uml-instant".into(),
            backend: BackendKind::UmlArm64,
            vcpus: 1,
            memory_mb: 512,
            disk_size_mb: 0,
            disk_path: String::new(),
            kernel_path: None,
            initrd_path: Some(initrd.to_string_lossy().into_owned()),
            cmdline: "rdinit=/bin/sh".into(),
            net_enabled: false,
            port_forwards: default_port_forwards(),
            lan_expose: false,
            created_at_epoch: 0,
            status: "stopped".into(),
        };
        let (_, args, _) = build_uml_invocation(
            &vm,
            &lib_dir.to_string_lossy(),
            &data_dir.to_string_lossy(),
        )
        .unwrap();
        let expected_hostfs = format!("hostfs={}", data_dir.join("uml_boot").to_string_lossy());
        assert!(args.contains(&expected_hostfs), "missing {expected_hostfs} in {args:?}");

        let online = generate_uml_boot_script(true, "3000,8080", false, 60, 24);
        assert!(online.contains("vec0"));
        assert!(online.contains("10.0.2.15/24"));
        assert!(online.contains("10.0.2.2"));
        assert!(online.contains("rm -f /etc/resolv.conf"));
        assert!(online.contains("chmod 644 /etc/resolv.conf"));
        assert!(online.contains("nameserver 1.1.1.1"));
        assert!(online.contains("stty cols 60 rows 24"));
        assert!(online.contains("3000,8080"));
        assert!(online.contains("mknod -m 600 /dev/tty0 c 4 0"));
        assert!(online.contains("setsid -w -c"));
        assert!(online.contains("setsid -c"));
        assert!(online.contains("stty isig icanon echo"));

        let offline = generate_uml_boot_script(false, "", false, 60, 24);
        assert!(offline.contains("/proc"));
        assert!(offline.contains("ip link set lo up"));
        assert!(!offline.contains("10.0.2.15/24"));
    }

    #[test]
    fn guest_shell_ready_detector() {
        use crate::backend::uml::detect_guest_shell_ready;
        let mut saw_init = false;
        assert!(!detect_guest_shell_ready(&mut saw_init, "Linux version 7.2 #21 Thu Jan 1 "));
        assert!(!saw_init);
        assert!(!detect_guest_shell_ready(&mut saw_init, "Run /bin/bash as init process\n"));
        assert!(saw_init);
        assert!(detect_guest_shell_ready(&mut saw_init, "bash: no job control in this shell\nroot@(none):/# "));

        let mut saw_init2 = false;
        assert!(detect_guest_shell_ready(
            &mut saw_init2,
            "Run /bin/sh as init process\n~ # "
        ));
    }
}
