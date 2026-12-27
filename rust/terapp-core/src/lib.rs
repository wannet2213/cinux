pub mod backend;
pub mod config;
pub mod disk;
pub mod probe;
pub mod remote;
pub mod session;

pub use backend::mosh::{parse_mosh_connect, MoshBootstrapError};
pub use backend::sftp::{SftpEntryInfo, SftpTransferSnapshot};
pub use backend::ssh::{HostKeyCheckOutcome, HostKeyPolicy, SshConnectError};
pub use backend::telnet::TelnetParser;
pub use config::{
    build_umnet_fwd_spec, builtin_distro_catalog, default_dns_servers, default_gateway_ip,
    default_guest_ip, default_hostname, default_init_mode, default_init_mode_for_distro,
    default_mac_address, default_port_forwards, normalize_dns_servers, normalize_extra_env,
    normalize_init_mode, normalize_port_forwards, parse_port_forward_rules, validate_hostname,
    validate_ipv4, validate_mac_address, BackendKind, CustomBaseEntry, DistroCatalogEntry,
    PortForwardRule, VmProfile, VmSettingsUpdate,
};
pub use probe::{DeviceProbe, ProbeInput};
pub use remote::{
    KnownHostEntry, RemoteHostProfile, SnippetEntry, SshKeyMeta, SshSecrets,
};
pub use session::{
    ActiveStateSnapshot, LocalSessionInfo, StartVmResponse, TerAppRuntime, TerminalTabInfo,
};
pub use terapp_term::ClipboardEvent;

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

    fn sample_vm(id: &str, distro_id: &str) -> VmProfile {
        VmProfile {
            id: id.into(),
            name: id.into(),
            distro_id: distro_id.into(),
            backend: BackendKind::UmlArm64,
            vcpus: 1,
            memory_mb: 1024,
            disk_size_mb: 2048,
            disk_path: String::new(),
            kernel_path: None,
            initrd_path: None,
            cmdline: String::new(),
            net_enabled: false,
            port_forwards: default_port_forwards(),
            lan_expose: false,
            hostname: default_hostname(),
            guest_ip: default_guest_ip(),
            gateway_ip: default_gateway_ip(),
            dns_servers: default_dns_servers(),
            mac_address: default_mac_address(),
            isolate_host_loopback: false,
            disk_readonly: false,
            shared_folder_enabled: false,
            auto_bootstrap: true,
            init_mode: default_init_mode(),
            extra_env: String::new(),
            startup_cmd: String::new(),
            created_at_epoch: 0,
            status: "stopped".into(),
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
        let mut alpine = sample_vm("alpine-uml-instant", "alpine-uml-instant");
        alpine.name = "Alpine".into();
        alpine.memory_mb = 512;
        alpine.disk_size_mb = 0;
        alpine.initrd_path = Some(initrd.to_string_lossy().into_owned());
        alpine.cmdline = "rdinit=/bin/sh".into();
        let (prog, args, envs) = build_uml_invocation(
            &alpine,
            &lib_dir.to_string_lossy(),
            &data_dir.to_string_lossy(),
            None,
        )
        .unwrap();
        assert!(prog.ends_with("libuml_kernel.so"));
        assert!(args.iter().any(|a| a.starts_with("initrd=")));
        assert!(args.contains(&"rdinit=/bin/sh".to_string()));
        assert!(args.iter().any(|a| a.starts_with("stub_exe=")));
        assert!(args.iter().any(|a| a.starts_with("ubd1r=") && a.ends_with("uml_boot/alpine-uml-instant/boot.img")));
        assert!(args.contains(&"con0=fd:0,fd:1".to_string()));
        assert!(envs.iter().any(|(k, _)| k == "TMPDIR"));

        // ext4 + umnet/passt mode
        let ext4 = data_dir.join("debian.ext4");
        let mut raw = vec![0u8; 4096];
        raw[1024 + 0x38..1024 + 0x3A].copy_from_slice(&0xEF53u16.to_le_bytes());
        std::fs::write(&ext4, raw).unwrap();

        let mut deb = sample_vm("deb", "debian-12-uml-docker");
        deb.name = "Debian".into();
        deb.disk_path = ext4.to_string_lossy().into_owned();
        deb.cmdline = "init=/umarm-init".into();
        deb.net_enabled = true;
        let (prog2, args2, _) = build_uml_invocation(
            &deb,
            &lib_dir.to_string_lossy(),
            &data_dir.to_string_lossy(),
            None,
        )
        .unwrap();
        assert!(prog2.ends_with("libuml_kernel.so"));
        assert!(args2.contains(&"vec0:transport=fd,fd=3,mac=02:00:00:00:00:01".to_string()));
        assert!(!args2.contains(&"--passt".to_string()));
        assert!(args2.contains(&"root=/dev/ubda".to_string()));
        assert!(args2.contains(&"init=/bin/bash".to_string()), "args2={args2:?}");
        assert!(!args2.contains(&"init=/umarm-init".to_string()), "args2={args2:?}");
        assert!(args2.iter().any(|a| a.starts_with("ubd1r=")));

        let mut deb_raw = deb.clone();
        deb_raw.auto_bootstrap = false;
        let (_, args3, _) = build_uml_invocation(
            &deb_raw,
            &lib_dir.to_string_lossy(),
            &data_dir.to_string_lossy(),
            None,
        )
        .unwrap();
        assert!(args3.contains(&"init=/umarm-init".to_string()), "args3={args3:?}");
        assert!(!args3.iter().any(|a| a.starts_with("ubd1r=")));
    }

    #[test]
    fn qemu_argv_generation() {
        let mut vm = sample_vm("vm1", "armbian-bookworm-minimal");
        vm.name = "Armbian".into();
        vm.backend = BackendKind::Auto;
        vm.vcpus = 2;
        vm.disk_size_mb = 4096;
        vm.disk_path = "/data/disk.raw".into();
        vm.kernel_path = Some("/data/Image".into());
        vm.cmdline = "console=ttyAMA0 root=/dev/vda1 rw".into();
        vm.net_enabled = true;
        vm.port_forwards = "3000,8080:80".into();
        let qemu_args = build_qemu_args(&vm);
        assert!(qemu_args.contains(&"virt".to_string()));
        assert!(qemu_args.contains(&"/data/Image".to_string()));
        assert!(qemu_args.contains(&"file=/data/disk.raw,format=raw,if=virtio".to_string()));
        assert!(qemu_args.iter().any(|a| {
            a.contains("hostfwd=tcp:127.0.0.1:3000-:3000")
                && a.contains("hostfwd=tcp:127.0.0.1:8080-:80")
        }));
    }

    fn wait_for_text(rt: &TerAppRuntime, needle: &str, timeout_ms: u64) -> String {
        let deadline = std::time::Instant::now() + Duration::from_millis(timeout_ms);
        loop {
            let txt = rt.visible_text();
            if txt.contains(needle) || std::time::Instant::now() >= deadline {
                return txt;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
    }

    #[test]
    fn runtime_diag_shell_and_vm_persistence() {
        let dir = tempfile::tempdir().unwrap();
        let initrd = dir.path().join("initramfs.cpio.gz");
        std::fs::write(&initrd, b"dummy").unwrap();
        let images_dir = dir.path().join("images");
        std::fs::create_dir_all(&images_dir).unwrap();
        let base_raw = images_dir.join("debian-12-nocloud-arm64.raw");
        let f = std::fs::File::create(&base_raw).unwrap();
        f.set_len(16 * 1024 * 1024).unwrap();
        drop(f);
        let mut f = std::fs::OpenOptions::new().write(true).open(&base_raw).unwrap();
        f.seek(SeekFrom::Start(512)).unwrap();
        f.write_all(b"EFI PART").unwrap();
        drop(f);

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
                true,
            )
            .unwrap();
        assert_eq!(created.memory_mb, 512);
        assert!(created.disk_path.starts_with(dir.path().join("disks").to_string_lossy().as_ref()));

        let reloaded = VmProfile::load_all(dir.path());
        assert!(reloaded.iter().any(|v| v.id == created.id));

        let _ = wait_for_text(&rt, "Cinux Android Terminal", 2000);
        rt.write_input(b"echo CINUX_PTY_OK\r");
        let txt = wait_for_text(&rt, "CINUX_PTY_OK", 2000);
        assert!(txt.contains("CINUX_PTY_OK"), "expected CINUX_PTY_OK in:\n{txt}");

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

        let expected_base = dir.path().join("images").join("debian-13-nocloud-arm64.raw");
        assert!(expected_base.exists(), "raw image should migrate to images/");
        assert!(!raw_path.exists(), "source file in downloads/ should be moved");
        assert!(
            rt.list_vms().is_empty(),
            "migrating a downloaded base must NOT auto-create a VM"
        );

        let cat = rt
            .distro_catalog()
            .into_iter()
            .find(|c| c.id == "debian-13-nocloud-arm64")
            .unwrap();
        assert!(cat.downloaded);
        assert_eq!(cat.local_path.as_deref(), Some(expected_base.to_string_lossy().as_ref()));

        let vm = rt
            .create_vm(
                "Debian 13 Lab",
                "debian-13-nocloud-arm64",
                BackendKind::UmlArm64,
                1,
                1024,
                64,
                true,
            )
            .unwrap();
        assert!(vm.disk_path.starts_with(dir.path().join("disks").to_string_lossy().as_ref()));
        assert_ne!(vm.disk_path, expected_base.to_string_lossy());

        let (_, args, _) = build_uml_invocation(
            &vm,
            &lib_dir.to_string_lossy(),
            &dir.path().to_string_lossy(),
            None,
        )
        .unwrap();
        assert!(args.contains(&"root=/dev/ubda1".to_string()));
        assert!(args.contains(&"rootwait".to_string()));
        assert!(args.contains(&"init=/bin/bash".to_string()));
    }

    #[test]
    fn port_forward_validation_and_normalization() {
        use crate::config::expand_port_forward_entries;
        use std::net::Ipv4Addr;

        assert_eq!(normalize_port_forwards("").unwrap(), "");
        assert_eq!(normalize_port_forwards(" , ").unwrap(), "");
        assert_eq!(
            normalize_port_forwards("3000, 8080:80, 3000, 3001-3003, 9000-9002:4000-4002, 8085:100.85.49.109:3000").unwrap(),
            "3000,8080:80,3001-3003,9000-9002:4000-4002,8085:100.85.49.109:3000"
        );
        let expanded = expand_port_forward_entries("3000, 8085:100.85.49.109:3000, 4000-4001:80-81");
        assert_eq!(
            expanded,
            vec![
                (3000, None, 3000),
                (8085, Some(Ipv4Addr::new(100, 85, 49, 109)), 3000),
                (4000, None, 80),
                (4001, None, 81),
            ]
        );

        let err_low = normalize_port_forwards("80").unwrap_err();
        assert!(err_low.contains("1024") && err_low.contains("8080:80"), "{err_low}");
        assert!(normalize_port_forwards("80:100.85.49.109:3000").is_err());
        assert!(normalize_port_forwards("8085:224.0.0.1:3000").is_err());
        assert!(normalize_port_forwards("8085:0.0.0.0:3000").is_err());
        assert!(normalize_port_forwards("8085:255.255.255.255:3000").is_err());
        assert!(normalize_port_forwards("8085:100.85.49.109:0").is_err());
        assert!(normalize_port_forwards("8085:3000,8085:100.85.49.109:3000").is_err());
        assert!(normalize_port_forwards("3000,3000-3002").is_err());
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

        let mut vm = sample_vm("deb", "debian-12-uml-docker");
        vm.name = "Debian".into();
        vm.disk_path = ext4.to_string_lossy().into_owned();
        vm.cmdline = "init=/umarm-init".into();
        vm.net_enabled = true;
        vm.port_forwards = "3000,5173,8000,8080".into();

        let (_, args_local, _) = build_uml_invocation(
            &vm,
            &lib_dir.to_string_lossy(),
            &data_dir.to_string_lossy(),
            None,
        )
        .unwrap();
        assert!(args_local.contains(&"vec0:transport=fd,fd=3,mac=02:00:00:00:00:01".to_string()));
        let cfg_local = crate::backend::uml_net::UmlNetConfig::from_profile(&vm);
        assert_eq!(
            cfg_local.port_forwards,
            vec![
                crate::backend::uml_net::ForwardTarget { host_port: 3000, target_ip: None, target_port: 3000 },
                crate::backend::uml_net::ForwardTarget { host_port: 5173, target_ip: None, target_port: 5173 },
                crate::backend::uml_net::ForwardTarget { host_port: 8000, target_ip: None, target_port: 8000 },
                crate::backend::uml_net::ForwardTarget { host_port: 8080, target_ip: None, target_port: 8080 },
            ]
        );
        assert!(!cfg_local.lan_expose);

        vm.port_forwards = "8080:80,8085:100.85.49.109:3000".into();
        vm.lan_expose = true;
        let cfg_lan = crate::backend::uml_net::UmlNetConfig::from_profile(&vm);
        assert_eq!(
            cfg_lan.port_forwards,
            vec![
                crate::backend::uml_net::ForwardTarget { host_port: 8080, target_ip: None, target_port: 80 },
                crate::backend::uml_net::ForwardTarget {
                    host_port: 8085,
                    target_ip: Some(std::net::Ipv4Addr::new(100, 85, 49, 109)),
                    target_port: 3000,
                },
            ]
        );
        assert!(cfg_lan.lan_expose);

        vm.port_forwards.clear();
        let cfg_none = crate::backend::uml_net::UmlNetConfig::from_profile(&vm);
        assert!(cfg_none.port_forwards.is_empty());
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
        let mut vm = sample_vm("alpine-uml-instant", "alpine-uml-instant");
        vm.name = "Alpine".into();
        vm.memory_mb = 512;
        vm.disk_size_mb = 0;
        vm.initrd_path = Some(initrd.to_string_lossy().into_owned());
        vm.cmdline = "rdinit=/bin/sh".into();
        let (_, args, _) = build_uml_invocation(
            &vm,
            &lib_dir.to_string_lossy(),
            &data_dir.to_string_lossy(),
            None,
        )
        .unwrap();
        let expected_hostfs = format!("hostfs={}", data_dir.join("uml_empty").to_string_lossy());
        assert!(args.contains(&expected_hostfs), "missing {expected_hostfs} in {args:?}");
        assert!(args.iter().any(|a| a.starts_with("ubd1r=") && a.ends_with(&format!("uml_boot/{}/boot.img", vm.id))));

        let online = generate_uml_boot_script(&vm, true, false, 60, 24);
        assert!(online.contains("vec0"));
        assert!(online.contains("10.0.2.15/24"));
        assert!(online.contains("10.0.2.2"));
        assert!(online.contains("rm -f /etc/resolv.conf"));
        assert!(online.contains("chmod 644 /etc/resolv.conf"));
        assert!(online.contains("nameserver 1.1.1.1"));
        assert!(online.contains("COLORTERM=truecolor"));
        assert!(online.contains("stty cols 60 rows 24"));
        assert!(online.contains("3000,5173,8000,8080"));
        assert!(online.contains("mknod -m 600 /dev/tty0 c 4 0"));
        assert!(online.contains("setsid -w -c"));
        assert!(online.contains("setsid -c"));
        assert!(online.contains("stty isig icanon echo"));
        assert!(online.contains("/run/cinux-bin/cinux-clip"));
        assert!(online.contains("PATH=/run/cinux-bin:"));
        assert!(online.contains("pbcopy"));
        assert!(online.contains("pbpaste"));
        assert!(online.contains("termux-clipboard-get"));
        assert!(online.contains("termux-clipboard-set"));

        let offline = generate_uml_boot_script(&vm, false, false, 60, 24);
        assert!(offline.contains("/proc"));
        assert!(offline.contains("ip link set lo up"));
        assert!(!offline.contains("10.0.2.15/24"));

        let mut waiting = vm.clone();
        waiting.shared_folder_enabled = true;
        let waiting_script = generate_uml_boot_script(&waiting, false, false, 60, 24);
        assert!(waiting_script.contains("Storage /sdcard/cinux belum aktif"));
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

    #[test]
    fn vm_settings_validation_and_persistence() {
        assert_eq!(validate_hostname("my-box01").unwrap(), "my-box01");
        assert!(validate_hostname("-bad").is_err());
        assert!(validate_hostname("bad space").is_err());
        assert_eq!(validate_ipv4("10.0.3.20", "Guest IP").unwrap(), "10.0.3.20");
        assert!(validate_ipv4("0.0.0.0", "Guest IP").is_err());
        assert!(validate_ipv4("999.1.1.1", "Guest IP").is_err());
        assert_eq!(
            validate_mac_address("02:AA:BB:CC:DD:EE").unwrap(),
            "02:aa:bb:cc:dd:ee"
        );
        assert!(validate_mac_address("01:00:00:00:00:01").is_err());
        assert!(validate_mac_address("00:00:00:00:00:00").is_err());
        assert_eq!(
            normalize_dns_servers("9.9.9.9, 1.1.1.1, 9.9.9.9").unwrap(),
            "9.9.9.9,1.1.1.1"
        );
        assert_eq!(
            normalize_extra_env("FOO=bar\n\nDEBUG=1").unwrap(),
            "FOO=bar\nDEBUG=1"
        );
        assert!(normalize_extra_env("INVALID_LINE").is_err());

        let dir = tempfile::tempdir().unwrap();
        let shared_dir = dir.path().join("ext_cinux");
        let images_dir = dir.path().join("images");
        std::fs::create_dir_all(&images_dir).unwrap();
        let base_raw = images_dir.join("debian-13-nocloud-arm64.raw");
        let f = std::fs::File::create(&base_raw).unwrap();
        f.set_len(16 * 1024 * 1024).unwrap();
        drop(f);
        let mut f = std::fs::OpenOptions::new().write(true).open(&base_raw).unwrap();
        f.seek(SeekFrom::Start(512)).unwrap();
        f.write_all(b"EFI PART").unwrap();
        drop(f);

        let rt = TerAppRuntime::init(
            dir.path().to_path_buf(),
            test_probe_input("/nonexistent"),
            None,
        );
        rt.set_shared_storage_dir(Some(shared_dir.clone()));
        let vm = rt
            .create_vm(
                "Dev VM",
                "debian-13-nocloud-arm64",
                BackendKind::UmlArm64,
                2,
                1024,
                64,
                true,
            )
            .unwrap();

        let bad_mac = VmSettingsUpdate {
            mac_address: Some("ff:ff:ff:ff:ff:ff".into()),
            ..Default::default()
        };
        assert!(rt.update_vm_settings(&vm.id, bad_mac).is_err());

        let same_ip = VmSettingsUpdate {
            guest_ip: Some("10.0.2.2".into()),
            gateway_ip: Some("10.0.2.2".into()),
            ..Default::default()
        };
        assert!(rt.update_vm_settings(&vm.id, same_ip).is_err());

        let updated = rt
            .update_vm_settings(
                &vm.id,
                VmSettingsUpdate {
                    hostname: Some("deb-lab".into()),
                    guest_ip: Some("10.0.3.15".into()),
                    gateway_ip: Some("10.0.3.2".into()),
                    dns_servers: Some("9.9.9.9, 1.1.1.1".into()),
                    mac_address: Some("02:11:22:33:44:55".into()),
                    isolate_host_loopback: Some(true),
                    disk_readonly: Some(true),
                    shared_folder_enabled: Some(true),
                    auto_bootstrap: Some(false),
                    extra_env: Some("APP_ENV=dev".into()),
                    startup_cmd: Some("uname -a".into()),
                    port_forwards: Some("3000,8081:80".into()),
                    lan_expose: Some(true),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(updated.hostname, "deb-lab");
        assert_eq!(updated.guest_ip, "10.0.3.15");
        assert_eq!(updated.mac_address, "02:11:22:33:44:55");
        assert!(updated.disk_readonly);
        assert!(updated.shared_folder_enabled);
        assert!(updated.isolate_host_loopback);
        assert!(!updated.auto_bootstrap);
        assert!(shared_dir.is_dir());

        // Shrink rejected, grow succeeds
        assert!(rt.resize_vm_disk(&vm.id, 32).is_err());
        let grown = rt.resize_vm_disk(&vm.id, 128).unwrap();
        assert_eq!(grown.disk_size_mb, 128);
    }

    #[test]
    fn uml_invocation_and_boot_script_apply_advanced_settings() {
        use crate::backend::uml::{build_uml_invocation, generate_uml_boot_script};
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

        let mut vm = sample_vm("adv", "debian-13-nocloud-arm64");
        vm.disk_path = ext4.to_string_lossy().into_owned();
        vm.net_enabled = true;
        vm.hostname = "custombox".into();
        vm.guest_ip = "10.0.4.15".into();
        vm.gateway_ip = "10.0.4.2".into();
        vm.dns_servers = "9.9.9.9,1.1.1.1".into();
        vm.mac_address = "02:aa:bb:cc:dd:ee".into();
        vm.isolate_host_loopback = true;
        vm.disk_readonly = true;
        vm.shared_folder_enabled = true;
        vm.extra_env = "NODE_ENV=production".into();
        vm.startup_cmd = "echo BOOT_DONE".into();

        let shared_dir = dir.path().join("cinux_shared");
        std::fs::create_dir_all(&shared_dir).unwrap();
        let (prog, args, _) = build_uml_invocation(
            &vm,
            &lib_dir.to_string_lossy(),
            &data_dir.to_string_lossy(),
            Some(&shared_dir),
        )
        .unwrap();
        assert!(prog.ends_with("libuml_kernel.so"));
        assert!(args.contains(&"vec0:transport=fd,fd=3,mac=02:aa:bb:cc:dd:ee".to_string()));
        let net_cfg = crate::backend::uml_net::UmlNetConfig::from_profile(&vm);
        assert_eq!(net_cfg.guest_ip, std::net::Ipv4Addr::new(10, 0, 4, 15));
        assert_eq!(net_cfg.gateway_ip, std::net::Ipv4Addr::new(10, 0, 4, 2));
        assert_eq!(net_cfg.guest_mac, [0x02, 0xaa, 0xbb, 0xcc, 0xdd, 0xee]);
        assert!(net_cfg.isolate_host_loopback);
        assert!(args.contains(&"ro".to_string()));
        assert!(!args.contains(&"rw".to_string()));
        assert!(args.contains(&format!("hostfs={}", shared_dir.to_string_lossy())));
        assert!(!args.contains(&format!("hostfs={}", data_dir.to_string_lossy())));

        let (_, args_no_perm, _) = build_uml_invocation(
            &vm,
            &lib_dir.to_string_lossy(),
            &data_dir.to_string_lossy(),
            None,
        )
        .unwrap();
        assert!(args_no_perm.contains(&format!("hostfs={}", data_dir.join("uml_empty").to_string_lossy())));

        let mut vm_disabled = vm.clone();
        vm_disabled.shared_folder_enabled = false;
        let (_, args_disabled, _) = build_uml_invocation(
            &vm_disabled,
            &lib_dir.to_string_lossy(),
            &data_dir.to_string_lossy(),
            Some(&shared_dir),
        )
        .unwrap();
        assert!(args_disabled.contains(&format!("hostfs={}", data_dir.join("uml_empty").to_string_lossy())));

        let script = generate_uml_boot_script(&vm, true, true, 80, 24);
        assert!(script.contains("hostname 'custombox'"));
        assert!(script.contains("export NODE_ENV='production'"));
        assert!(script.contains("mount -t hostfs hostfs /mnt/cinux"));
        assert!(script.contains("ln -sfn /mnt/cinux /sdcard/cinux"));
        assert!(script.contains("ln -sfn /mnt/cinux /root/cinux"));
        assert!(script.contains("10.0.4.15/24"));
        assert!(script.contains("via 10.0.4.2"));
        assert!(script.contains("nameserver 9.9.9.9"));
        assert!(script.contains("echo BOOT_DONE"));
    }

    #[test]
    fn write_padded_boot_image_aligns_to_4k_and_roundtrips() {
        use crate::backend::uml::write_padded_boot_image;
        let dir = tempfile::tempdir().unwrap();
        let img = dir.path().join("uml_boot").join("boot.img");
        let script = "echo hello\n#".to_string() + &"x".repeat(4500);
        write_padded_boot_image(&img, &script).unwrap();
        let raw = std::fs::read(&img).unwrap();
        assert_eq!(raw.len() % 4096, 0);
        assert_eq!(raw.len(), 8192);
        let stripped: Vec<u8> = raw.into_iter().filter(|&b| b != 0).collect();
        assert_eq!(String::from_utf8(stripped).unwrap(), script);
    }

    #[test]
    fn create_vm_clones_downloaded_base_image() {
        let dir = tempfile::tempdir().unwrap();
        let images_dir = dir.path().join("images");
        std::fs::create_dir_all(&images_dir).unwrap();
        let base_raw = images_dir.join("debian-13-nocloud-arm64.raw");
        let f = std::fs::File::create(&base_raw).unwrap();
        f.set_len(16 * 1024 * 1024).unwrap();
        drop(f);
        let mut f = std::fs::OpenOptions::new().write(true).open(&base_raw).unwrap();
        f.seek(SeekFrom::Start(512)).unwrap();
        f.write_all(b"EFI PART").unwrap();
        drop(f);

        let rt = TerAppRuntime::init(
            dir.path().to_path_buf(),
            test_probe_input("/nonexistent"),
            None,
        );
        let cloned = rt
            .create_vm(
                "Debian Clone",
                "debian-13-nocloud-arm64",
                BackendKind::UmlArm64,
                1,
                1024,
                64,
                true,
            )
            .unwrap();
        assert_ne!(cloned.disk_path, base_raw.to_string_lossy());
        assert_eq!(cloned.disk_size_mb, 64);
        assert_eq!(inspect_disk(std::path::Path::new(&cloned.disk_path)).format, "GPT (raw)");
    }

    #[test]
    fn runtime_clipboard_osc52_and_extract_text() {
        let dir = tempfile::tempdir().unwrap();
        let shared_dir = dir.path().join("ext_cinux");
        let rt = TerAppRuntime::init(
            dir.path().to_path_buf(),
            test_probe_input("/nonexistent"),
            None,
        );
        rt.set_shared_storage_dir(Some(shared_dir.clone()));
        let _ = wait_for_text(&rt, "Cinux Android Terminal", 2000);
        rt.write_input(b"clip set halo-terapp\r");
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        let mut ev = None;
        while std::time::Instant::now() < deadline {
            if let Some(found) = rt.poll_clipboard_event() {
                ev = Some(found);
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        assert_eq!(
            ev,
            Some(ClipboardEvent::Write {
                selection: "c".into(),
                text: "halo-terapp".into(),
            })
        );
        let snippet = rt.extract_viewport_text(0, 0, 2, 30);
        assert!(!snippet.trim().is_empty(), "expected non-empty header text, got {snippet:?}");
    }

    #[test]
    fn wait_for_update_wakes_immediately_on_output() {
        let dir = tempfile::tempdir().unwrap();
        let rt = std::sync::Arc::new(TerAppRuntime::init(
            dir.path().to_path_buf(),
            test_probe_input("/nonexistent"),
            None,
        ));
        let _ = wait_for_text(&rt, "Cinux Android Terminal", 2000);
        std::thread::sleep(Duration::from_millis(120));
        let snap = rt.poll_snapshot(0).expect("initial snapshot");
        let rev = u64::from_le_bytes(snap[16..24].try_into().unwrap());

        let rt_sender = std::sync::Arc::clone(&rt);
        let t0 = std::time::Instant::now();
        let handle = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(30));
            rt_sender.write_input(b"echo WAKE_OK\r");
        });

        let woke = rt.wait_for_update(rev, 2000);
        let elapsed = t0.elapsed();
        handle.join().unwrap();
        assert!(woke, "wait_for_update should wake on new terminal output");
        assert!(
            elapsed < Duration::from_millis(600),
            "expected immediate Condvar wakeup, took {elapsed:?}"
        );
    }

    #[test]
    fn local_android_terminal_multi_session_and_ctrl_c_and_respawn() {
        let dir = tempfile::tempdir().unwrap();
        let rt = TerAppRuntime::init(
            dir.path().to_path_buf(),
            test_probe_input("/nonexistent"),
            None,
        );
        let _ = wait_for_text(&rt, "Cinux Android Terminal", 2000);

        let home_dir = dir.path().join("home");
        let rc_path = home_dir.join(".cinuxrc");
        assert!(rc_path.exists(), ".cinuxrc must exist in $HOME");
        let sh_check = std::process::Command::new("/bin/sh")
            .args(["-n", &rc_path.to_string_lossy()])
            .output()
            .unwrap();
        assert!(
            sh_check.status.success(),
            ".cinuxrc failed /bin/sh -n: {}",
            String::from_utf8_lossy(&sh_check.stderr)
        );

        let home_alias = dir.path().join("home_alias");
        std::os::unix::fs::symlink(&home_dir, &home_alias).unwrap();
        std::fs::create_dir_all(home_dir.join("sub")).unwrap();
        let pwd_check = std::process::Command::new("/bin/sh")
            .env("HOME", &home_alias)
            .args([
                "-c",
                ". \"$HOME/.cinuxrc\"; PWD=\"$HOME\"; printf '%s|' \"$(_cinux_pwd)\"; PWD=\"$(cd \"$HOME/sub\" && pwd -P)\"; printf '%s' \"$(_cinux_pwd)\"",
            ])
            .output()
            .unwrap();
        assert!(pwd_check.status.success());
        assert_eq!(String::from_utf8_lossy(&pwd_check.stdout), "~|~/sub");

        let sessions1 = rt.list_local_sessions();
        assert_eq!(sessions1.len(), 1);
        let s1_id = sessions1[0].id;
        assert!(sessions1[0].active && sessions1[0].running);

        // Confirm cwd is <data_dir>/home
        rt.write_input(b"pwd\r");
        let home_str = home_dir.to_string_lossy().into_owned();
        let txt_pwd = wait_for_text(&rt, &home_str, 2000);
        assert!(txt_pwd.contains(&home_str), "expected pwd {home_str} in:\n{txt_pwd}");

        // Session 2 has isolated buffer
        let s2 = rt.new_local_session().unwrap();
        assert_ne!(s2.id, s1_id);
        let _ = wait_for_text(&rt, "Cinux Android Terminal", 2000);
        rt.write_input(b"echo ONLY_IN_S2\r");
        let txt_s2 = wait_for_text(&rt, "ONLY_IN_S2", 2000);
        assert!(txt_s2.contains("ONLY_IN_S2"));
        let rev_s2 = u64::from_le_bytes(rt.poll_snapshot(0).unwrap()[16..24].try_into().unwrap());

        // Switching back bumps revision strictly beyond rev_s2 and isolates buffer
        rt.select_local_session(s1_id).unwrap();
        let snap_s1 = rt.poll_snapshot(rev_s2).expect("switch must force new snapshot");
        let rev_s1 = u64::from_le_bytes(snap_s1[16..24].try_into().unwrap());
        assert!(rev_s1 > rev_s2, "rev_s1={rev_s1} should exceed rev_s2={rev_s2}");
        let txt_s1 = rt.visible_text();
        assert!(txt_s1.contains(&home_str), "expected S1 pwd preserved in:\n{txt_s1}");
        assert!(!txt_s1.contains("ONLY_IN_S2"), "S1 buffer must not leak S2 output:\n{txt_s1}");

        // Ctrl+C interrupts foreground sleep 30
        rt.write_input(b"sleep 30\r");
        std::thread::sleep(Duration::from_millis(120));
        rt.write_input(b"\x03");
        std::thread::sleep(Duration::from_millis(80));
        rt.write_input(b"echo AFTER_INT\r");
        let txt_int = wait_for_text(&rt, "AFTER_INT", 2000);
        assert!(txt_int.contains("AFTER_INT"), "Ctrl+C should interrupt sleep:\n{txt_int}");

        // Exit prints completion notice and Enter respawns a working shell
        rt.write_input(b"exit\r");
        let txt_exit = wait_for_text(&rt, "[Process completed", 2500);
        assert!(txt_exit.contains("[Process completed"), "expected exit notice in:\n{txt_exit}");
        rt.write_input(b"\r");
        std::thread::sleep(Duration::from_millis(150));
        rt.write_input(b"echo RESPAWNED\r");
        let txt_respawn = wait_for_text(&rt, "RESPAWNED", 2000);
        assert!(txt_respawn.contains("RESPAWNED"), "expected respawned shell in:\n{txt_respawn}");

        // Closing Session 2 leaves Session 1; closing Session 1 auto-creates a fresh session
        rt.close_local_session(s2.id).unwrap();
        assert_eq!(rt.list_local_sessions().len(), 1);
        rt.close_local_session(s1_id).unwrap();
        let after_close_all = rt.list_local_sessions();
        assert_eq!(after_close_all.len(), 1);
        assert_ne!(after_close_all[0].id, s1_id);
        assert!(after_close_all[0].active);
    }

    #[test]
    fn local_diag_backend_builtin_commands_still_work() {
        use crate::backend::local_diag::{LocalDiagBackend, LocalDiagContext};
        use crate::backend::VmBackend;

        let probe = crate::probe::probe_device(&test_probe_input("/nonexistent"));
        let vms = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let create_hook: crate::backend::local_diag::CreateVmHook =
            std::sync::Arc::new(|_| Err("unused".into()));
        let mut diag = LocalDiagBackend::new(LocalDiagContext {
            probe,
            vms,
            create_vm: create_hook,
        });
        let (tx, rx) = std::sync::mpsc::channel();
        diag.start(&sample_vm("diag", "local"), tx, 80, 24).unwrap();
        diag.write_input(b"dtb-check\rprobe\rclip set hi\r").unwrap();
        let mut combined = String::new();
        while let Ok(chunk) = rx.try_recv() {
            combined.push_str(&String::from_utf8_lossy(&chunk));
        }
        assert!(combined.contains("DTB OK"), "missing DTB OK in:\n{combined}");
        assert!(combined.contains("[Backend Probe]"), "missing probe output in:\n{combined}");
        assert!(combined.contains("]52;c;"), "missing OSC 52 output in:\n{combined}");
    }

    #[test]
    fn multi_vm_per_vm_paths_are_isolated() {
        let dir = tempfile::tempdir().unwrap();
        let lib_dir = dir.path().join("libs");
        std::fs::create_dir_all(&lib_dir).unwrap();
        std::fs::write(lib_dir.join("libuml_kernel.so"), b"stub").unwrap();
        std::fs::write(lib_dir.join("libuml_stub.so"), b"stub").unwrap();
        let disk = dir.path().join("vm.ext4");
        write_test_ext4_image(&disk);

        let mut vm1 = sample_vm("vm-alpha", "alpine-openrc-arm64");
        vm1.disk_path = disk.to_string_lossy().into_owned();
        vm1.init_mode = "openrc".into();
        let mut vm2 = sample_vm("vm/beta:2", "alpine-openrc-arm64");
        vm2.disk_path = disk.to_string_lossy().into_owned();
        vm2.init_mode = "openrc".into();

        let (_, args1, envs1) = build_uml_invocation(
            &vm1,
            &lib_dir.to_string_lossy(),
            &dir.path().to_string_lossy(),
            None,
        )
        .unwrap();
        let (_, args2, envs2) = build_uml_invocation(
            &vm2,
            &lib_dir.to_string_lossy(),
            &dir.path().to_string_lossy(),
            None,
        )
        .unwrap();

        let ubd1_1 = args1.iter().find(|a| a.starts_with("ubd1r=")).unwrap();
        let ubd1_2 = args2.iter().find(|a| a.starts_with("ubd1r=")).unwrap();
        assert_ne!(ubd1_1, ubd1_2);
        assert!(ubd1_1.ends_with("uml_boot/vm-alpha/boot.img"));
        assert!(ubd1_2.ends_with("uml_boot/vm_beta_2/boot.img"));

        let tmp1 = envs1.iter().find(|(k, _)| k == "TMPDIR").unwrap().1.clone();
        let tmp2 = envs2.iter().find(|(k, _)| k == "TMPDIR").unwrap().1.clone();
        let home1 = envs1.iter().find(|(k, _)| k == "HOME").unwrap().1.clone();
        let home2 = envs2.iter().find(|(k, _)| k == "HOME").unwrap().1.clone();
        assert_ne!(tmp1, tmp2);
        assert_ne!(home1, home2);
        assert!(tmp1.ends_with("uml_tmp/vm-alpha"));
        assert!(tmp2.ends_with("uml_tmp/vm_beta_2"));
        assert!(home1.ends_with("uml_home/vm-alpha"));
        assert!(home2.ends_with("uml_home/vm_beta_2"));
    }

    #[test]
    fn unified_tabs_switch_between_local_and_vms_and_stop_individually() {
        let dir = tempfile::tempdir().unwrap();
        let base_disk = dir.path().join("images").join("alpine-openrc-arm64.ext4");
        std::fs::create_dir_all(base_disk.parent().unwrap()).unwrap();
        write_test_ext4_image(&base_disk);

        let rt = TerAppRuntime::init(
            dir.path().to_path_buf(),
            test_probe_input("/nonexistent"),
            Some(base_disk.to_string_lossy().into_owned()),
        );
        let vm1 = rt
            .create_vm("VM One", "alpine-openrc-arm64", BackendKind::DiagnosticShell, 1, 512, 64, true)
            .unwrap();
        let vm2 = rt
            .create_vm("VM Two", "alpine-openrc-arm64", BackendKind::DiagnosticShell, 1, 512, 64, true)
            .unwrap();

        let _ = wait_for_text(&rt, "Cinux Android Terminal", 2000);
        rt.write_input(b"echo LOCAL_TAG\r");
        let _ = wait_for_text(&rt, "LOCAL_TAG", 2000);

        let r1 = rt.start_vm(&vm1.id, BackendKind::DiagnosticShell);
        assert!(r1.ok);
        rt.write_input(b"probe\r");
        let _ = wait_for_text(&rt, "[Backend Probe]", 2000);
        let rev_vm1 = u64::from_le_bytes(rt.poll_snapshot(0).unwrap()[16..24].try_into().unwrap());

        let r2 = rt.start_vm(&vm2.id, BackendKind::DiagnosticShell);
        assert!(r2.ok);
        rt.write_input(b"dtb-check\r");
        let txt_vm2 = wait_for_text(&rt, "DTB OK", 2000);
        assert!(txt_vm2.contains("DTB OK"));
        let rev_vm2 = u64::from_le_bytes(rt.poll_snapshot(0).unwrap()[16..24].try_into().unwrap());
        assert!(rev_vm2 > rev_vm1);

        let tabs = rt.list_terminal_tabs();
        assert_eq!(tabs.len(), 3, "expected #1 sh + VM1 + VM2, got {tabs:?}");
        assert!(tabs.iter().any(|t| t.kind == "local" && !t.active));
        assert!(tabs.iter().any(|t| t.key == format!("vm:{}", vm1.id) && t.running && !t.active));
        assert!(tabs.iter().any(|t| t.key == format!("vm:{}", vm2.id) && t.running && t.active));

        // Re-starting an already running VM must focus it instead of duplicating.
        let r1_again = rt.start_vm(&vm1.id, BackendKind::DiagnosticShell);
        assert!(r1_again.ok);
        assert_eq!(rt.list_terminal_tabs().len(), 3);
        let snap_after_focus = rt.poll_snapshot(rev_vm2).expect("focusing VM1 must bump revision");
        let rev_focus = u64::from_le_bytes(snap_after_focus[16..24].try_into().unwrap());
        assert!(rev_focus > rev_vm2);
        let txt_vm1 = rt.visible_text();
        assert!(txt_vm1.contains("[Backend Probe]"));
        assert!(!txt_vm1.contains("DTB OK"));

        // Switch back to local tab and verify isolation.
        let local_key = tabs.iter().find(|t| t.kind == "local").unwrap().key.clone();
        rt.select_terminal_tab(&local_key).unwrap();
        let txt_local = rt.visible_text();
        assert!(txt_local.contains("LOCAL_TAG"));
        assert!(!txt_local.contains("DTB OK"));

        // Stop VM1 only — VM2 and #1 sh must stay alive.
        assert!(rt.stop_vm_by_id(&vm1.id));
        let tabs_after_stop1 = rt.list_terminal_tabs();
        assert_eq!(tabs_after_stop1.len(), 2);
        assert!(tabs_after_stop1.iter().any(|t| t.key == format!("vm:{}", vm2.id) && t.running));
        assert!(tabs_after_stop1.iter().any(|t| t.key == local_key && t.active));

        // Stop all VMs — local shell stays alive.
        rt.stop_all_vms();
        let tabs_after_stop_all = rt.list_terminal_tabs();
        assert_eq!(tabs_after_stop_all.len(), 1);
        assert_eq!(tabs_after_stop_all[0].key, local_key);
    }

    #[test]
    fn pty_spawn_no_ctty_allows_child_tiocsctty() {
        use crate::backend::PtyProcess;
        let (tx, rx) = std::sync::mpsc::channel();
        // Verify a child spawned with acquire_ctty=false can acquire TIOCSCTTY on fd 1 itself.
        let script = "python3 -c 'import fcntl, os, termios; os.setsid(); fcntl.ioctl(1, termios.TIOCSCTTY, 0); print(\"CTTY_OK\")'";
        let mut proc = PtyProcess::spawn_with_ctty(
            "/bin/sh",
            &["-c".into(), script.into()],
            &[],
            80,
            24,
            tx,
            false,
        )
        .unwrap();

        let mut out = String::new();
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        while std::time::Instant::now() < deadline {
            match rx.recv_timeout(Duration::from_millis(50)) {
                Ok(chunk) => {
                    out.push_str(&String::from_utf8_lossy(&chunk));
                    if out.contains("CTTY_OK") {
                        break;
                    }
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    if proc.try_wait() {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        proc.stop();
        assert!(out.contains("CTTY_OK"), "child failed TIOCSCTTY, output: {out:?}");
    }

    fn write_test_ext4_image(path: &std::path::Path) {
        let f = std::fs::File::create(path).unwrap();
        f.set_len(16 * 1024 * 1024).unwrap();
        drop(f);
        let mut f = std::fs::OpenOptions::new().write(true).open(path).unwrap();
        f.seek(SeekFrom::Start(1024 + 0x38)).unwrap();
        f.write_all(&0xEF53u16.to_le_bytes()).unwrap();
    }

    #[test]
    fn bundled_alpine_remains_ready_in_catalog_after_vm_delete() {
        let dir = tempfile::tempdir().unwrap();
        let cache_dir = dir.path().join("cache");
        std::fs::create_dir_all(&cache_dir).unwrap();
        let raw_ext4 = cache_dir.join("alpine-openrc-arm64.ext4");
        write_test_ext4_image(&raw_ext4);
        let xz_status = std::process::Command::new("xz")
            .args(["-1", "-f", &raw_ext4.to_string_lossy()])
            .status()
            .unwrap();
        assert!(xz_status.success());
        let staged_xz = cache_dir.join("alpine-openrc-arm64.ext4.xz");
        assert!(staged_xz.exists());

        let rt = TerAppRuntime::init(
            dir.path().to_path_buf(),
            test_probe_input("/nonexistent"),
            Some(staged_xz.to_string_lossy().into_owned()),
        );
        assert!(!staged_xz.exists(), "staged cache .xz should be cleaned after extract");
        let base_disk = dir.path().join("images").join("alpine-openrc-arm64.ext4");
        assert!(base_disk.exists());
        assert_eq!(inspect_disk(&base_disk).format, "ext4");

        let vm = rt
            .list_vms()
            .into_iter()
            .find(|v| v.id == "alpine-openrc-default")
            .expect("default alpine openrc VM should exist");
        assert_eq!(vm.distro_id, "alpine-openrc-arm64");
        assert_eq!(vm.init_mode, "openrc");
        assert!(vm.net_enabled);
        assert!(vm.disk_path.contains("/disks/"));

        rt.delete_vm("alpine-openrc-default").unwrap();
        assert!(!rt.list_vms().iter().any(|v| v.id == "alpine-openrc-default"));
        assert!(base_disk.exists(), "deleting VM must preserve bundled base disk");
        assert!(rt.delete_base_image("alpine-openrc-arm64").is_err());

        let alpine = rt
            .distro_catalog()
            .into_iter()
            .find(|c| c.id == "alpine-openrc-arm64")
            .unwrap();
        assert!(alpine.downloaded && alpine.builtin);
        assert_eq!(alpine.disk_format, "ext4");
        assert_eq!(
            alpine.local_path.as_deref(),
            Some(base_disk.to_string_lossy().as_ref())
        );
    }

    #[test]
    fn first_launch_creates_only_alpine_and_reinit_stays_empty_after_delete_all() {
        let dir = tempfile::tempdir().unwrap();
        let src_dir = dir.path().join("src");
        std::fs::create_dir_all(&src_dir).unwrap();
        let raw_ext4 = src_dir.join("alpine-openrc-arm64.ext4");
        write_test_ext4_image(&raw_ext4);

        let rt1 = TerAppRuntime::init(
            dir.path().to_path_buf(),
            test_probe_input("/nonexistent"),
            Some(raw_ext4.to_string_lossy().into_owned()),
        );
        let vms1 = rt1.list_vms();
        assert_eq!(vms1.len(), 1);
        assert_eq!(vms1[0].id, "alpine-openrc-default");
        assert_eq!(vms1[0].init_mode, "openrc");
        assert!(vms1[0].net_enabled);
        assert!(vms1[0].disk_size_mb >= 1024);
        assert!(VmProfile::store_path(dir.path()).exists());

        rt1.delete_vm("alpine-openrc-default").unwrap();
        assert!(rt1.list_vms().is_empty());
        drop(rt1);

        let rt2 = TerAppRuntime::init(
            dir.path().to_path_buf(),
            test_probe_input("/nonexistent"),
            Some(raw_ext4.to_string_lossy().into_owned()),
        );
        assert!(rt2.list_vms().is_empty(), "re-init must stay empty after deleting all VMs");
        let alpine = rt2
            .distro_catalog()
            .into_iter()
            .find(|c| c.id == "alpine-openrc-arm64")
            .unwrap();
        assert!(alpine.downloaded && alpine.builtin);
    }

    #[test]
    fn base_image_and_vm_lifecycles_are_independent() {
        let dir = tempfile::tempdir().unwrap();
        let rt = TerAppRuntime::init(
            dir.path().to_path_buf(),
            test_probe_input("/nonexistent"),
            None,
        );
        let dl_dir = dir.path().join("downloads");
        std::fs::create_dir_all(&dl_dir).unwrap();
        let dl_raw = dl_dir.join("debian-13-nocloud-arm64.raw");
        let f = std::fs::File::create(&dl_raw).unwrap();
        f.set_len(16 * 1024 * 1024).unwrap();
        drop(f);
        let mut f = std::fs::OpenOptions::new().write(true).open(&dl_raw).unwrap();
        f.seek(SeekFrom::Start(512)).unwrap();
        f.write_all(b"EFI PART").unwrap();
        drop(f);

        let registered = rt
            .register_base_image("debian-13-nocloud-arm64", &dl_raw.to_string_lossy())
            .unwrap();
        assert!(registered.downloaded);
        let base_path = std::path::PathBuf::from(registered.local_path.unwrap());
        assert!(base_path.starts_with(dir.path().join("images")));
        assert!(rt.list_vms().is_empty(), "registering base must not create VM");

        let vm1 = rt
            .create_vm("Deb 1", "debian-13-nocloud-arm64", BackendKind::UmlArm64, 1, 1024, 64, true)
            .unwrap();
        let vm1_disk = std::path::PathBuf::from(&vm1.disk_path);
        assert!(vm1_disk.exists());

        rt.delete_vm(&vm1.id).unwrap();
        assert!(!vm1_disk.exists());
        assert!(base_path.exists(), "deleting VM must NOT delete base image");

        let vm2 = rt
            .create_vm("Deb 2", "debian-13-nocloud-arm64", BackendKind::UmlArm64, 1, 1024, 64, true)
            .unwrap();
        let vm2_disk = std::path::PathBuf::from(&vm2.disk_path);
        assert!(vm2_disk.exists());

        rt.delete_base_image("debian-13-nocloud-arm64").unwrap();
        assert!(!base_path.exists());
        assert!(vm2_disk.exists(), "deleting base image must NOT delete VM disk");
        assert_eq!(inspect_disk(&vm2_disk).format, "GPT (raw)");
        assert!(rt.list_vms().iter().any(|v| v.id == vm2.id));
    }

    #[test]
    fn custom_base_import_create_vm_and_delete() {
        let dir = tempfile::tempdir().unwrap();
        let src_file = dir.path().join("armbian-uefi.raw");
        let f = std::fs::File::create(&src_file).unwrap();
        f.set_len(2 * 1024 * 1024).unwrap();
        drop(f);
        let mut f = std::fs::OpenOptions::new().write(true).open(&src_file).unwrap();
        f.seek(SeekFrom::Start(512)).unwrap();
        f.write_all(b"EFI PART").unwrap();
        drop(f);

        let rt = TerAppRuntime::init(
            dir.path().to_path_buf(),
            test_probe_input("/nonexistent"),
            None,
        );
        let imported = rt
            .import_custom_base("Armbian Bookworm Custom", &src_file.to_string_lossy())
            .unwrap();
        assert!(imported.downloaded && imported.custom);
        let base_path = std::path::PathBuf::from(imported.local_path.unwrap());
        assert!(base_path.exists());
        assert!(!CustomBaseEntry::load_all(&dir.path().join("images")).is_empty());

        let vm = rt
            .create_vm("My Armbian", &imported.id, BackendKind::UmlArm64, 1, 1024, 64, true)
            .unwrap();
        let vm_disk = std::path::PathBuf::from(&vm.disk_path);
        assert!(vm_disk.exists());

        rt.delete_base_image(&imported.id).unwrap();
        assert!(!base_path.exists());
        assert!(CustomBaseEntry::load_all(&dir.path().join("images")).is_empty());
        assert!(vm_disk.exists());
        assert_eq!(inspect_disk(&vm_disk).format, "GPT (raw)");
    }

    #[test]
    fn sparse_copy_file_preserves_bytes_and_zero_holes() {
        use crate::disk::sparse_copy_file;
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src.raw");
        let dst = dir.path().join("dst.raw");
        let mut data = vec![0u8; 64 * 1024 * 4 + 123];
        data[5..12].copy_from_slice(b"HEADER!");
        data[64 * 1024 * 2 + 100..64 * 1024 * 2 + 106].copy_from_slice(b"MIDDLE");
        std::fs::write(&src, &data).unwrap();

        let info = sparse_copy_file(&src, &dst).unwrap();
        assert_eq!(info.size_bytes, data.len() as u64);
        assert_eq!(std::fs::read(&dst).unwrap(), data);
    }

    #[test]
    fn xz_base_import_auto_decompresses_and_detects_gpt_partition_2() {
        use lzma_rust2::{XzOptions, XzWriter};
        let dir = tempfile::tempdir().unwrap();
        let lib_dir = dir.path().join("libs");
        std::fs::create_dir_all(&lib_dir).unwrap();
        std::fs::write(lib_dir.join("libuml_kernel.so"), b"stub").unwrap();
        std::fs::write(lib_dir.join("libuml_stub.so"), b"stub").unwrap();

        let mut img = vec![0u8; 2 * 1024 * 1024];
        // Minimal GPT header at LBA 1 (offset 512)
        img[512..520].copy_from_slice(b"EFI PART");
        img[512 + 72..512 + 80].copy_from_slice(&2u64.to_le_bytes()); // partition_entries_lba
        img[512 + 80..512 + 84].copy_from_slice(&128u32.to_le_bytes()); // num_entries
        img[512 + 84..512 + 88].copy_from_slice(&128u32.to_le_bytes()); // entry_size

        // Partition 1 (EFI, non-ext4) at LBA 64..127
        let e1 = 1024;
        img[e1..e1 + 16].fill(1);
        img[e1 + 32..e1 + 40].copy_from_slice(&64u64.to_le_bytes());
        img[e1 + 40..e1 + 48].copy_from_slice(&127u64.to_le_bytes());

        // Partition 2 (ext4 rootfs) at LBA 128..4095
        let e2 = 1024 + 128;
        img[e2..e2 + 16].fill(2);
        img[e2 + 32..e2 + 40].copy_from_slice(&128u64.to_le_bytes());
        img[e2 + 40..e2 + 48].copy_from_slice(&4095u64.to_le_bytes());
        let p2_off = 128usize * 512;
        img[p2_off + 1024 + 0x38..p2_off + 1024 + 0x3A].copy_from_slice(&0xEF53u16.to_le_bytes());

        let xz_path = dir.path().join("armbian-uefi.img.xz");
        let xz_file = std::fs::File::create(&xz_path).unwrap();
        let mut writer = XzWriter::new(xz_file, XzOptions::with_preset(1)).unwrap();
        writer.write_all(&img).unwrap();
        let _ = writer.finish().unwrap();

        let rt = TerAppRuntime::init(
            dir.path().to_path_buf(),
            test_probe_input(&lib_dir.to_string_lossy()),
            None,
        );
        let imported = rt
            .import_custom_base("Armbian UEFI", &xz_path.to_string_lossy())
            .unwrap();
        let base_path = std::path::PathBuf::from(imported.local_path.unwrap());
        let info = inspect_disk(&base_path);
        assert_eq!(info.format, "GPT (raw)");
        assert_eq!(info.root_partition, Some(2));
        assert_eq!(info.size_bytes, img.len() as u64);

        let vm = rt
            .create_vm("Armbian", &imported.id, BackendKind::UmlArm64, 1, 1024, 64, true)
            .unwrap();
        let (_, args, _) = build_uml_invocation(
            &vm,
            &lib_dir.to_string_lossy(),
            &dir.path().to_string_lossy(),
            None,
        )
        .unwrap();
        assert!(args.contains(&"root=/dev/ubda2".to_string()), "args={args:?}");
        assert!(args.contains(&"init=/bin/bash".to_string()), "args={args:?}");
    }

    #[test]
    fn qcow2_import_is_rejected_cleanly() {
        let dir = tempfile::tempdir().unwrap();
        let qcow_path = dir.path().join("bad.qcow2");
        let mut data = vec![0u8; 2 * 1024 * 1024];
        data[0..4].copy_from_slice(b"QFI\xfb");
        std::fs::write(&qcow_path, data).unwrap();

        let rt = TerAppRuntime::init(
            dir.path().to_path_buf(),
            test_probe_input("/nonexistent"),
            None,
        );
        let err = rt
            .import_custom_base("Bad QCOW2", &qcow_path.to_string_lossy())
            .unwrap_err();
        assert!(err.contains("QCOW2"), "unexpected error: {err}");
        assert!(CustomBaseEntry::load_all(&dir.path().join("images")).is_empty());
    }

    #[test]
    fn systemd_fast_mode_generates_valid_shell_and_optimizations() {
        use crate::backend::uml::{build_uml_invocation, generate_uml_boot_script};
        assert_eq!(normalize_init_mode("").unwrap(), "fast_shell");
        assert_eq!(normalize_init_mode("bash").unwrap(), "fast_shell");
        assert_eq!(normalize_init_mode("systemd").unwrap(), "systemd_fast");
        assert_eq!(normalize_init_mode("systemd_fast").unwrap(), "systemd_fast");
        assert_eq!(normalize_init_mode("openrc").unwrap(), "openrc");
        assert_eq!(normalize_init_mode("openrc_fast").unwrap(), "openrc");
        assert_eq!(normalize_init_mode("rc").unwrap(), "openrc");
        assert!(normalize_init_mode("runit").is_err());
        assert_eq!(default_init_mode_for_distro("alpine-openrc-arm64"), "openrc");
        assert_eq!(default_init_mode_for_distro("alpine-custom"), "openrc");
        assert_eq!(default_init_mode_for_distro("alpine-uml-instant"), "fast_shell");
        assert_eq!(default_init_mode_for_distro("debian-13-nocloud-arm64"), "fast_shell");

        let dir = tempfile::tempdir().unwrap();
        let lib_dir = dir.path().join("libs");
        let images_dir = dir.path().join("images");
        std::fs::create_dir_all(&lib_dir).unwrap();
        std::fs::create_dir_all(&images_dir).unwrap();
        std::fs::write(lib_dir.join("libuml_kernel.so"), b"stub").unwrap();
        std::fs::write(lib_dir.join("libuml_stub.so"), b"stub").unwrap();

        let base_raw = images_dir.join("debian-13-nocloud-arm64.raw");
        let f = std::fs::File::create(&base_raw).unwrap();
        f.set_len(16 * 1024 * 1024).unwrap();
        drop(f);
        let mut f = std::fs::OpenOptions::new().write(true).open(&base_raw).unwrap();
        f.seek(SeekFrom::Start(512)).unwrap();
        f.write_all(b"EFI PART").unwrap();
        drop(f);

        let rt = TerAppRuntime::init(
            dir.path().to_path_buf(),
            test_probe_input(&lib_dir.to_string_lossy()),
            None,
        );
        let vm = rt
            .create_vm("Deb SD", "debian-13-nocloud-arm64", BackendKind::UmlArm64, 1, 1024, 64, true)
            .unwrap();
        let updated = rt
            .update_vm_settings(
                &vm.id,
                VmSettingsUpdate {
                    init_mode: Some("systemd_fast".into()),
                    cmdline: Some("init=/sbin/init".into()),
                    shared_folder_enabled: Some(true),
                    extra_env: Some("FOO=bar".into()),
                    startup_cmd: Some("echo SD_READY".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(updated.init_mode, "systemd_fast");

        let (_, args, _) = build_uml_invocation(
            &updated,
            &lib_dir.to_string_lossy(),
            &dir.path().to_string_lossy(),
            None,
        )
        .unwrap();
        assert!(args.contains(&"init=/bin/bash".to_string()), "args={args:?}");
        assert!(args.iter().any(|a| a.starts_with("ubd1r=") && a.ends_with(&format!("uml_boot/{}/boot.img", updated.id))));

        let sd_script = generate_uml_boot_script(&updated, true, true, 80, 24);
        assert!(sd_script.contains("Storage=volatile"));
        assert!(sd_script.contains("DefaultTimeoutStartSec=10s"));
        assert!(sd_script.contains("DefaultDeviceTimeoutSec=10s"));
        assert!(sd_script.contains("10-cinux-vec0.network"));
        assert!(sd_script.contains("systemd-gpt-auto-generator"));
        assert!(sd_script.contains("60-cinux-ubd.rules"));
        assert!(sd_script.contains("/etc/fstab.cinux.orig"));
        assert!(sd_script.contains("cinux-disabled"));
        assert!(sd_script.contains("rm -f /root/.not_logged_in_yet"));
        assert!(sd_script.contains("cinux-setup.service"));
        assert!(sd_script.contains("cinux-console.service"));
        assert!(sd_script.contains("StandardInput=tty-force"));
        assert!(sd_script.contains("Type=simple"));
        assert!(sd_script.contains("cinux-console.sh"));
        assert!(sd_script.contains("cinux-emergency.sh"));
        assert!(sd_script.contains("emergency.service"));
        assert!(sd_script.contains("TTYVHangup=no"));
        assert!(sd_script.contains("systemd-networkd-wait-online.service"));
        assert!(sd_script.contains("systemd-fsck-root.service"));
        assert!(sd_script.contains("armbian-zram-config.service"));
        assert!(sd_script.contains("cloud-init.service"));
        assert!(sd_script.contains("exec \"$_SD_BIN\" --unit=multi-user.target"));
        assert!(sd_script.contains("lanjut dengan Fast Shell"));
        assert!(sd_script.contains("ip_forward"));
        assert!(sd_script.contains("MASQUERADE"));

        let mut fast_vm = updated.clone();
        fast_vm.init_mode = "fast_shell".into();
        let fast_script = generate_uml_boot_script(&fast_vm, true, true, 80, 24);

        for (label, script) in [("fast_shell", &fast_script), ("systemd_fast", &sd_script)] {
            let script_file = dir.path().join(format!("{label}.sh"));
            std::fs::write(&script_file, script).unwrap();
            let out = std::process::Command::new("/bin/sh")
                .args(["-n", &script_file.to_string_lossy()])
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{label} failed /bin/sh -n: {}",
                String::from_utf8_lossy(&out.stderr)
            );
        }

        // Syntax-check all three inner generated scripts
        for (marker, end_marker, fname) in [
            (
                "cat <<'CINUX_SETUP_EOF' > /usr/local/sbin/cinux-setup.sh\n",
                "\nCINUX_SETUP_EOF\n",
                "cinux-setup.sh",
            ),
            (
                "cat <<'CINUX_CON_SH_EOF' > /usr/local/sbin/cinux-console.sh\n",
                "\nCINUX_CON_SH_EOF\n",
                "cinux-console.sh",
            ),
            (
                "cat <<'CINUX_EMERG_SH_EOF' > /usr/local/sbin/cinux-emergency.sh\n",
                "\nCINUX_EMERG_SH_EOF\n",
                "cinux-emergency.sh",
            ),
        ] {
            let start = sd_script.find(marker).unwrap() + marker.len();
            let end = sd_script[start..].find(end_marker).unwrap() + start;
            let file_path = dir.path().join(fname);
            std::fs::write(&file_path, &sd_script[start..end]).unwrap();
            let out = std::process::Command::new("/bin/sh")
                .args(["-n", &file_path.to_string_lossy()])
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{fname} failed /bin/sh -n: {}",
                String::from_utf8_lossy(&out.stderr)
            );
        }

        // Run the generated /etc/fstab sanitizer against a temp file and verify idempotency
        let fstab_start = sd_script.find("  if [ -f /etc/fstab ]; then\n").unwrap();
        let fstab_end = sd_script[fstab_start..]
            .find("  rm -f /root/.not_logged_in_yet")
            .unwrap()
            + fstab_start;
        let test_fstab = dir.path().join("fstab");
        let sanitizer = sd_script[fstab_start..fstab_end]
            .replace("/etc/fstab", &test_fstab.to_string_lossy());
        let initial_fstab = "\
# Armbian/Debian sample fstab
UUID=1111-2222 /boot/efi vfat defaults 0 2
UUID=aaaa-bbbb / ext4 defaults,noatime 0 1
UUID=cccc-dddd none swap sw 0 0
tmpfs /tmp tmpfs defaults,nosuid 0 0
UUID=eeee-ffff /data ext4 defaults,nofail 0 2
";
        std::fs::write(&test_fstab, initial_fstab).unwrap();
        let san_file = dir.path().join("sanitize_fstab.sh");
        std::fs::write(&san_file, &sanitizer).unwrap();

        let run1 = std::process::Command::new("/bin/sh")
            .arg(&san_file)
            .output()
            .unwrap();
        assert!(run1.status.success(), "fstab sanitizer run1 failed: {}", String::from_utf8_lossy(&run1.stderr));
        let pass1 = std::fs::read_to_string(&test_fstab).unwrap();
        assert!(dir.path().join("fstab.cinux.orig").exists());
        assert!(pass1.contains("# cinux-disabled: UUID=1111-2222 /boot/efi vfat defaults 0 2"));
        assert!(pass1.contains("# cinux-disabled: UUID=aaaa-bbbb / ext4 defaults,noatime 0 1"));
        assert!(pass1.contains("# cinux-disabled: UUID=cccc-dddd none swap sw 0 0"));
        assert!(pass1.contains("tmpfs /tmp tmpfs defaults,nosuid,nofail 0 0"), "got:\n{pass1}");
        assert!(pass1.contains("UUID=eeee-ffff /data ext4 defaults,nofail 0 0"), "got:\n{pass1}");

        let run2 = std::process::Command::new("/bin/sh")
            .arg(&san_file)
            .output()
            .unwrap();
        assert!(run2.status.success(), "fstab sanitizer run2 failed: {}", String::from_utf8_lossy(&run2.stderr));
        let pass2 = std::fs::read_to_string(&test_fstab).unwrap();
        assert_eq!(pass1, pass2, "fstab sanitizer must be idempotent");
        assert_eq!(
            std::fs::read_to_string(dir.path().join("fstab.cinux.orig")).unwrap(),
            initial_fstab
        );
    }

    #[test]
    fn openrc_mode_generates_valid_shell_and_inittab() {
        use crate::backend::uml::{build_uml_invocation, generate_uml_boot_script};

        let dir = tempfile::tempdir().unwrap();
        let lib_dir = dir.path().join("libs");
        std::fs::create_dir_all(&lib_dir).unwrap();
        std::fs::write(lib_dir.join("libuml_kernel.so"), b"stub").unwrap();
        std::fs::write(lib_dir.join("libuml_stub.so"), b"stub").unwrap();

        let disk = dir.path().join("alpine.ext4");
        write_test_ext4_image(&disk);

        let mut vm = sample_vm("alp-orc", "alpine-openrc-arm64");
        vm.disk_path = disk.to_string_lossy().into_owned();
        vm.init_mode = "openrc".into();
        vm.net_enabled = true;
        vm.shared_folder_enabled = true;
        vm.auto_bootstrap = true;
        vm.extra_env = "ALP=1".into();
        vm.startup_cmd = "echo ORC_READY".into();

        let (_, args, _) = build_uml_invocation(
            &vm,
            &lib_dir.to_string_lossy(),
            &dir.path().to_string_lossy(),
            None,
        )
        .unwrap();
        assert!(args.contains(&"init=/bin/sh".to_string()), "args={args:?}");
        assert!(args.iter().any(|a| a.starts_with("ubd1r=") && a.ends_with("uml_boot/alp-orc/boot.img")));

        let script = generate_uml_boot_script(&vm, true, true, 80, 24);
        assert!(script.contains("rc_sys=\"uml\""));
        assert!(script.contains("/etc/init.d/cinux-setup"));
        assert!(script.contains("provide net"));
        assert!(script.contains("tty0::respawn:/usr/local/sbin/cinux-console.sh"));
        assert!(script.contains("exec /sbin/init"));
        assert!(script.contains("resize2fs"));
        assert!(script.contains("/etc/fstab.cinux.orig"));
        assert!(script.contains("lanjut dengan Fast Shell"));
        assert!(script.contains("ip_forward"));
        assert!(script.contains("MASQUERADE"));

        let script_file = dir.path().join("openrc_boot.sh");
        std::fs::write(&script_file, &script).unwrap();
        let out = std::process::Command::new("/bin/sh")
            .args(["-n", &script_file.to_string_lossy()])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "openrc boot script failed /bin/sh -n: {}",
            String::from_utf8_lossy(&out.stderr)
        );

        for (marker, end_marker, fname, replace_shebang) in [
            (
                "cat <<'CINUX_SETUP_EOF' > /usr/local/sbin/cinux-setup.sh\n",
                "\nCINUX_SETUP_EOF\n",
                "cinux-setup.sh",
                false,
            ),
            (
                "cat <<'CINUX_CON_SH_EOF' > /usr/local/sbin/cinux-console.sh\n",
                "\nCINUX_CON_SH_EOF\n",
                "cinux-console.sh",
                false,
            ),
            (
                "cat <<'CINUX_ORC_SETUP_EOF' > /etc/init.d/cinux-setup\n",
                "\nCINUX_ORC_SETUP_EOF\n",
                "cinux-setup.initd",
                true,
            ),
        ] {
            let start = script.find(marker).unwrap() + marker.len();
            let end = script[start..].find(end_marker).unwrap() + start;
            let mut body = script[start..end].to_string();
            if replace_shebang {
                body = body.replacen("#!/sbin/openrc-run", "#!/bin/sh", 1);
            }
            let file_path = dir.path().join(fname);
            std::fs::write(&file_path, body).unwrap();
            let out = std::process::Command::new("/bin/sh")
                .args(["-n", &file_path.to_string_lossy()])
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{fname} failed /bin/sh -n: {}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
    }

    #[test]
    fn bundled_alpine_openrc_asset_extracts_as_ext4() {
        let asset = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../android/app/src/main/assets/alpine-openrc-arm64.ext4.xz");
        if !asset.exists() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let out_disk = dir.path().join("alpine-openrc-arm64.ext4");
        let info = crate::disk::extract_xz_disk(&asset, &out_disk).unwrap();
        assert_eq!(info.format, "ext4");
        assert!(info.size_mb >= 512, "expected >=512 MiB disk, got {}", info.size_mb);
    }

    #[test]
    fn detect_root_partition_picks_largest_ext4_over_small_boot_partition() {
        let dir = tempfile::tempdir().unwrap();

        // GPT: part 1 = FAT32 (no ext4 magic), part 2 = small ext4 /boot, part 3 = larger ext4 /
        let gpt_path = dir.path().join("gpt-multi.raw");
        let mut gpt = vec![0u8; 3 * 1024 * 1024];
        gpt[512..520].copy_from_slice(b"EFI PART");
        gpt[512 + 72..512 + 80].copy_from_slice(&2u64.to_le_bytes());
        gpt[512 + 80..512 + 84].copy_from_slice(&128u32.to_le_bytes());
        gpt[512 + 84..512 + 88].copy_from_slice(&128u32.to_le_bytes());

        // Partition 1 (EFI, non-ext4): LBA 64..127 (64 sectors)
        let e1 = 1024;
        gpt[e1..e1 + 16].fill(1);
        gpt[e1 + 32..e1 + 40].copy_from_slice(&64u64.to_le_bytes());
        gpt[e1 + 40..e1 + 48].copy_from_slice(&127u64.to_le_bytes());

        // Partition 2 (small ext4 /boot): LBA 128..383 (256 sectors)
        let e2 = 1024 + 128;
        gpt[e2..e2 + 16].fill(2);
        gpt[e2 + 32..e2 + 40].copy_from_slice(&128u64.to_le_bytes());
        gpt[e2 + 40..e2 + 48].copy_from_slice(&383u64.to_le_bytes());
        let p2_off = 128usize * 512;
        gpt[p2_off + 1024 + 0x38..p2_off + 1024 + 0x3A].copy_from_slice(&0xEF53u16.to_le_bytes());

        // Partition 3 (large ext4 /): LBA 384..6143 (5760 sectors)
        let e3 = 1024 + 256;
        gpt[e3..e3 + 16].fill(3);
        gpt[e3 + 32..e3 + 40].copy_from_slice(&384u64.to_le_bytes());
        gpt[e3 + 40..e3 + 48].copy_from_slice(&6143u64.to_le_bytes());
        let p3_off = 384usize * 512;
        gpt[p3_off + 1024 + 0x38..p3_off + 1024 + 0x3A].copy_from_slice(&0xEF53u16.to_le_bytes());

        std::fs::write(&gpt_path, &gpt).unwrap();
        let gpt_info = inspect_disk(&gpt_path);
        assert_eq!(gpt_info.format, "GPT (raw)");
        assert_eq!(gpt_info.root_partition, Some(3));

        // MBR: part 1 = small ext4 /boot (256 sectors), part 2 = large ext4 / (5760 sectors)
        let mbr_path = dir.path().join("mbr-multi.raw");
        let mut mbr = vec![0u8; 3 * 1024 * 1024];
        mbr[510] = 0x55;
        mbr[511] = 0xAA;

        let m1 = 446;
        mbr[m1 + 4] = 0x83;
        mbr[m1 + 8..m1 + 12].copy_from_slice(&128u32.to_le_bytes());
        mbr[m1 + 12..m1 + 16].copy_from_slice(&256u32.to_le_bytes());
        mbr[128 * 512 + 1024 + 0x38..128 * 512 + 1024 + 0x3A]
            .copy_from_slice(&0xEF53u16.to_le_bytes());

        let m2 = 446 + 16;
        mbr[m2 + 4] = 0x83;
        mbr[m2 + 8..m2 + 12].copy_from_slice(&384u32.to_le_bytes());
        mbr[m2 + 12..m2 + 16].copy_from_slice(&5760u32.to_le_bytes());
        mbr[384 * 512 + 1024 + 0x38..384 * 512 + 1024 + 0x3A]
            .copy_from_slice(&0xEF53u16.to_le_bytes());

        std::fs::write(&mbr_path, &mbr).unwrap();
        let mbr_info = inspect_disk(&mbr_path);
        assert_eq!(mbr_info.format, "MBR (raw)");
        assert_eq!(mbr_info.root_partition, Some(2));
    }

    #[test]
    fn format_utc_datetime_and_boot_script_sync_host_clock() {
        use crate::backend::uml::{format_utc_datetime, generate_uml_boot_script_with_epoch};

        assert_eq!(format_utc_datetime(0), "1970-01-01 00:00:00");
        assert_eq!(format_utc_datetime(1_709_164_800), "2024-02-29 00:00:00");
        assert_eq!(format_utc_datetime(1_798_240_913), "2026-12-25 23:21:53");

        let dir = tempfile::tempdir().unwrap();
        let mut fast_vm = sample_vm("clk-fast", "debian-13-nocloud-arm64");
        fast_vm.init_mode = "fast_shell".into();
        let fast_script = generate_uml_boot_script_with_epoch(
            &fast_vm,
            true,
            false,
            80,
            24,
            1_798_240_913,
        );
        assert!(fast_script.contains("date -u -s \"@1798240913\""));
        assert!(fast_script.contains("date -u -s \"2026-12-25 23:21:53\""));
        assert!(fast_script.contains("Waktu sistem:"));

        let mut sd_vm = fast_vm.clone();
        sd_vm.init_mode = "systemd_fast".into();
        let sd_script = generate_uml_boot_script_with_epoch(
            &sd_vm,
            true,
            false,
            80,
            24,
            1_798_240_913,
        );
        assert!(sd_script.contains("date -u -s \"@1798240913\""));
        assert!(sd_script.contains("date -u -s \"2026-12-25 23:21:53\""));
        assert!(sd_script.contains("[ -f /etc/fake-hwclock.data ] && printf '%s\\n' '2026-12-25 23:21:53' > /etc/fake-hwclock.data"));
        assert!(sd_script.contains("fake-hwclock.service"));
        assert!(sd_script.contains("if [ -L /etc/systemd/system/systemd-timesyncd.service ]"));
        let mask_line = sd_script
            .lines()
            .find(|l| l.trim_start().starts_with("for _u in "))
            .expect("mask loop missing");
        assert!(
            !mask_line.contains("systemd-timesyncd.service"),
            "systemd-timesyncd.service must not be masked: {mask_line}"
        );
        assert!(mask_line.contains("fake-hwclock.service"));
        assert!(sd_script.contains("_now=\"$(date +%s 2>/dev/null || echo 0)\""));
        assert!(sd_script.contains("if [ \"$_now\" -lt 1798240913 ] 2>/dev/null; then"));
        assert!(sd_script.contains("Waktu sistem: %s\\n' \"$(date -u '+%Y-%m-%d %H:%M:%S UTC' 2>/dev/null || true)\" >> /run/cinux-banner.txt"));

        for (label, script) in [("fast_clk", &fast_script), ("sd_clk", &sd_script)] {
            let p = dir.path().join(format!("{label}.sh"));
            std::fs::write(&p, script).unwrap();
            let out = std::process::Command::new("/bin/sh")
                .args(["-n", &p.to_string_lossy()])
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{label} failed /bin/sh -n: {}",
                String::from_utf8_lossy(&out.stderr)
            );
        }

        let marker = "cat <<'CINUX_SETUP_EOF' > /usr/local/sbin/cinux-setup.sh\n";
        let start = sd_script.find(marker).unwrap() + marker.len();
        let end = sd_script[start..].find("\nCINUX_SETUP_EOF\n").unwrap() + start;
        let setup_body = &sd_script[start..end];
        assert!(setup_body.contains("if [ \"$_now\" -lt 1798240913 ] 2>/dev/null; then"));
        assert!(setup_body.contains("Waktu sistem:"));
        let setup_p = dir.path().join("cinux-setup-clk.sh");
        std::fs::write(&setup_p, setup_body).unwrap();
        let out = std::process::Command::new("/bin/sh")
            .args(["-n", &setup_p.to_string_lossy()])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "cinux-setup.sh failed /bin/sh -n: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    #[test]
    fn debian_docker_supports_systemd_fast_and_auto_installs_systemd() {
        use crate::backend::uml::{build_uml_invocation, generate_uml_boot_script};

        let dir = tempfile::tempdir().unwrap();
        let lib_dir = dir.path().join("libs");
        std::fs::create_dir_all(&lib_dir).unwrap();
        std::fs::write(lib_dir.join("libuml_kernel.so"), b"stub").unwrap();
        std::fs::write(lib_dir.join("libuml_stub.so"), b"stub").unwrap();

        let disk = dir.path().join("debian-docker.ext4");
        write_test_ext4_image(&disk);

        let mut vm = sample_vm("deb-sd", "debian-12-uml-docker");
        vm.disk_path = disk.to_string_lossy().into_owned();
        vm.cmdline = "init=/umarm-init".into();
        vm.net_enabled = true;
        vm.auto_bootstrap = true;
        vm.init_mode = "systemd_fast".into();

        let (_, args_sd, _) = build_uml_invocation(
            &vm,
            &lib_dir.to_string_lossy(),
            &dir.path().to_string_lossy(),
            None,
        )
        .unwrap();
        assert!(args_sd.contains(&"init=/bin/bash".to_string()), "args={args_sd:?}");
        assert!(!args_sd.contains(&"init=/umarm-init".to_string()), "args={args_sd:?}");
        assert!(args_sd.iter().any(|a| a.starts_with("ubd1r=") && a.ends_with("uml_boot/deb-sd/boot.img")));

        let mut orc_vm = vm.clone();
        orc_vm.init_mode = "openrc".into();
        let (_, args_orc, _) = build_uml_invocation(
            &orc_vm,
            &lib_dir.to_string_lossy(),
            &dir.path().to_string_lossy(),
            None,
        )
        .unwrap();
        assert!(args_orc.contains(&"init=/bin/sh".to_string()), "args={args_orc:?}");
        assert!(args_orc.iter().any(|a| a.starts_with("ubd1r=") && a.ends_with("uml_boot/deb-sd/boot.img")));

        let sd_online = generate_uml_boot_script(&vm, true, true, 80, 24);
        assert!(sd_online.contains("ln -s /proc/self/fd /dev/fd"));
        assert!(sd_online.contains("systemd-machine-id-setup"));
        assert!(sd_online.contains("policy-rc.d"));
        assert!(sd_online.contains("apt-get install -y --no-install-recommends"));
        assert!(sd_online.contains("systemd systemd-sysv dbus"));
        assert!(sd_online.contains("systemctl enable --now docker"));
        assert!(sd_online.contains("bila auto-install gagal, jalankan manual"));

        let sd_offline = generate_uml_boot_script(&vm, false, true, 80, 24);
        assert!(sd_offline.contains("Net sedang MATI"));
        assert!(!sd_offline.contains("apt-get install -y --no-install-recommends"));

        let mut fast_vm = vm.clone();
        fast_vm.init_mode = "fast_shell".into();
        let fast_script = generate_uml_boot_script(&fast_vm, true, true, 80, 24);
        assert!(fast_script.contains("mount -t cgroup2 none /sys/fs/cgroup"));
        assert!(fast_script.contains("/proc/cmdline"));
        assert!(fast_script.contains("ln -s \"$_rdev\" /dev/root"));
        assert!(sd_online.contains("/proc/cmdline"));
        assert!(sd_online.contains("ln -s \"$_rdev\" /dev/root"));

        for (label, script) in [
            ("deb_sd_online", &sd_online),
            ("deb_sd_offline", &sd_offline),
            ("deb_fast", &fast_script),
        ] {
            let p = dir.path().join(format!("{label}.sh"));
            std::fs::write(&p, script).unwrap();
            let out = std::process::Command::new("/bin/sh")
                .args(["-n", &p.to_string_lossy()])
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{label} failed /bin/sh -n: {}",
                String::from_utf8_lossy(&out.stderr)
            );
        }

        for (marker, end_marker, fname) in [
            (
                "cat <<'CINUX_SETUP_EOF' > /usr/local/sbin/cinux-setup.sh\n",
                "\nCINUX_SETUP_EOF\n",
                "deb-cinux-setup.sh",
            ),
            (
                "cat <<'CINUX_CON_SH_EOF' > /usr/local/sbin/cinux-console.sh\n",
                "\nCINUX_CON_SH_EOF\n",
                "deb-cinux-console.sh",
            ),
            (
                "cat <<'CINUX_EMERG_SH_EOF' > /usr/local/sbin/cinux-emergency.sh\n",
                "\nCINUX_EMERG_SH_EOF\n",
                "deb-cinux-emergency.sh",
            ),
        ] {
            let start = sd_online.find(marker).unwrap() + marker.len();
            let end = sd_online[start..].find(end_marker).unwrap() + start;
            let file_path = dir.path().join(fname);
            std::fs::write(&file_path, &sd_online[start..end]).unwrap();
            let out = std::process::Command::new("/bin/sh")
                .args(["-n", &file_path.to_string_lossy()])
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{fname} failed /bin/sh -n: {}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
    }

    fn test_crc32_ieee(data: &[u8]) -> u32 {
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

    fn build_test_gpt_disk(size_mb: usize, extra_after_root: bool) -> Vec<u8> {
        let total_lba = (size_mb * 1024 * 1024 / 512) as u64;
        let mut img = vec![0u8; (total_lba as usize) * 512];

        // Protective MBR
        img[446 + 4] = 0xEE;
        img[446 + 8..446 + 12].copy_from_slice(&1u32.to_le_bytes());
        img[446 + 12..446 + 16].copy_from_slice(&((total_lba - 1) as u32).to_le_bytes());
        img[510] = 0x55;
        img[511] = 0xAA;

        let num_entries = 128usize;
        let entry_size = 128usize;
        let table_len = num_entries * entry_size;
        let entries_sectors = (table_len as u64) / 512;
        let backup_hdr_lba = total_lba - 1;
        let backup_entries_lba = backup_hdr_lba - entries_sectors;
        let last_usable_lba = backup_entries_lba - 1;

        let mut table = vec![0u8; table_len];
        // Part 15 (index 14): EFI at start (LBA 2048..4095)
        let e15 = 14 * entry_size;
        table[e15..e15 + 16].fill(0x11);
        table[e15 + 32..e15 + 40].copy_from_slice(&2048u64.to_le_bytes());
        table[e15 + 40..e15 + 48].copy_from_slice(&4095u64.to_le_bytes());

        // Part 1 (index 0): ext4 root (LBA 4096..10239)
        let root_last = if extra_after_root { 10239u64 } else { last_usable_lba };
        table[0..16].fill(0x22);
        table[32..40].copy_from_slice(&4096u64.to_le_bytes());
        table[40..48].copy_from_slice(&root_last.to_le_bytes());
        let root_off = 4096usize * 512;
        img[root_off + 1024 + 0x38..root_off + 1024 + 0x3A].copy_from_slice(&0xEF53u16.to_le_bytes());

        if extra_after_root {
            // Part 2 (index 1): partition placed after root
            let e2 = entry_size;
            table[e2..e2 + 16].fill(0x33);
            table[e2 + 32..e2 + 40].copy_from_slice(&10240u64.to_le_bytes());
            table[e2 + 40..e2 + 48].copy_from_slice(&last_usable_lba.to_le_bytes());
        }

        let entries_crc = test_crc32_ieee(&table);
        let mut pri = [0u8; 512];
        pri[0..8].copy_from_slice(b"EFI PART");
        pri[8..12].copy_from_slice(&0x0001_0000u32.to_le_bytes());
        pri[12..16].copy_from_slice(&92u32.to_le_bytes());
        pri[24..32].copy_from_slice(&1u64.to_le_bytes());
        pri[32..40].copy_from_slice(&backup_hdr_lba.to_le_bytes());
        pri[40..48].copy_from_slice(&34u64.to_le_bytes());
        pri[48..56].copy_from_slice(&last_usable_lba.to_le_bytes());
        pri[72..80].copy_from_slice(&2u64.to_le_bytes());
        pri[80..84].copy_from_slice(&(num_entries as u32).to_le_bytes());
        pri[84..88].copy_from_slice(&(entry_size as u32).to_le_bytes());
        pri[88..92].copy_from_slice(&entries_crc.to_le_bytes());
        let pri_crc = test_crc32_ieee(&pri[..92]);
        pri[16..20].copy_from_slice(&pri_crc.to_le_bytes());

        let mut bak = pri;
        bak[24..32].copy_from_slice(&backup_hdr_lba.to_le_bytes());
        bak[32..40].copy_from_slice(&1u64.to_le_bytes());
        bak[72..80].copy_from_slice(&backup_entries_lba.to_le_bytes());
        bak[16..20].fill(0);
        let bak_crc = test_crc32_ieee(&bak[..92]);
        bak[16..20].copy_from_slice(&bak_crc.to_le_bytes());

        img[512..1024].copy_from_slice(&pri);
        img[1024..1024 + table_len].copy_from_slice(&table);
        let bak_e_off = (backup_entries_lba as usize) * 512;
        img[bak_e_off..bak_e_off + table_len].copy_from_slice(&table);
        let bak_h_off = (backup_hdr_lba as usize) * 512;
        img[bak_h_off..bak_h_off + 512].copy_from_slice(&bak);
        img
    }

    #[test]
    fn resize_disk_expands_gpt_and_mbr_root_partitions_and_is_idempotent() {
        use crate::disk::{expand_root_partition_if_needed, resize_disk};

        let dir = tempfile::tempdir().unwrap();

        // 1. Valid GPT (EFI part 15 + ext4 root part 1) resized from 8 MiB -> 32 MiB
        let gpt_path = dir.path().join("debian-nocloud.raw");
        std::fs::write(&gpt_path, build_test_gpt_disk(8, false)).unwrap();
        let resized = resize_disk(&gpt_path, 32).unwrap();
        assert_eq!(resized.size_mb, 32);
        assert_eq!(resized.root_partition, Some(1));

        let raw = std::fs::read(&gpt_path).unwrap();
        let total_lba = (raw.len() / 512) as u64;
        let expected_bak_hdr_lba = total_lba - 1;
        let expected_bak_entries_lba = expected_bak_hdr_lba - 32;
        let expected_last_usable = expected_bak_entries_lba - 1;
        let expected_root_last = 4096 + (((expected_last_usable - 4096 + 1) & !7u64) - 1);

        let pmbr_sectors = u32::from_le_bytes(raw[446 + 12..446 + 16].try_into().unwrap()) as u64;
        assert_eq!(pmbr_sectors, total_lba - 1);

        let pri = &raw[512..1024];
        assert_eq!(u64::from_le_bytes(pri[32..40].try_into().unwrap()), expected_bak_hdr_lba);
        assert_eq!(u64::from_le_bytes(pri[48..56].try_into().unwrap()), expected_last_usable);
        let mut pri_chk = pri[..92].to_vec();
        pri_chk[16..20].fill(0);
        assert_eq!(test_crc32_ieee(&pri_chk), u32::from_le_bytes(pri[16..20].try_into().unwrap()));

        let pri_table = &raw[1024..1024 + 128 * 128];
        let root_last = u64::from_le_bytes(pri_table[40..48].try_into().unwrap());
        assert_eq!(root_last, expected_root_last);
        assert_eq!(test_crc32_ieee(pri_table), u32::from_le_bytes(pri[88..92].try_into().unwrap()));

        let bak_e_off = (expected_bak_entries_lba as usize) * 512;
        let bak_table = &raw[bak_e_off..bak_e_off + 128 * 128];
        assert_eq!(pri_table, bak_table);

        let bak_h_off = (expected_bak_hdr_lba as usize) * 512;
        let bak = &raw[bak_h_off..bak_h_off + 512];
        assert_eq!(&bak[0..8], b"EFI PART");
        assert_eq!(u64::from_le_bytes(bak[24..32].try_into().unwrap()), expected_bak_hdr_lba);
        assert_eq!(u64::from_le_bytes(bak[32..40].try_into().unwrap()), 1);
        assert_eq!(u64::from_le_bytes(bak[72..80].try_into().unwrap()), expected_bak_entries_lba);
        let mut bak_chk = bak[..92].to_vec();
        bak_chk[16..20].fill(0);
        assert_eq!(test_crc32_ieee(&bak_chk), u32::from_le_bytes(bak[16..20].try_into().unwrap()));

        // Idempotent second call
        assert!(!expand_root_partition_if_needed(&gpt_path).unwrap());

        // 2. GPT with another partition after root must refuse expansion safely
        let gpt_blocked = dir.path().join("gpt-blocked.raw");
        std::fs::write(&gpt_blocked, build_test_gpt_disk(8, true)).unwrap();
        let f = std::fs::OpenOptions::new().write(true).open(&gpt_blocked).unwrap();
        f.set_len(32 * 1024 * 1024).unwrap();
        drop(f);
        assert!(!expand_root_partition_if_needed(&gpt_blocked).unwrap());

        // 3. Valid MBR resized from 8 MiB -> 32 MiB
        let mbr_path = dir.path().join("armbian-mbr.raw");
        let mut mbr = vec![0u8; 8 * 1024 * 1024];
        mbr[446 + 4] = 0x83;
        mbr[446 + 8..446 + 12].copy_from_slice(&2048u32.to_le_bytes());
        mbr[446 + 12..446 + 16].copy_from_slice(&12288u32.to_le_bytes());
        mbr[510] = 0x55;
        mbr[511] = 0xAA;
        let root_off = 2048usize * 512;
        mbr[root_off + 1024 + 0x38..root_off + 1024 + 0x3A].copy_from_slice(&0xEF53u16.to_le_bytes());
        std::fs::write(&mbr_path, mbr).unwrap();

        let mbr_resized = resize_disk(&mbr_path, 32).unwrap();
        assert_eq!(mbr_resized.size_mb, 32);
        let mbr_raw = std::fs::read(&mbr_path).unwrap();
        let new_sectors = u32::from_le_bytes(mbr_raw[446 + 12..446 + 16].try_into().unwrap()) as u64;
        let max_lba = (32u64 * 1024 * 1024) / 512;
        assert_eq!(new_sectors, (max_lba - 2048) & !7u64);
        assert!(!expand_root_partition_if_needed(&mbr_path).unwrap());
    }

    fn test_inet_checksum(data: &[u8]) -> u16 {
        let mut sum: u32 = 0;
        let mut chunks = data.chunks_exact(2);
        for c in &mut chunks {
            sum += u16::from_be_bytes([c[0], c[1]]) as u32;
        }
        if let Some(&b) = chunks.remainder().first() {
            sum += (b as u32) << 8;
        }
        while (sum >> 16) != 0 {
            sum = (sum & 0xffff) + (sum >> 16);
        }
        !(sum as u16)
    }

    fn test_build_ip_eth(
        dst_mac: [u8; 6],
        src_mac: [u8; 6],
        src_ip: std::net::Ipv4Addr,
        dst_ip: std::net::Ipv4Addr,
        proto: u8,
        payload: &[u8],
    ) -> Vec<u8> {
        let total = (20 + payload.len()) as u16;
        let mut f = Vec::with_capacity(14 + 20 + payload.len());
        f.extend_from_slice(&dst_mac);
        f.extend_from_slice(&src_mac);
        f.extend_from_slice(&0x0800u16.to_be_bytes());
        let ip_s = f.len();
        f.extend_from_slice(&[0x45, 0x00]);
        f.extend_from_slice(&total.to_be_bytes());
        f.extend_from_slice(&1u16.to_be_bytes());
        f.extend_from_slice(&0u16.to_be_bytes());
        f.extend_from_slice(&[64, proto, 0, 0]);
        f.extend_from_slice(&src_ip.octets());
        f.extend_from_slice(&dst_ip.octets());
        let c = test_inet_checksum(&f[ip_s..ip_s + 20]);
        f[ip_s + 10..ip_s + 12].copy_from_slice(&c.to_be_bytes());
        f.extend_from_slice(payload);
        f
    }

    fn test_build_udp_eth(
        dst_mac: [u8; 6],
        src_mac: [u8; 6],
        src_ip: std::net::Ipv4Addr,
        src_port: u16,
        dst_ip: std::net::Ipv4Addr,
        dst_port: u16,
        payload: &[u8],
    ) -> Vec<u8> {
        let ulen = (8 + payload.len()) as u16;
        let mut udp = Vec::with_capacity(8 + payload.len());
        udp.extend_from_slice(&src_port.to_be_bytes());
        udp.extend_from_slice(&dst_port.to_be_bytes());
        udp.extend_from_slice(&ulen.to_be_bytes());
        udp.extend_from_slice(&[0, 0]);
        udp.extend_from_slice(payload);
        test_build_ip_eth(dst_mac, src_mac, src_ip, dst_ip, 17, &udp)
    }

    fn test_send_fd(fd: std::os::unix::io::RawFd, data: &[u8]) {
        let rc = unsafe { libc::send(fd, data.as_ptr().cast(), data.len(), 0) };
        assert_eq!(rc as usize, data.len(), "send failed: {}", std::io::Error::last_os_error());
    }

    fn test_recv_fd_timeout(fd: std::os::unix::io::RawFd, timeout_ms: i32) -> Option<Vec<u8>> {
        let mut pfd = libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        };
        let prc = unsafe { libc::poll(&mut pfd, 1, timeout_ms) };
        if prc <= 0 {
            return None;
        }
        let mut buf = vec![0u8; 65_536];
        let n = unsafe { libc::recv(fd, buf.as_mut_ptr().cast(), buf.len(), 0) };
        if n <= 0 {
            return None;
        }
        buf.truncate(n as usize);
        Some(buf)
    }

    struct TestGuestIpDev {
        rx: std::collections::VecDeque<Vec<u8>>,
        tx: std::collections::VecDeque<Vec<u8>>,
    }

    struct TestGuestRx(Vec<u8>);
    impl smoltcp::phy::RxToken for TestGuestRx {
        fn consume<R, F>(self, f: F) -> R
        where
            F: FnOnce(&[u8]) -> R,
        {
            f(&self.0)
        }
    }

    struct TestGuestTx<'a>(&'a mut std::collections::VecDeque<Vec<u8>>);
    impl<'a> smoltcp::phy::TxToken for TestGuestTx<'a> {
        fn consume<R, F>(self, len: usize, f: F) -> R
        where
            F: FnOnce(&mut [u8]) -> R,
        {
            let mut b = vec![0u8; len];
            let r = f(&mut b);
            self.0.push_back(b);
            r
        }
    }

    impl smoltcp::phy::Device for TestGuestIpDev {
        type RxToken<'a> = TestGuestRx where Self: 'a;
        type TxToken<'a> = TestGuestTx<'a> where Self: 'a;
        fn receive(&mut self, _: smoltcp::time::Instant) -> Option<(Self::RxToken<'_>, Self::TxToken<'_>)> {
            let p = self.rx.pop_front()?;
            Some((TestGuestRx(p), TestGuestTx(&mut self.tx)))
        }
        fn transmit(&mut self, _: smoltcp::time::Instant) -> Option<Self::TxToken<'_>> {
            Some(TestGuestTx(&mut self.tx))
        }
        fn capabilities(&self) -> smoltcp::phy::DeviceCapabilities {
            let mut c = smoltcp::phy::DeviceCapabilities::default();
            c.medium = smoltcp::phy::Medium::Ip;
            c.max_transmission_unit = 1500;
            c
        }
    }

    #[test]
    fn uml_net_arp_and_gateway_icmp_echo() {
        use crate::backend::uml_net::{
            create_uml_net_socketpair, UmlNetBridge, UmlNetConfig, DEFAULT_GATEWAY_MAC,
        };
        use std::net::Ipv4Addr;
        use std::os::unix::io::AsRawFd;

        let (host_fd, guest_fd) = create_uml_net_socketpair().unwrap();
        let cfg = UmlNetConfig {
            guest_ip: Ipv4Addr::new(10, 0, 2, 15),
            gateway_ip: Ipv4Addr::new(10, 0, 2, 2),
            guest_mac: [0x02, 0, 0, 0, 0, 1],
            gateway_mac: DEFAULT_GATEWAY_MAC,
            isolate_host_loopback: false,
            port_forwards: Vec::new(),
            lan_expose: false,
        };
        let mut handle = UmlNetBridge::start(host_fd, cfg.clone()).unwrap();

        // Send ARP request for 10.0.2.2
        let mut arp = [0u8; 42];
        arp[0..6].fill(0xFF);
        arp[6..12].copy_from_slice(&cfg.guest_mac);
        arp[12..14].copy_from_slice(&0x0806u16.to_be_bytes());
        arp[14..16].copy_from_slice(&1u16.to_be_bytes());
        arp[16..18].copy_from_slice(&0x0800u16.to_be_bytes());
        arp[18] = 6;
        arp[19] = 4;
        arp[20..22].copy_from_slice(&1u16.to_be_bytes());
        arp[22..28].copy_from_slice(&cfg.guest_mac);
        arp[28..32].copy_from_slice(&cfg.guest_ip.octets());
        arp[38..42].copy_from_slice(&cfg.gateway_ip.octets());
        test_send_fd(guest_fd.as_raw_fd(), &arp);

        let arp_rep = test_recv_fd_timeout(guest_fd.as_raw_fd(), 1500).expect("ARP reply missing");
        assert_eq!(arp_rep.len(), 42);
        assert_eq!(&arp_rep[12..14], &0x0806u16.to_be_bytes());
        assert_eq!(&arp_rep[20..22], &2u16.to_be_bytes());
        assert_eq!(&arp_rep[22..28], &DEFAULT_GATEWAY_MAC);
        assert_eq!(&arp_rep[28..32], &cfg.gateway_ip.octets());

        // Send ICMP Echo Request to 10.0.2.2
        let mut icmp = vec![8u8, 0, 0, 0, 0x12, 0x34, 0x00, 0x01, b'p', b'i', b'n', b'g'];
        let ic = test_inet_checksum(&icmp);
        icmp[2..4].copy_from_slice(&ic.to_be_bytes());
        let ping_frame = test_build_ip_eth(
            cfg.gateway_mac,
            cfg.guest_mac,
            cfg.guest_ip,
            cfg.gateway_ip,
            1,
            &icmp,
        );
        test_send_fd(guest_fd.as_raw_fd(), &ping_frame);

        let pong = test_recv_fd_timeout(guest_fd.as_raw_fd(), 1500).expect("ICMP reply missing");
        assert_eq!(&pong[12..14], &0x0800u16.to_be_bytes());
        assert_eq!(pong[14 + 9], 1);
        assert_eq!(&pong[14 + 12..14 + 16], &cfg.gateway_ip.octets());
        assert_eq!(pong[14 + 20], 0); // Echo Reply
        assert_eq!(&pong[14 + 24..14 + 26], &[0x12, 0x34]);
        assert_eq!(&pong[14 + 28..14 + 32], b"ping");

        handle.stop();
    }

    #[test]
    fn uml_net_full_cone_udp_multicast_drop_and_rebind() {
        use crate::backend::uml_net::{
            create_uml_net_socketpair, UmlNetBridge, UmlNetConfig, DEFAULT_GATEWAY_MAC,
        };
        use std::net::{Ipv4Addr, UdpSocket};
        use std::os::unix::io::AsRawFd;

        let s1 = UdpSocket::bind("127.0.0.1:0").unwrap();
        let s2 = UdpSocket::bind("127.0.0.1:0").unwrap();
        s1.set_read_timeout(Some(Duration::from_millis(1500))).unwrap();
        s2.set_read_timeout(Some(Duration::from_millis(1500))).unwrap();
        let p1 = s1.local_addr().unwrap().port();
        let p2 = s2.local_addr().unwrap().port();

        let (host_fd, guest_fd) = create_uml_net_socketpair().unwrap();
        let cfg = UmlNetConfig {
            guest_ip: Ipv4Addr::new(10, 0, 2, 15),
            gateway_ip: Ipv4Addr::new(10, 0, 2, 2),
            guest_mac: [0x02, 0, 0, 0, 0, 1],
            gateway_mac: DEFAULT_GATEWAY_MAC,
            isolate_host_loopback: false,
            port_forwards: Vec::new(),
            lan_expose: false,
        };
        let mut handle = UmlNetBridge::start(host_fd, cfg.clone()).unwrap();

        // Multicast SSDP should be silently dropped
        let mcast = test_build_udp_eth(
            cfg.gateway_mac,
            cfg.guest_mac,
            cfg.guest_ip,
            51810,
            Ipv4Addr::new(239, 255, 255, 250),
            1900,
            b"M-SEARCH",
        );
        test_send_fd(guest_fd.as_raw_fd(), &mcast);

        // Send from guest port 41641 to both s1 and s2 via gateway_ip
        test_send_fd(
            guest_fd.as_raw_fd(),
            &test_build_udp_eth(cfg.gateway_mac, cfg.guest_mac, cfg.guest_ip, 41641, cfg.gateway_ip, p1, b"one"),
        );
        test_send_fd(
            guest_fd.as_raw_fd(),
            &test_build_udp_eth(cfg.gateway_mac, cfg.guest_mac, cfg.guest_ip, 41641, cfg.gateway_ip, p2, b"two"),
        );

        let mut buf = [0u8; 64];
        let (n1, from1) = s1.recv_from(&mut buf).expect("s1 did not receive UDP");
        assert_eq!(&buf[..n1], b"one");
        let (n2, from2) = s2.recv_from(&mut buf).expect("s2 did not receive UDP");
        assert_eq!(&buf[..n2], b"two");
        assert_eq!(
            from1.port(),
            from2.port(),
            "Full-Cone NAT must preserve same host source port across destinations"
        );

        s1.send_to(b"rep1", from1).unwrap();
        s2.send_to(b"rep2", from2).unwrap();

        let mut got = Vec::new();
        for _ in 0..2 {
            let f = test_recv_fd_timeout(guest_fd.as_raw_fd(), 1500).expect("UDP reply missing");
            assert_eq!(f[14 + 9], 17);
            let src_ip = Ipv4Addr::new(f[14 + 12], f[14 + 13], f[14 + 14], f[14 + 15]);
            assert_eq!(src_ip, cfg.gateway_ip);
            let dst_port = u16::from_be_bytes([f[14 + 22], f[14 + 23]]);
            assert_eq!(dst_port, 41641);
            let ulen = u16::from_be_bytes([f[14 + 24], f[14 + 25]]) as usize;
            got.push(f[14 + 28..14 + 20 + ulen].to_vec());
        }
        assert!(got.contains(&b"rep1".to_vec()) && got.contains(&b"rep2".to_vec()));

        // Trigger Android network switch and verify socket rebinds cleanly
        handle.notify_network_changed();
        std::thread::sleep(Duration::from_millis(60));
        test_send_fd(
            guest_fd.as_raw_fd(),
            &test_build_udp_eth(cfg.gateway_mac, cfg.guest_mac, cfg.guest_ip, 41641, cfg.gateway_ip, p1, b"after"),
        );
        let (n3, from3) = s1.recv_from(&mut buf).expect("s1 did not receive UDP after rebind");
        assert_eq!(&buf[..n3], b"after");
        s1.send_to(b"rep3", from3).unwrap();
        let f3 = test_recv_fd_timeout(guest_fd.as_raw_fd(), 1500).expect("UDP reply missing after rebind");
        let ulen3 = u16::from_be_bytes([f3[14 + 24], f3[14 + 25]]) as usize;
        assert_eq!(&f3[14 + 28..14 + 20 + ulen3], b"rep3");

        handle.stop();
    }

    #[test]
    fn uml_net_tcp_outbound_proxy_and_loopback_isolation() {
        use crate::backend::uml_net::{
            create_uml_net_socketpair, UmlNetBridge, UmlNetConfig, DEFAULT_GATEWAY_MAC,
        };
        use smoltcp::iface::{Config as SConfig, Interface, SocketSet};
        use smoltcp::socket::tcp::{Socket as TcpSock, SocketBuffer};
        use smoltcp::time::Instant as SInstant;
        use smoltcp::wire::{HardwareAddress, IpAddress, IpCidr, IpEndpoint};
        use std::io::{Read, Write};
        use std::net::{Ipv4Addr, TcpListener};
        use std::os::unix::io::AsRawFd;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let host_port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut b = [0u8; 64];
            let n = s.read(&mut b).unwrap();
            s.write_all(&b[..n]).unwrap();
        });

        let (host_fd, guest_fd) = create_uml_net_socketpair().unwrap();
        let cfg = UmlNetConfig {
            guest_ip: Ipv4Addr::new(10, 0, 2, 15),
            gateway_ip: Ipv4Addr::new(10, 0, 2, 2),
            guest_mac: [0x02, 0, 0, 0, 0, 1],
            gateway_mac: DEFAULT_GATEWAY_MAC,
            isolate_host_loopback: false,
            port_forwards: Vec::new(),
            lan_expose: false,
        };
        let mut handle = UmlNetBridge::start(host_fd, cfg.clone()).unwrap();

        let t0 = std::time::Instant::now();
        let mut dev = TestGuestIpDev {
            rx: std::collections::VecDeque::new(),
            tx: std::collections::VecDeque::new(),
        };
        let mut iface = Interface::new(
            SConfig::new(HardwareAddress::Ip),
            &mut dev,
            SInstant::from_millis(0),
        );
        iface.update_ip_addrs(|a| {
            let _ = a.push(IpCidr::new(IpAddress::Ipv4(cfg.guest_ip), 24));
        });
        let _ = iface.routes_mut().add_default_ipv4_route(cfg.gateway_ip);
        let mut sockets = SocketSet::new(vec![]);
        let mut sock = TcpSock::new(
            SocketBuffer::new(vec![0; 8192]),
            SocketBuffer::new(vec![0; 8192]),
        );
        sock.connect(
            iface.context(),
            IpEndpoint::new(IpAddress::Ipv4(cfg.gateway_ip), host_port),
            50_123,
        )
        .unwrap();
        let sh = sockets.add(sock);

        let mut sent = false;
        let mut echoed = Vec::new();
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        while std::time::Instant::now() < deadline {
            let now = SInstant::from_micros(t0.elapsed().as_micros() as i64);
            iface.poll(now, &mut dev, &mut sockets);
            while let Some(ip_pkt) = dev.tx.pop_front() {
                let mut eth = Vec::with_capacity(14 + ip_pkt.len());
                eth.extend_from_slice(&cfg.gateway_mac);
                eth.extend_from_slice(&cfg.guest_mac);
                eth.extend_from_slice(&0x0800u16.to_be_bytes());
                eth.extend_from_slice(&ip_pkt);
                test_send_fd(guest_fd.as_raw_fd(), &eth);
            }
            if let Some(frame) = test_recv_fd_timeout(guest_fd.as_raw_fd(), 20) {
                if frame.len() >= 34 && &frame[12..14] == &0x0800u16.to_be_bytes() {
                    dev.rx.push_back(frame[14..].to_vec());
                    iface.poll(now, &mut dev, &mut sockets);
                }
            }
            let s = sockets.get_mut::<TcpSock>(sh);
            if !sent && s.can_send() {
                s.send_slice(b"hello-cinux").unwrap();
                sent = true;
            }
            if s.can_recv() {
                let mut tmp = [0u8; 64];
                if let Ok(n) = s.recv_slice(&mut tmp) {
                    echoed.extend_from_slice(&tmp[..n]);
                    if echoed == b"hello-cinux" {
                        break;
                    }
                }
            }
        }
        assert_eq!(echoed, b"hello-cinux");
        server.join().unwrap();
        handle.stop();

        // Now verify isolate_host_loopback=true replies with RST+ACK
        let (host_fd2, guest_fd2) = create_uml_net_socketpair().unwrap();
        let mut cfg_iso = cfg.clone();
        cfg_iso.isolate_host_loopback = true;
        let mut handle2 = UmlNetBridge::start(host_fd2, cfg_iso).unwrap();
        let mut tcp_syn = [0u8; 20];
        tcp_syn[0..2].copy_from_slice(&50001u16.to_be_bytes());
        tcp_syn[2..4].copy_from_slice(&host_port.to_be_bytes());
        tcp_syn[4..8].copy_from_slice(&1000u32.to_be_bytes());
        tcp_syn[12] = 0x50;
        tcp_syn[13] = 0x02; // SYN
        test_send_fd(
            guest_fd2.as_raw_fd(),
            &test_build_ip_eth(cfg.gateway_mac, cfg.guest_mac, cfg.guest_ip, cfg.gateway_ip, 6, &tcp_syn),
        );
        let rst = test_recv_fd_timeout(guest_fd2.as_raw_fd(), 1500).expect("RST+ACK missing");
        assert_eq!(rst[14 + 9], 6);
        assert_eq!(rst[14 + 20 + 13], 0x14, "expected RST|ACK");
        handle2.stop();
    }

    #[test]
    fn uml_net_host_to_guest_port_forward() {
        use crate::backend::uml_net::{
            create_uml_net_socketpair, UmlNetBridge, UmlNetConfig, DEFAULT_GATEWAY_MAC,
        };
        use smoltcp::iface::{Config as SConfig, Interface, SocketSet};
        use smoltcp::socket::tcp::{Socket as TcpSock, SocketBuffer};
        use smoltcp::time::Instant as SInstant;
        use smoltcp::wire::{HardwareAddress, IpAddress, IpCidr};
        use std::io::{Read, Write};
        use std::net::{Ipv4Addr, TcpListener, TcpStream};
        use std::os::unix::io::AsRawFd;

        let probe = TcpListener::bind("127.0.0.1:0").unwrap();
        let host_port = probe.local_addr().unwrap().port();
        drop(probe);

        let (host_fd, guest_fd) = create_uml_net_socketpair().unwrap();
        let cfg = UmlNetConfig {
            guest_ip: Ipv4Addr::new(10, 0, 2, 15),
            gateway_ip: Ipv4Addr::new(10, 0, 2, 2),
            guest_mac: [0x02, 0, 0, 0, 0, 1],
            gateway_mac: DEFAULT_GATEWAY_MAC,
            isolate_host_loopback: false,
            port_forwards: vec![crate::backend::uml_net::ForwardTarget {
                host_port,
                target_ip: None,
                target_port: 8080,
            }],
            lan_expose: false,
        };
        let mut handle = UmlNetBridge::start(host_fd, cfg.clone()).unwrap();
        std::thread::sleep(Duration::from_millis(60));

        let client = std::thread::spawn(move || {
            let mut stream = TcpStream::connect(("127.0.0.1", host_port)).unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
            stream.write_all(b"ping-guest").unwrap();
            let mut buf = [0u8; 32];
            let n = stream.read(&mut buf).unwrap();
            buf[..n].to_vec()
        });

        let t0 = std::time::Instant::now();
        let mut dev = TestGuestIpDev {
            rx: std::collections::VecDeque::new(),
            tx: std::collections::VecDeque::new(),
        };
        let mut iface = Interface::new(
            SConfig::new(HardwareAddress::Ip),
            &mut dev,
            SInstant::from_millis(0),
        );
        iface.update_ip_addrs(|a| {
            let _ = a.push(IpCidr::new(IpAddress::Ipv4(cfg.guest_ip), 24));
        });
        let _ = iface.routes_mut().add_default_ipv4_route(cfg.gateway_ip);
        let mut sockets = SocketSet::new(vec![]);
        let mut sock = TcpSock::new(
            SocketBuffer::new(vec![0; 8192]),
            SocketBuffer::new(vec![0; 8192]),
        );
        sock.listen(8080).unwrap();
        let sh = sockets.add(sock);

        let mut received = Vec::new();
        let mut replied = false;
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        while std::time::Instant::now() < deadline && !replied {
            let now = SInstant::from_micros(t0.elapsed().as_micros() as i64);
            iface.poll(now, &mut dev, &mut sockets);
            while let Some(ip_pkt) = dev.tx.pop_front() {
                let mut eth = Vec::with_capacity(14 + ip_pkt.len());
                eth.extend_from_slice(&cfg.gateway_mac);
                eth.extend_from_slice(&cfg.guest_mac);
                eth.extend_from_slice(&0x0800u16.to_be_bytes());
                eth.extend_from_slice(&ip_pkt);
                test_send_fd(guest_fd.as_raw_fd(), &eth);
            }
            if let Some(frame) = test_recv_fd_timeout(guest_fd.as_raw_fd(), 20) {
                if frame.len() >= 34 && &frame[12..14] == &0x0800u16.to_be_bytes() {
                    dev.rx.push_back(frame[14..].to_vec());
                    iface.poll(now, &mut dev, &mut sockets);
                }
            }
            let s = sockets.get_mut::<TcpSock>(sh);
            if s.can_recv() {
                let mut tmp = [0u8; 64];
                if let Ok(n) = s.recv_slice(&mut tmp) {
                    received.extend_from_slice(&tmp[..n]);
                }
            }
            if received == b"ping-guest" && s.can_send() {
                s.send_slice(b"pong-host").unwrap();
                replied = true;
            }
        }
        // Flush final reply frames to host
        for _ in 0..5 {
            let now = SInstant::from_micros(t0.elapsed().as_micros() as i64);
            iface.poll(now, &mut dev, &mut sockets);
            while let Some(ip_pkt) = dev.tx.pop_front() {
                let mut eth = Vec::with_capacity(14 + ip_pkt.len());
                eth.extend_from_slice(&cfg.gateway_mac);
                eth.extend_from_slice(&cfg.guest_mac);
                eth.extend_from_slice(&0x0800u16.to_be_bytes());
                eth.extend_from_slice(&ip_pkt);
                test_send_fd(guest_fd.as_raw_fd(), &eth);
            }
            std::thread::sleep(Duration::from_millis(10));
        }

        assert_eq!(received, b"ping-guest");
        assert_eq!(client.join().unwrap(), b"pong-host");
        handle.stop();
    }

    #[test]
    fn uml_net_hot_reload_and_remote_ip_forward() {
        use crate::backend::uml_net::{
            create_uml_net_socketpair, ForwardTarget, UmlNetBridge, UmlNetConfig,
            DEFAULT_GATEWAY_MAC,
        };
        use smoltcp::iface::{Config as SConfig, Interface, SocketSet};
        use smoltcp::socket::tcp::{Socket as TcpSock, SocketBuffer};
        use smoltcp::time::Instant as SInstant;
        use smoltcp::wire::{HardwareAddress, IpAddress, IpCidr};
        use std::io::{Read, Write};
        use std::net::{Ipv4Addr, TcpListener, TcpStream};
        use std::os::unix::io::AsRawFd;

        let probe = TcpListener::bind("127.0.0.1:0").unwrap();
        let host_port = probe.local_addr().unwrap().port();
        drop(probe);

        let (host_fd, guest_fd) = create_uml_net_socketpair().unwrap();
        let cfg = UmlNetConfig {
            guest_ip: Ipv4Addr::new(10, 0, 2, 15),
            gateway_ip: Ipv4Addr::new(10, 0, 2, 2),
            guest_mac: [0x02, 0, 0, 0, 0, 1],
            gateway_mac: DEFAULT_GATEWAY_MAC,
            isolate_host_loopback: false,
            port_forwards: Vec::new(),
            lan_expose: false,
        };
        let mut handle = UmlNetBridge::start(host_fd, cfg.clone()).unwrap();
        std::thread::sleep(Duration::from_millis(40));
        assert!(
            TcpStream::connect(("127.0.0.1", host_port)).is_err(),
            "port should not listen before hot-reload"
        );

        let remote_ip = Ipv4Addr::new(100, 85, 49, 109);
        handle.update_port_forwards(
            vec![ForwardTarget {
                host_port,
                target_ip: Some(remote_ip),
                target_port: 3000,
            }],
            false,
        );
        std::thread::sleep(Duration::from_millis(60));

        let client = std::thread::spawn(move || {
            let mut stream = TcpStream::connect(("127.0.0.1", host_port)).unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
            stream.write_all(b"hello-tailscale").unwrap();
            let mut buf = [0u8; 64];
            let n = stream.read(&mut buf).unwrap();
            buf[..n].to_vec()
        });

        let t0 = std::time::Instant::now();
        let mut dev = TestGuestIpDev {
            rx: std::collections::VecDeque::new(),
            tx: std::collections::VecDeque::new(),
        };
        let mut iface = Interface::new(
            SConfig::new(HardwareAddress::Ip),
            &mut dev,
            SInstant::from_millis(0),
        );
        iface.set_any_ip(true);
        iface.update_ip_addrs(|a| {
            let _ = a.push(IpCidr::new(IpAddress::Ipv4(cfg.guest_ip), 24));
        });
        let _ = iface.routes_mut().add_default_ipv4_route(cfg.gateway_ip);
        let mut sockets = SocketSet::new(vec![]);
        let mut sock = TcpSock::new(
            SocketBuffer::new(vec![0; 8192]),
            SocketBuffer::new(vec![0; 8192]),
        );
        sock.listen((IpAddress::Ipv4(remote_ip), 3000)).unwrap();
        let sh = sockets.add(sock);

        let mut received = Vec::new();
        let mut replied = false;
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        while std::time::Instant::now() < deadline && !replied {
            let now = SInstant::from_micros(t0.elapsed().as_micros() as i64);
            iface.poll(now, &mut dev, &mut sockets);
            while let Some(ip_pkt) = dev.tx.pop_front() {
                let mut eth = Vec::with_capacity(14 + ip_pkt.len());
                eth.extend_from_slice(&cfg.gateway_mac);
                eth.extend_from_slice(&cfg.guest_mac);
                eth.extend_from_slice(&0x0800u16.to_be_bytes());
                eth.extend_from_slice(&ip_pkt);
                test_send_fd(guest_fd.as_raw_fd(), &eth);
            }
            if let Some(frame) = test_recv_fd_timeout(guest_fd.as_raw_fd(), 20) {
                if frame.len() >= 34 && &frame[12..14] == &0x0800u16.to_be_bytes() {
                    dev.rx.push_back(frame[14..].to_vec());
                    iface.poll(now, &mut dev, &mut sockets);
                }
            }
            let s = sockets.get_mut::<TcpSock>(sh);
            if s.can_recv() {
                let mut tmp = [0u8; 64];
                if let Ok(n) = s.recv_slice(&mut tmp) {
                    received.extend_from_slice(&tmp[..n]);
                }
            }
            if received == b"hello-tailscale" && s.can_send() {
                s.send_slice(b"ok-from-ts-vm").unwrap();
                replied = true;
            }
        }
        for _ in 0..5 {
            let now = SInstant::from_micros(t0.elapsed().as_micros() as i64);
            iface.poll(now, &mut dev, &mut sockets);
            while let Some(ip_pkt) = dev.tx.pop_front() {
                let mut eth = Vec::with_capacity(14 + ip_pkt.len());
                eth.extend_from_slice(&cfg.gateway_mac);
                eth.extend_from_slice(&cfg.guest_mac);
                eth.extend_from_slice(&0x0800u16.to_be_bytes());
                eth.extend_from_slice(&ip_pkt);
                test_send_fd(guest_fd.as_raw_fd(), &eth);
            }
            std::thread::sleep(Duration::from_millis(10));
        }

        assert_eq!(received, b"hello-tailscale");
        assert_eq!(client.join().unwrap(), b"ok-from-ts-vm");

        handle.update_port_forwards(Vec::new(), false);
        std::thread::sleep(Duration::from_millis(60));
        assert!(
            TcpStream::connect(("127.0.0.1", host_port)).is_err(),
            "port should stop listening after hot-unbind"
        );
        handle.stop();
    }

    #[test]
    fn remote_crud_keys_and_snippets() {
        let dir = tempfile::tempdir().unwrap();
        let rt = TerAppRuntime::init(dir.path().to_path_buf(), test_probe_input("/tmp"), None);

        // Default snippets are seeded on first access
        let snippets = rt.list_snippets();
        assert!(snippets.len() >= 5);
        assert!(snippets.iter().any(|s| s.command.contains("{{service}}")));

        let custom_snip = rt
            .save_snippet(SnippetEntry {
                id: String::new(),
                name: "Hello".into(),
                category: "Test".into(),
                command: "echo hi".into(),
                auto_enter: true,
                created_at_epoch: 0,
            })
            .unwrap();
        assert!(rt.list_snippets().iter().any(|s| s.id == custom_snip.id));
        rt.delete_snippet(&custom_snip.id).unwrap();
        assert!(!rt.list_snippets().iter().any(|s| s.id == custom_snip.id));

        // Host CRUD
        let saved = rt
            .save_remote_host(RemoteHostProfile {
                id: String::new(),
                name: "VPS Test".into(),
                group: "Prod".into(),
                protocol: "ssh".into(),
                host: "127.0.0.1".into(),
                port: 2222,
                username: "ubuntu".into(),
                auth_type: "password".into(),
                ssh_key_id: None,
                startup_snippet_id: None,
                keepalive_secs: 20,
                mosh_server_path: String::new(),
                mosh_udp_port: String::new(),
                mosh_fallback_ssh: true,
                created_at_epoch: 0,
            })
            .unwrap();
        assert_eq!(rt.list_remote_hosts().len(), 1);
        assert_eq!(rt.list_remote_hosts()[0].id, saved.id);
        rt.delete_remote_host(&saved.id).unwrap();
        assert!(rt.list_remote_hosts().is_empty());

        // Ed25519 + ECDSA-P256 key generation & import (including encrypted passphrase)
        let (k_ed, pem_ed) = rt.generate_ssh_key("hp-ed", "ed25519", "").unwrap();
        assert_eq!(k_ed.algorithm, "ED25519");
        assert!(k_ed.public_key.starts_with("ssh-ed25519 "));
        assert!(k_ed.fingerprint.starts_with("SHA256:"));
        assert!(!k_ed.has_passphrase);
        assert!(pem_ed.contains("BEGIN OPENSSH PRIVATE KEY"));

        let (k_ec, pem_ec) = rt.generate_ssh_key("hp-ec", "ecdsa_p256", "pass-123").unwrap();
        assert!(k_ec.has_passphrase);
        assert!(rt.import_ssh_key("bad", &pem_ec, "").is_err());
        let (k_imp, _) = rt.import_ssh_key("hp-ec-imp", &pem_ec, "pass-123").unwrap();
        assert_eq!(k_imp.fingerprint, k_ec.fingerprint);

        assert_eq!(rt.list_ssh_keys().len(), 3);
        rt.delete_ssh_key(&k_ed.id).unwrap();
        assert_eq!(rt.list_ssh_keys().len(), 2);

        // Known hosts
        let kh = rt
            .trust_known_host("example.com:22", "ssh-ed25519", "SHA256:abc")
            .unwrap();
        assert_eq!(kh.host_port, "example.com:22");
        assert_eq!(rt.list_known_hosts().len(), 1);
        rt.delete_known_host("example.com:22").unwrap();
        assert!(rt.list_known_hosts().is_empty());
    }

    #[test]
    fn ssh_tofu_password_key_pty_mitm_and_sftp_loopback() {
        use russh::server::{Auth, Msg, Server as _, Session, VerifiedPublicKey};
        use russh::{Channel, ChannelId};
        use russh_sftp::protocol::{
            Attrs, Data, File as SftpFile, FileAttributes, Handle, Name, OpenFlags, SftpHandle,
            Status, StatusCode, Version,
        };
        use std::collections::HashMap;
        use std::path::PathBuf;
        use std::sync::{Arc, Mutex};

        let dir = tempfile::tempdir().unwrap();
        let sftp_root = tempfile::tempdir().unwrap();
        let sftp_root_path = sftp_root.path().to_path_buf();

        let rt = TerAppRuntime::init(dir.path().to_path_buf(), test_probe_input("/tmp"), None);
        let (user_key, user_pem) = rt.generate_ssh_key("test-user", "ed25519", "").unwrap();
        let expected_user_fp = user_key.fingerprint.clone();

        let server_host_key =
            russh::keys::PrivateKey::random(&mut rand::rng(), russh::keys::Algorithm::Ed25519)
                .unwrap();
        let server_fp = server_host_key
            .public_key()
            .fingerprint(russh::keys::HashAlg::Sha256)
            .to_string();

        #[derive(Clone)]
        struct TestSshServer {
            expected_user_fp: String,
            sftp_root: PathBuf,
            deployed_cmd: Arc<Mutex<Option<String>>>,
        }

        struct TestSshConn {
            expected_user_fp: String,
            sftp_root: PathBuf,
            deployed_cmd: Arc<Mutex<Option<String>>>,
            channels: HashMap<ChannelId, Channel<Msg>>,
            shell_channels: std::collections::HashSet<ChannelId>,
        }

        #[derive(Default)]
        struct TestSftpHandler {
            root: PathBuf,
            next_handle: u64,
            dirs_done: HashMap<String, bool>,
            files: HashMap<String, PathBuf>,
        }

        impl TestSftpHandler {
            fn resolve(&self, p: &str) -> PathBuf {
                let rel = p.trim_start_matches('/');
                if rel.is_empty() || rel == "." {
                    self.root.clone()
                } else {
                    self.root.join(rel)
                }
            }
            fn ok_status(id: u32) -> Status {
                Status {
                    id,
                    status_code: StatusCode::Ok,
                    error_message: "Ok".into(),
                    language_tag: "en".into(),
                }
            }
            fn attrs_of(meta: &std::fs::Metadata) -> FileAttributes {
                use std::os::unix::fs::PermissionsExt;
                FileAttributes {
                    size: Some(meta.len()),
                    permissions: Some(meta.permissions().mode()),
                    ..FileAttributes::default()
                }
            }
        }

        impl russh_sftp::server::Handler for TestSftpHandler {
            type Error = StatusCode;
            fn unimplemented(&self) -> Self::Error {
                StatusCode::OpUnsupported
            }
            async fn init(
                &mut self,
                _v: u32,
                _ext: HashMap<String, String>,
            ) -> Result<Version, Self::Error> {
                Ok(Version::new())
            }
            async fn realpath(&mut self, id: u32, path: String) -> Result<Name, Self::Error> {
                let norm = if path == "." || path.is_empty() {
                    "/".into()
                } else if path.starts_with('/') {
                    path
                } else {
                    format!("/{path}")
                };
                Ok(Name {
                    id,
                    files: vec![SftpFile::new(norm, FileAttributes::dummy())],
                })
            }
            async fn opendir(&mut self, id: u32, path: String) -> Result<Handle, Self::Error> {
                self.next_handle += 1;
                let h = format!("d-{}:{path}", self.next_handle);
                self.dirs_done.insert(h.clone(), false);
                Ok(Handle { id, handle: h.into() })
            }
            async fn readdir(&mut self, id: u32, handle: SftpHandle) -> Result<Name, Self::Error> {
                let h = String::from_utf8_lossy(handle.as_bytes()).into_owned();
                if self.dirs_done.get(&h).copied().unwrap_or(true) {
                    return Err(StatusCode::Eof);
                }
                self.dirs_done.insert(h.clone(), true);
                let path_part = h.split_once(':').map(|(_, p)| p).unwrap_or("/");
                let full = self.resolve(path_part);
                let rd = std::fs::read_dir(full).map_err(|_| StatusCode::NoSuchFile)?;
                let mut files = Vec::new();
                for entry in rd.flatten() {
                    let meta = entry.metadata().map_err(|_| StatusCode::Failure)?;
                    files.push(SftpFile::new(
                        entry.file_name().to_string_lossy().into_owned(),
                        Self::attrs_of(&meta),
                    ));
                }
                Ok(Name { id, files })
            }
            async fn close(&mut self, id: u32, handle: SftpHandle) -> Result<Status, Self::Error> {
                let h = String::from_utf8_lossy(handle.as_bytes()).into_owned();
                self.dirs_done.remove(&h);
                self.files.remove(&h);
                Ok(Self::ok_status(id))
            }
            async fn mkdir(
                &mut self,
                id: u32,
                path: String,
                _attrs: FileAttributes,
            ) -> Result<Status, Self::Error> {
                std::fs::create_dir_all(self.resolve(&path)).map_err(|_| StatusCode::Failure)?;
                Ok(Self::ok_status(id))
            }
            async fn rmdir(&mut self, id: u32, path: String) -> Result<Status, Self::Error> {
                std::fs::remove_dir(self.resolve(&path)).map_err(|_| StatusCode::Failure)?;
                Ok(Self::ok_status(id))
            }
            async fn remove(&mut self, id: u32, filename: String) -> Result<Status, Self::Error> {
                std::fs::remove_file(self.resolve(&filename)).map_err(|_| StatusCode::NoSuchFile)?;
                Ok(Self::ok_status(id))
            }
            async fn rename(
                &mut self,
                id: u32,
                oldpath: String,
                newpath: String,
            ) -> Result<Status, Self::Error> {
                std::fs::rename(self.resolve(&oldpath), self.resolve(&newpath))
                    .map_err(|_| StatusCode::Failure)?;
                Ok(Self::ok_status(id))
            }
            async fn stat(&mut self, id: u32, path: String) -> Result<Attrs, Self::Error> {
                let meta =
                    std::fs::metadata(self.resolve(&path)).map_err(|_| StatusCode::NoSuchFile)?;
                Ok(Attrs {
                    id,
                    attrs: Self::attrs_of(&meta),
                })
            }
            async fn setstat(
                &mut self,
                id: u32,
                path: String,
                attrs: FileAttributes,
            ) -> Result<Status, Self::Error> {
                use std::os::unix::fs::PermissionsExt;
                if let Some(mode) = attrs.permissions {
                    let full = self.resolve(&path);
                    std::fs::set_permissions(full, std::fs::Permissions::from_mode(mode))
                        .map_err(|_| StatusCode::Failure)?;
                }
                Ok(Self::ok_status(id))
            }
            async fn open(
                &mut self,
                id: u32,
                filename: String,
                pflags: OpenFlags,
                _attrs: FileAttributes,
            ) -> Result<Handle, Self::Error> {
                let full = self.resolve(&filename);
                if pflags.contains(OpenFlags::CREATE) {
                    if let Some(p) = full.parent() {
                        let _ = std::fs::create_dir_all(p);
                    }
                    let mut opts = std::fs::OpenOptions::new();
                    opts.create(true).write(true).read(true);
                    if pflags.contains(OpenFlags::TRUNCATE) {
                        opts.truncate(true);
                    }
                    let _ = opts.open(&full).map_err(|_| StatusCode::Failure)?;
                } else if !full.exists() {
                    return Err(StatusCode::NoSuchFile);
                }
                self.next_handle += 1;
                let h = format!("f-{}", self.next_handle);
                self.files.insert(h.clone(), full);
                Ok(Handle { id, handle: h.into() })
            }
            async fn read(
                &mut self,
                id: u32,
                handle: SftpHandle,
                offset: u64,
                len: u32,
            ) -> Result<Data, Self::Error> {
                let h = String::from_utf8_lossy(handle.as_bytes()).into_owned();
                let path = self.files.get(&h).ok_or(StatusCode::NoSuchFile)?;
                let mut f = std::fs::File::open(path).map_err(|_| StatusCode::NoSuchFile)?;
                f.seek(SeekFrom::Start(offset))
                    .map_err(|_| StatusCode::Failure)?;
                let mut buf = vec![0u8; len as usize];
                use std::io::Read;
                let n = f.read(&mut buf).map_err(|_| StatusCode::Failure)?;
                if n == 0 {
                    return Err(StatusCode::Eof);
                }
                buf.truncate(n);
                Ok(Data { id, data: buf })
            }
            async fn write(
                &mut self,
                id: u32,
                handle: SftpHandle,
                offset: u64,
                data: Vec<u8>,
            ) -> Result<Status, Self::Error> {
                let h = String::from_utf8_lossy(handle.as_bytes()).into_owned();
                let path = self.files.get(&h).ok_or(StatusCode::NoSuchFile)?;
                let mut f = std::fs::OpenOptions::new()
                    .write(true)
                    .create(true)
                    .open(path)
                    .map_err(|_| StatusCode::Failure)?;
                f.seek(SeekFrom::Start(offset))
                    .map_err(|_| StatusCode::Failure)?;
                f.write_all(&data).map_err(|_| StatusCode::Failure)?;
                Ok(Self::ok_status(id))
            }
        }

        impl russh::server::Server for TestSshServer {
            type Handler = TestSshConn;
            fn new_client(&mut self, _: Option<std::net::SocketAddr>) -> Self::Handler {
                TestSshConn {
                    expected_user_fp: self.expected_user_fp.clone(),
                    sftp_root: self.sftp_root.clone(),
                    deployed_cmd: Arc::clone(&self.deployed_cmd),
                    channels: HashMap::new(),
                    shell_channels: std::collections::HashSet::new(),
                }
            }
        }

        impl russh::server::Handler for TestSshConn {
            type Error = russh::Error;
            async fn auth_password(&mut self, user: &str, pw: &str) -> Result<Auth, Self::Error> {
                if user == "alice" && pw == "secret123" {
                    Ok(Auth::Accept)
                } else {
                    Ok(Auth::reject())
                }
            }
            async fn auth_publickey(
                &mut self,
                user: &str,
                key: VerifiedPublicKey<'_>,
            ) -> Result<Auth, Self::Error> {
                let fp = key
                    .public_key
                    .fingerprint(russh::keys::HashAlg::Sha256)
                    .to_string();
                if user == "alice" && fp == self.expected_user_fp {
                    Ok(Auth::Accept)
                } else {
                    Ok(Auth::reject())
                }
            }
            async fn channel_open_session(
                &mut self,
                ch: Channel<Msg>,
                reply: russh::server::ChannelOpenHandle,
                _session: &mut Session,
            ) -> Result<(), Self::Error> {
                self.channels.insert(ch.id(), ch);
                reply.accept().await;
                Ok(())
            }
            async fn pty_request(
                &mut self,
                ch: ChannelId,
                _term: &str,
                _cols: u32,
                _rows: u32,
                _pw: u32,
                _ph: u32,
                _modes: &[(russh::Pty, u32)],
                session: &mut Session,
            ) -> Result<(), Self::Error> {
                session.channel_success(ch)?;
                Ok(())
            }
            async fn shell_request(
                &mut self,
                ch: ChannelId,
                session: &mut Session,
            ) -> Result<(), Self::Error> {
                self.shell_channels.insert(ch);
                session.channel_success(ch)?;
                let _ = session.data(ch, b"SHELL_READY\r\n".to_vec());
                Ok(())
            }
            async fn data(
                &mut self,
                ch: ChannelId,
                data: &[u8],
                session: &mut Session,
            ) -> Result<(), Self::Error> {
                if self.shell_channels.contains(&ch) {
                    let _ = session.data(ch, data.to_vec());
                }
                Ok(())
            }
            async fn exec_request(
                &mut self,
                ch: ChannelId,
                data: &[u8],
                session: &mut Session,
            ) -> Result<(), Self::Error> {
                let cmd = String::from_utf8_lossy(data).into_owned();
                if let Ok(mut g) = self.deployed_cmd.lock() {
                    *g = Some(cmd);
                }
                session.channel_success(ch)?;
                session.exit_status_request(ch, 0)?;
                session.eof(ch)?;
                session.close(ch)?;
                Ok(())
            }
            async fn subsystem_request(
                &mut self,
                ch: ChannelId,
                name: &str,
                session: &mut Session,
            ) -> Result<(), Self::Error> {
                if name == "sftp" {
                    if let Some(channel) = self.channels.remove(&ch) {
                        session.channel_success(ch)?;
                        let handler = TestSftpHandler {
                            root: self.sftp_root.clone(),
                            ..Default::default()
                        };
                        tokio::spawn(async move {
                            russh_sftp::server::run(channel.into_stream(), handler).await;
                        });
                        return Ok(());
                    }
                }
                session.channel_failure(ch)?;
                Ok(())
            }
        }

        let deployed_cmd = Arc::new(Mutex::new(None));
        let server_rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let mut cfg = russh::server::Config::default();
        cfg.auth_rejection_time = Duration::from_secs(0);
        cfg.auth_rejection_time_initial = Some(Duration::from_secs(0));
        cfg.keys = vec![server_host_key];
        let cfg = Arc::new(cfg);

        let (port_tx, port_rx) = std::sync::mpsc::channel();
        let deployed_srv = Arc::clone(&deployed_cmd);
        let srv_root = sftp_root_path.clone();
        server_rt.spawn(async move {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = listener.local_addr().unwrap().port();
            port_tx.send(port).unwrap();
            let mut srv = TestSshServer {
                expected_user_fp,
                sftp_root: srv_root,
                deployed_cmd: deployed_srv,
            };
            let _ = srv.run_on_socket(cfg, &listener).await;
        });
        let port = port_rx.recv_timeout(Duration::from_secs(5)).unwrap();

        let host_pw = rt
            .save_remote_host(RemoteHostProfile {
                id: String::new(),
                name: "Loopback PW".into(),
                group: "Test".into(),
                protocol: "ssh".into(),
                host: "127.0.0.1".into(),
                port,
                username: "alice".into(),
                auth_type: "password".into(),
                ssh_key_id: None,
                startup_snippet_id: None,
                keepalive_secs: 15,
                mosh_server_path: String::new(),
                mosh_udp_port: String::new(),
                mosh_fallback_ssh: true,
                created_at_epoch: 0,
            })
            .unwrap();

        let pw_secrets = SshSecrets::from_raw("secret123", "", "");
        // 1) Unknown host key rejected under Ask policy (TOFU)
        match rt.connect_remote_host(&host_pw.id, &pw_secrets, HostKeyPolicy::Ask) {
            Err(SshConnectError::HostKeyRejected(HostKeyCheckOutcome::Unknown {
                fingerprint,
                ..
            })) => assert_eq!(fingerprint, server_fp),
            other => panic!("expected Unknown host key rejection, got {other:?}"),
        }

        // 2) TrustAndSave + password auth connects and opens remote tab
        let tab = rt
            .connect_remote_host(&host_pw.id, &pw_secrets, HostKeyPolicy::TrustAndSave)
            .expect("SSH password connect should succeed");
        assert_eq!(tab.kind, "remote");
        assert!(rt.list_terminal_tabs().iter().any(|t| t.key == tab.key));
        rt.send_bytes_to_tab(&tab.key, b"PING_SSH_OK\r").unwrap();

        let mut saw_echo = false;
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            let txt = rt.visible_text();
            if txt.contains("SHELL_READY") && txt.contains("PING_SSH_OK") {
                saw_echo = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(saw_echo, "expected PTY shell banner and echo, got: {}", rt.visible_text());

        // 3) Deploy public key over exec channel
        let deploy_msg = rt
            .deploy_ssh_public_key(&host_pw.id, &pw_secrets, HostKeyPolicy::Ask, &user_key.public_key)
            .expect("deploy_ssh_public_key should succeed");
        assert!(deploy_msg.contains("authorized_keys"));
        assert!(deployed_cmd
            .lock()
            .unwrap()
            .as_deref()
            .unwrap_or("")
            .contains("authorized_keys"));

        // 4) SSH Key authentication with saved known_host under Ask policy
        let host_key_auth = rt
            .save_remote_host(RemoteHostProfile {
                id: String::new(),
                name: "Loopback Key".into(),
                group: "Test".into(),
                protocol: "ssh".into(),
                host: "127.0.0.1".into(),
                port,
                username: "alice".into(),
                auth_type: "key".into(),
                ssh_key_id: Some(user_key.id.clone()),
                startup_snippet_id: None,
                keepalive_secs: 15,
                mosh_server_path: String::new(),
                mosh_udp_port: String::new(),
                mosh_fallback_ssh: true,
                created_at_epoch: 0,
            })
            .unwrap();
        let key_secrets = SshSecrets::from_raw("", user_pem.as_str(), "");
        let key_tab = rt
            .connect_remote_host(&host_key_auth.id, &key_secrets, HostKeyPolicy::Ask)
            .expect("SSH key connect should succeed");
        assert!(rt.disconnect_remote_session(&key_tab.id));
        assert!(rt.disconnect_remote_session(&tab.id));

        // 5) SFTP full lifecycle: mkdir, write_text, read_text, list_dir, rename, chmod, upload, download, delete
        let (sid, cwd) = rt
            .sftp_connect(&host_key_auth.id, &key_secrets, HostKeyPolicy::Ask)
            .expect("SFTP connect should succeed");
        assert_eq!(cwd, "/");
        rt.sftp_mkdir(&sid, "/demo").unwrap();
        rt.sftp_write_text(&sid, "/demo/note.txt", "halo cinux sftp")
            .unwrap();
        assert_eq!(
            rt.sftp_read_text(&sid, "/demo/note.txt", 64 * 1024).unwrap(),
            "halo cinux sftp"
        );
        let (_, entries) = rt.sftp_list_dir(&sid, "/demo").unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "note.txt");
        rt.sftp_rename(&sid, "/demo/note.txt", "/demo/note2.txt")
            .unwrap();
        rt.sftp_chmod(&sid, "/demo/note2.txt", 0o600).unwrap();

        let local_src = dir.path().join("up.txt");
        let local_dst = dir.path().join("down.txt");
        std::fs::write(&local_src, b"streamed-payload-12345").unwrap();
        let up_id = rt
            .sftp_start_upload(&sid, &local_src.to_string_lossy(), "/demo/up.txt")
            .unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            if rt.sftp_transfer_status(&up_id).map(|t| t.status) == Some("completed".into()) {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        assert_eq!(
            rt.sftp_transfer_status(&up_id).unwrap().status,
            "completed"
        );

        let dl_id = rt
            .sftp_start_download(&sid, "/demo/up.txt", &local_dst.to_string_lossy())
            .unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            if rt.sftp_transfer_status(&dl_id).map(|t| t.status) == Some("completed".into()) {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        assert_eq!(
            std::fs::read(&local_dst).unwrap(),
            b"streamed-payload-12345"
        );

        rt.sftp_delete(&sid, "/demo", true).unwrap();
        rt.sftp_disconnect(&sid);

        // 6) MITM mismatch detection when stored fingerprint differs
        let hp = format!("127.0.0.1:{port}");
        rt.trust_known_host(&hp, "ssh-ed25519", "SHA256:TAMPERED")
            .unwrap();
        match rt.connect_remote_host(&host_pw.id, &pw_secrets, HostKeyPolicy::Ask) {
            Err(SshConnectError::HostKeyRejected(HostKeyCheckOutcome::Mismatch {
                fingerprint,
                expected_fingerprint,
                ..
            })) => {
                assert_eq!(fingerprint, server_fp);
                assert_eq!(expected_fingerprint, "SHA256:TAMPERED");
            }
            other => panic!("expected Mismatch host key rejection, got {other:?}"),
        }
    }

    #[test]
    fn telnet_iac_negotiation_naws_ttype_and_loopback() {
        use crate::backend::telnet::{DO, DONT, IAC, OPT_ECHO, OPT_NAWS, OPT_SGA, OPT_TTYPE, SB, SE, WILL};
        use std::io::{Read, Write};
        use std::net::TcpListener;

        // Unit-test TelnetParser RFC 854 handling
        let mut parser = TelnetParser::new(80, 24);
        let (disp, rep) = parser.feed(&[
            IAC, DO, OPT_NAWS, IAC, DO, OPT_TTYPE, IAC, WILL, OPT_ECHO, IAC, WILL, OPT_SGA, IAC,
            DO, 99, IAC, IAC, b'A',
        ]);
        assert_eq!(disp, vec![IAC, b'A']);
        assert!(parser.naws_enabled);
        assert!(parser.server_sga);
        assert!(rep.windows(3).any(|w| w == [IAC, WILL, OPT_NAWS]));
        assert!(rep.windows(3).any(|w| w == [IAC, WILL, OPT_TTYPE]));
        assert!(rep.windows(3).any(|w| w == [IAC, DO, OPT_ECHO]));
        assert!(rep.windows(3).any(|w| w == [IAC, DO, OPT_SGA]));
        assert!(rep.windows(3).any(|w| w == [IAC, 252, 99])); // IAC WONT 99
        let (_, ttype_rep) = parser.feed(&[IAC, SB, OPT_TTYPE, 1, IAC, SE]);
        let mut expected_ttype = vec![IAC, SB, OPT_TTYPE, 0];
        expected_ttype.extend_from_slice(b"xterm-256color");
        expected_ttype.extend_from_slice(&[IAC, SE]);
        assert_eq!(ttype_rep, expected_ttype);
        let _ = DONT;

        // NAWS 0xFF byte doubling check
        let naws_ff = TelnetParser::encode_naws(255, 24);
        assert_eq!(naws_ff, vec![IAC, SB, OPT_NAWS, 0, 255, 255, 0, 24, IAC, SE]);

        // Outgoing escaping check (line mode vs char mode)
        let line_parser = TelnetParser::new(80, 24);
        assert_eq!(line_parser.encode_outgoing(b"ls\r"), b"ls\r\n");
        assert_eq!(line_parser.encode_outgoing(&[IAC]), vec![IAC, IAC]);
        assert_eq!(parser.encode_outgoing(b"ls\r"), b"ls\r");

        // Loopback TCP Telnet server integration test
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (srv_tx, srv_rx) = std::sync::mpsc::channel::<Vec<u8>>();
        std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let _ = sock.set_read_timeout(Some(Duration::from_secs(3)));
            sock.write_all(&[IAC, DO, OPT_NAWS, IAC, DO, OPT_TTYPE, IAC, WILL, OPT_SGA])
                .unwrap();
            sock.write_all(b"TELNET_READY\r\n").unwrap();
            let mut buf = [0u8; 512];
            let mut all = Vec::new();
            let start = std::time::Instant::now();
            while start.elapsed() < Duration::from_secs(3) {
                match sock.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        all.extend_from_slice(&buf[..n]);
                        let has_ping = all.windows(7).any(|w| w == b"PING_TN");
                        let has_naws = all.windows(3).any(|w| w == [IAC, WILL, OPT_NAWS]);
                        let has_ttype = all.windows(3).any(|w| w == [IAC, WILL, OPT_TTYPE]);
                        if has_ping && has_naws && has_ttype {
                            let _ = sock.write_all(b"ECHO_TN\r\n");
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
            let _ = srv_tx.send(all);
        });

        let dir = tempfile::tempdir().unwrap();
        let rt = TerAppRuntime::init(dir.path().to_path_buf(), test_probe_input("/tmp"), None);
        let host = rt
            .save_remote_host(RemoteHostProfile {
                id: String::new(),
                name: "Router Telnet".into(),
                group: "Lab".into(),
                protocol: "telnet".into(),
                host: "127.0.0.1".into(),
                port,
                username: "telnet".into(),
                auth_type: "prompt".into(),
                ssh_key_id: None,
                startup_snippet_id: None,
                keepalive_secs: 20,
                mosh_server_path: String::new(),
                mosh_udp_port: String::new(),
                mosh_fallback_ssh: true,
                created_at_epoch: 0,
            })
            .unwrap();
        let tab = rt
            .connect_remote_host(&host.id, &SshSecrets::default(), HostKeyPolicy::Ask)
            .expect("Telnet connect should succeed");
        assert_eq!(tab.backend, "remote_telnet");
        rt.send_bytes_to_tab(&tab.key, b"PING_TN\r").unwrap();

        let mut saw_echo = false;
        let deadline = std::time::Instant::now() + Duration::from_secs(4);
        while std::time::Instant::now() < deadline {
            let txt = rt.visible_text();
            if txt.contains("TELNET_READY") && txt.contains("ECHO_TN") {
                saw_echo = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        assert!(saw_echo, "expected Telnet banner & echo, got: {}", rt.visible_text());
        let received = srv_rx.recv_timeout(Duration::from_secs(3)).unwrap();
        assert!(received.windows(3).any(|w| w == [IAC, WILL, OPT_NAWS]));
        assert!(received.windows(3).any(|w| w == [IAC, WILL, OPT_TTYPE]));
        assert!(rt.disconnect_remote_session(&tab.id));
    }

    #[test]
    fn mosh_connect_parser_udp_ssp_loopback_and_ssh_fallback() {
        use mosh_rs::{Base64Key, Direction, Fragmenter, Instruction, PacketState, Session as MoshCrypto};
        use russh::server::{Auth, Msg, Server as _, Session, VerifiedPublicKey};
        use russh::{Channel, ChannelId};
        use std::net::UdpSocket;
        use std::sync::{Arc, Mutex};

        // 1) Unit-test parse_mosh_connect
        let key_str = "AAAAAAAAAAAAAAAAAAAAAA"; // 22 valid canonical base64 chars (128-bit zero key)
        let motd = format!("Welcome to VPS\n\nMOSH CONNECT 60001 {key_str}\n");
        assert_eq!(parse_mosh_connect(&motd).unwrap(), (60001, key_str.into()));
        assert!(parse_mosh_connect("no mosh here").is_err());
        assert!(parse_mosh_connect("MOSH CONNECT 0 AAAAAAAAAAAAAAAAAAAAAA").is_err());
        assert!(parse_mosh_connect("MOSH CONNECT 60001 badkey").is_err());

        // 2) Bind loopback UDP SSP mock server
        let udp_sock = UdpSocket::bind("127.0.0.1:0").unwrap();
        udp_sock.set_read_timeout(Some(Duration::from_millis(100))).unwrap();
        let udp_port = udp_sock.local_addr().unwrap().port();
        let mosh_key = Base64Key::from_printable(key_str).unwrap();
        let observed_ports = Arc::new(Mutex::new(Vec::<u16>::new()));
        let observed_ports_bg = Arc::clone(&observed_ports);
        let stop_udp = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop_udp_bg = Arc::clone(&stop_udp);
        std::thread::spawn(move || {
            let mut crypto = MoshCrypto::new(&mosh_key);
            let mut packets = PacketState::default();
            let mut fragmenter = Fragmenter::default();
            let mut buf = [0u8; 2048];
            let mut seq_state = 1u64;
            let t0 = std::time::Instant::now();
            let payload_text = b"MOSH_UDP_OK\r\n";
            // Encode HostMessage { instruction: [HostInstruction { hostbytes: HostBytes { hoststring: payload_text } }] }
            let mut hb = vec![0x22, payload_text.len() as u8];
            hb.extend_from_slice(payload_text);
            let mut hi = vec![0x12, hb.len() as u8];
            hi.extend_from_slice(&hb);
            let mut diff = vec![0x0a, hi.len() as u8];
            diff.extend_from_slice(&hi);

            while !stop_udp_bg.load(std::sync::atomic::Ordering::Relaxed) {
                if let Ok((n, from)) = udp_sock.recv_from(&mut buf) {
                    if crypto.decrypt(&buf[..n]).is_ok() {
                        if let Ok(mut ports) = observed_ports_bg.lock() {
                            if !ports.contains(&from.port()) {
                                ports.push(from.port());
                            }
                        }
                        let inst = Instruction::new(0, seq_state, 0, 0, diff.clone(), Vec::new());
                        seq_state += 1;
                        if let Ok(frags) = fragmenter.fragment(&inst, 1200) {
                            let now_ms = t0.elapsed().as_millis() as u64;
                            for frag in frags {
                                let out = packets.new_packet(now_ms, frag.to_bytes());
                                if let Ok(dg) = crypto.encrypt(
                                    out.seq,
                                    Direction::ToClient,
                                    &out.packet.to_plaintext(),
                                ) {
                                    let _ = udp_sock.send_to(&dg, from);
                                }
                            }
                        }
                    }
                }
            }
        });

        // 3) Loopback SSH server supporting both mosh bootstrap and missing mosh-server (exit 127)
        #[derive(Clone)]
        struct MoshSshSrv {
            udp_port: u16,
            key_str: String,
            simulate_missing: Arc<std::sync::atomic::AtomicBool>,
        }
        struct MoshSshConn {
            udp_port: u16,
            key_str: String,
            simulate_missing: Arc<std::sync::atomic::AtomicBool>,
        }
        impl russh::server::Server for MoshSshSrv {
            type Handler = MoshSshConn;
            fn new_client(&mut self, _: Option<std::net::SocketAddr>) -> Self::Handler {
                MoshSshConn {
                    udp_port: self.udp_port,
                    key_str: self.key_str.clone(),
                    simulate_missing: Arc::clone(&self.simulate_missing),
                }
            }
        }
        impl russh::server::Handler for MoshSshConn {
            type Error = russh::Error;
            async fn auth_password(&mut self, user: &str, pw: &str) -> Result<Auth, Self::Error> {
                if user == "bob" && pw == "pw" {
                    Ok(Auth::Accept)
                } else {
                    Ok(Auth::reject())
                }
            }
            async fn auth_publickey(
                &mut self,
                _u: &str,
                _k: VerifiedPublicKey<'_>,
            ) -> Result<Auth, Self::Error> {
                Ok(Auth::reject())
            }
            async fn channel_open_session(
                &mut self,
                _ch: Channel<Msg>,
                reply: russh::server::ChannelOpenHandle,
                _s: &mut Session,
            ) -> Result<(), Self::Error> {
                reply.accept().await;
                Ok(())
            }
            async fn pty_request(
                &mut self,
                ch: ChannelId,
                _term: &str,
                _c: u32,
                _r: u32,
                _pw: u32,
                _ph: u32,
                _m: &[(russh::Pty, u32)],
                s: &mut Session,
            ) -> Result<(), Self::Error> {
                s.channel_success(ch)?;
                Ok(())
            }
            async fn shell_request(&mut self, ch: ChannelId, s: &mut Session) -> Result<(), Self::Error> {
                s.channel_success(ch)?;
                let _ = s.data(ch, b"SSH_FALLBACK_READY\r\n".to_vec());
                Ok(())
            }
            async fn exec_request(
                &mut self,
                ch: ChannelId,
                _data: &[u8],
                s: &mut Session,
            ) -> Result<(), Self::Error> {
                s.channel_success(ch)?;
                if self.simulate_missing.load(std::sync::atomic::Ordering::Relaxed) {
                    let _ = s.extended_data(ch, 1, b"sh: mosh-server: not found\n".to_vec());
                    s.exit_status_request(ch, 127)?;
                } else {
                    let banner = format!("MOSH CONNECT {} {}\n", self.udp_port, self.key_str);
                    let _ = s.data(ch, banner.into_bytes());
                    s.exit_status_request(ch, 0)?;
                }
                s.eof(ch)?;
                s.close(ch)?;
                Ok(())
            }
        }

        let simulate_missing = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let server_rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let mut cfg = russh::server::Config::default();
        cfg.auth_rejection_time = Duration::from_secs(0);
        cfg.auth_rejection_time_initial = Some(Duration::from_secs(0));
        cfg.keys = vec![
            russh::keys::PrivateKey::random(&mut rand::rng(), russh::keys::Algorithm::Ed25519)
                .unwrap(),
        ];
        let cfg = Arc::new(cfg);
        let (ptx, prx) = std::sync::mpsc::channel();
        let sim_bg = Arc::clone(&simulate_missing);
        let k_bg = key_str.to_owned();
        server_rt.spawn(async move {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            ptx.send(listener.local_addr().unwrap().port()).unwrap();
            let mut srv = MoshSshSrv {
                udp_port,
                key_str: k_bg,
                simulate_missing: sim_bg,
            };
            let _ = srv.run_on_socket(cfg, &listener).await;
        });
        let ssh_port = prx.recv_timeout(Duration::from_secs(5)).unwrap();

        let dir = tempfile::tempdir().unwrap();
        let rt = TerAppRuntime::init(dir.path().to_path_buf(), test_probe_input("/tmp"), None);
        let host = rt
            .save_remote_host(RemoteHostProfile {
                id: String::new(),
                name: "Mosh VPS".into(),
                group: "Test".into(),
                protocol: "mosh".into(),
                host: "127.0.0.1".into(),
                port: ssh_port,
                username: "bob".into(),
                auth_type: "password".into(),
                ssh_key_id: None,
                startup_snippet_id: None,
                keepalive_secs: 15,
                mosh_server_path: String::new(),
                mosh_udp_port: String::new(),
                mosh_fallback_ssh: true,
                created_at_epoch: 0,
            })
            .unwrap();
        let secrets = SshSecrets::from_raw("pw", "", "");
        let tab = rt
            .connect_remote_host(&host.id, &secrets, HostKeyPolicy::TrustAndSave)
            .expect("Mosh connect should succeed");
        assert_eq!(tab.backend, "remote_mosh");

        let mut saw_mosh_diff = false;
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            if rt.visible_text().contains("MOSH_UDP_OK") {
                saw_mosh_diff = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        assert!(saw_mosh_diff, "expected MOSH_UDP_OK on terminal, got: {}", rt.visible_text());

        // Trigger roaming via notify_network_changed and confirm new UDP source port is used
        let ports_before = observed_ports.lock().unwrap().len();
        rt.notify_network_changed();
        rt.send_bytes_to_tab(&tab.key, b"x").unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        while std::time::Instant::now() < deadline {
            if observed_ports.lock().unwrap().len() > ports_before {
                break;
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        assert!(
            observed_ports.lock().unwrap().len() > ports_before,
            "expected Mosh to rotate UDP source port on network change"
        );
        assert!(rt.disconnect_remote_session(&tab.id));
        stop_udp.store(true, std::sync::atomic::Ordering::Relaxed);

        // 4) Simulate missing mosh-server (exit 127) -> auto-fallback to SSH
        simulate_missing.store(true, std::sync::atomic::Ordering::Relaxed);
        let fb_tab = rt
            .connect_remote_host(&host.id, &secrets, HostKeyPolicy::Ask)
            .expect("Mosh should fall back cleanly to SSH");
        assert_eq!(fb_tab.backend, "remote_ssh");
        let mut saw_fb = false;
        let deadline = std::time::Instant::now() + Duration::from_secs(4);
        while std::time::Instant::now() < deadline {
            if rt.visible_text().contains("SSH_FALLBACK_READY") {
                saw_fb = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        assert!(saw_fb, "expected SSH_FALLBACK_READY, got: {}", rt.visible_text());
        assert!(rt.disconnect_remote_session(&fb_tab.id));
    }
}
