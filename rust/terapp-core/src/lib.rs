pub mod backend;
pub mod config;
pub mod disk;
pub mod probe;
pub mod session;

pub use config::{
    build_umnet_fwd_spec, builtin_distro_catalog, default_dns_servers, default_gateway_ip,
    default_guest_ip, default_hostname, default_mac_address, default_port_forwards,
    normalize_dns_servers, normalize_extra_env, normalize_port_forwards, parse_port_forward_rules,
    validate_hostname, validate_ipv4, validate_mac_address, BackendKind, DistroCatalogEntry,
    PortForwardRule, VmProfile, VmSettingsUpdate,
};
pub use probe::{DeviceProbe, ProbeInput};
pub use session::{ActiveStateSnapshot, StartVmResponse, TerAppRuntime};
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
        assert!(args.iter().any(|a| a.starts_with("ubd1r=") && a.ends_with("uml_boot/boot.img")));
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
        assert!(prog2.ends_with("libuml_umnet.so"));
        assert!(args2.contains(&"--passt".to_string()));
        assert!(args2.contains(&"root=/dev/ubda".to_string()));
        assert!(args2.contains(&"init=/umarm-init".to_string()));
        assert!(!args2.iter().any(|a| a.starts_with("ubd1r=")));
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
                false,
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
            None,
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
        let fwd_idx = args_local.iter().position(|a| a == "--fwd").unwrap();
        assert_eq!(args_local[fwd_idx + 1], "127.0.0.1/3000,5173,8000,8080");

        vm.port_forwards = "8080:80".into();
        vm.lan_expose = true;
        let (_, args_lan, _) = build_uml_invocation(
            &vm,
            &lib_dir.to_string_lossy(),
            &data_dir.to_string_lossy(),
            None,
        )
        .unwrap();
        let fwd_idx_lan = args_lan.iter().position(|a| a == "--fwd").unwrap();
        assert_eq!(args_lan[fwd_idx_lan + 1], "0.0.0.0/8080:80");

        vm.port_forwards.clear();
        let (_, args_none, _) = build_uml_invocation(
            &vm,
            &lib_dir.to_string_lossy(),
            &data_dir.to_string_lossy(),
            None,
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
        assert!(args.iter().any(|a| a.starts_with("ubd1r=") && a.ends_with("uml_boot/boot.img")));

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
                false,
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
        let (_, args, _) = build_uml_invocation(
            &vm,
            &lib_dir.to_string_lossy(),
            &data_dir.to_string_lossy(),
            Some(&shared_dir),
        )
        .unwrap();
        assert!(args.contains(&"--addr".to_string()) && args.contains(&"10.0.4.15".to_string()));
        assert!(args.contains(&"--gw".to_string()) && args.contains(&"10.0.4.2".to_string()));
        assert!(args.contains(&"--mac".to_string()) && args.contains(&"02:aa:bb:cc:dd:ee".to_string()));
        assert!(args.contains(&"--dns".to_string()) && args.contains(&"9.9.9.9".to_string()));
        assert!(args.contains(&"--isolate-loopback".to_string()));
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
        let disks_dir = dir.path().join("disks");
        std::fs::create_dir_all(&disks_dir).unwrap();
        let base_raw = disks_dir.join("debian-13-nocloud-arm64.raw");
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
        rt.write_input(b"clip set halo-terapp\r");
        std::thread::sleep(Duration::from_millis(80));
        assert_eq!(
            rt.poll_clipboard_event(),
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
        std::thread::sleep(Duration::from_millis(60));
        let snap = rt.poll_snapshot(0).expect("initial snapshot");
        let rev = u64::from_le_bytes(snap[16..24].try_into().unwrap());

        let rt_sender = std::sync::Arc::clone(&rt);
        let t0 = std::time::Instant::now();
        let handle = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(30));
            rt_sender.write_input(b"dtb-check\r");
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
}
