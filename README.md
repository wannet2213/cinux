# TerApp — ARM64 Linux VM Terminal (Rust + Android)

TerApp adalah aplikasi terminal Android bergaya Termux yang menjalankan **kernel Linux ARM64 asli** (bebas dari batasan kernel Android seperti SELinux, seccomp host, dan ketiadaan namespace/cgroup/`dockerd` penuh) dengan **engine inti berbahasa Rust** dan **UI tipis Kotlin Jetpack Compose**.

## Arsitektur Hybrid

```
┌──────────────────────────────────────────────────────────┐
│  Android UI Layer (Kotlin + Jetpack Compose)             │
│  TerminalCanvasView (Canvas + IME) · ExtraKeysBar        │
│  VmManagerScreen · ProbeScreen · VmForegroundService     │
│  AvfBackendBridge (reflection API 34+/35+ crosvm)        │
└──────────────────────────┬───────────────────────────────┘
                           │ JNI (libterapp_core.so)
┌──────────────────────────┴───────────────────────────────┐
│  Rust Core Workspace                                     │
│  • terapp-jni  : JNI bindings + 16KB page-aligned .so    │
│  • terapp-core : Probe, VmProfile, Disk + flate2 gz,     │
│                  PtyProcess (group cleanup), Backends    │
│  • terapp-vmm  : Pure-Rust ARM64 KVM VMM, FDT/DTB v17,   │
│                  PL011 UART, VirtIO-MMIO (blk/net/rng)   │
│  • terapp-term : VT100/ANSI/xterm TrueColor engine       │
└──────────────────────────────────────────────────────────┘
```

### Pluggable VM Backends
1. **UML ARM64 (`libuml_kernel.so` + `libuml_stub.so` + `libuml_umnet.so` + `libuml_passt.so`)** — **Aktif & langsung boot non-root** di Android menggunakan port `zalexdev/linux-um-arm64` (kernel **Linux 7.2.0-rc4 aarch64**, 16 KB guest pages, userspace networking via `umnet` + `passt` yang dapat di-toggle per VM).
2. **AVF (`crosvm` Rust)** — Android 15/16+ (near-native ARM64). Membutuhkan izin `MANAGE_VIRTUAL_MACHINE` via ADB/Shizuku:
   ```bash
   adb shell pm grant com.terapp.linux android.permission.MANAGE_VIRTUAL_MACHINE
   ```
3. **Rust KVM VMM (`/dev/kvm`)** — VMM murni Rust (`terapp-vmm`) lengkap dengan FDT/DTB compiler, PL011 UART, VirtIO-MMIO `blk`/`rng`/`net`. Membutuhkan akses `/dev/kvm` (biasanya root).
4. **QEMU aarch64 TCG (`libqemu_aarch64.so`)** — Fallback universal non-root opsional.
5. **TerApp Recovery Shell (`terapp-sh`)** — Shell kontrol/recovery bawaan untuk probe perangkat, manajemen VM, inspeksi disk, dan validasi DTB (`help`, `probe`, `sysinfo`, `vms`, `create`, `disk`, `dtb-check`, `adb-avf`).

## Build & Pengujian

```bash
# 1. Unduh & verifikasi SHA-256 runtime ARM64 UML + Alpine initramfs instan
./scripts/fetch-uml-runtime.sh

# 2. Jalankan unit test Rust (terapp-term, terapp-vmm, terapp-core)
cargo test --workspace

# 3. Cross-compile Rust JNI (arm64-v8a, 16KB page aligned)
./scripts/build-rust-android.sh

# 4. Build APK & jalankan unit test Kotlin
cd android && ./gradlew testDebugUnitTest assembleDebug

# 5. Install & boot langsung Alpine Linux 7.2 ARM64
adb install -r android/app/build/outputs/apk/debug/app-debug.apk
adb shell am start -n com.terapp.linux/.MainActivity --es autostart_vm alpine-uml-instant
```

## Debian 12 + Docker & Armbian ARM64

- **Alpine ARM64 Instant**: Sudah dibundel di APK (`initramfs-alpine.cpio.gz`). Tekan tombol **Boot Linux** di header terminal untuk langsung masuk ke kernel Linux 7.2 ARM64.
- **Debian 12 Bookworm + Docker (UML ARM64)**: Buka tab **VMs & Image** → katalog **Debian 12 Bookworm + Docker** → ketuk **Unduh**. TerApp akan mengunduh image (`debian-docker.ext4.gz`) dan mengekstraknya otomatis menggunakan `flate2` Rust.
- **Armbian Bookworm Minimal**: Jalankan `./scripts/build-armbian-vm-image.sh ./images armbian` untuk panduan menyiapkan partisi `ext4` Armbian ARM64, lalu impor melalui tab **VMs & Image**.
