<p align="center">
  <img src="assets/cinux-logo.svg" alt="Cinux Logo" width="96" />
</p>

# Cinux — ARM64 Linux VM, Android Terminal & Remote VPS (Rust + Android)

**Cinux** (`com.cinux.linux`, v0.1.0) adalah aplikasi Android ARM64 (`arm64-v8a`, Android 10+ / API 29+) dengan **engine inti murni berbahasa Rust** (`libterapp_core.so`, 16 KB page-aligned) dan **UI tipis Kotlin Jetpack Compose**. Cinux menggabungkan **VM Linux ARM64 asli tanpa root**, **emulator terminal Android bergaya Termux**, dan **klien Remote VPS (SSH, Mosh, Telnet, SFTP, Snippets)** dalam satu aplikasi.

## Fitur Utama

### 1. Real ARM64 Linux VM (Non-Root)
- **Kernel Linux 7.2 ARM64 Bundled (`UML`):** Menggunakan `libuml_kernel.so` + `libuml_stub.so` (User Mode Linux ARM64, 16 KB guest pages) sehingga berjalan di luar batasan kernel Android tanpa root.
- **Disk Alpine Linux OpenRC Bawaan:** Dibundel di dalam APK (`alpine-openrc-arm64.ext4.xz`) untuk boot cepat ke lingkungan OpenRC (`rc-service`).
- **Base Image & Multi-VM Manager:** Kelola Base Image terpisah dari VM (Alpine, Debian 13 Trixie, Debian 12 + Docker, serta dukungan manual/impor Armbian ARM64). Mendukung inisialisasi `systemd_fast`, pembuatan banyak VM dari satu base, dan eksekusi multi-VM secara bersamaan.
- **Native Rust NAT & Live Port Forwarding:** Jaringan userspace (`umnet` + `passt` + NAT Rust bawaan) dengan penerusan port secara langsung (*live*) tanpa perlu me-restart VM.
- **Shared Storage Android:** Folder bersama di `/sdcard/cinux` untuk berbagi file antara Android dan Linux VM.
- **Backend VM Opsional:** Selain UML ARM64, Cinux juga menyediakan arsitektur pluggable untuk **AVF (`crosvm`)** (Android 15/16+ dengan izin `MANAGE_VIRTUAL_MACHINE`), **Rust KVM VMM (`terapp-vmm`)** (`/dev/kvm`), dan **QEMU aarch64 TCG**.

### 2. Android Terminal Emulator
- **Shell Android Lokal:** Berfungsi seperti terminal emulator lokal bergaya Termux saat tidak ada VM yang berjalan.
- **Unified Hideable Tab Bar:** Satu bilah tab terpadu yang dapat disembunyikan untuk berpindah mulus antara tab **Android Terminal**, **VM**, dan sesi **Remote VPS**.
- **2-Row `ExtraKeysBar` & Engine VT100/TrueColor:** Tombol pintas dua baris, renderer ANSI/xterm TrueColor (`terapp-term`), dukungan penuh aplikasi TUI, seleksi teks, serta integrasi clipboard.
- **Header Ringkas:** Kontrol sekunder (ukuran font `A-`/`A+`, clipboard, pilih teks, tampilkan keyboard) ditempatkan rapi di dalam menu Hamburger (`☰`).

### 3. Remote VPS Client (100% Pure Rust)
- **SSH (`russh`):** Autentikasi password, SSH key, dan *keyboard-interactive*; verifikasi fingerprint **TOFU / deteksi MITM** (`SHA-256`); manajemen kunci (generate **Ed25519 / ECDSA-P256 / RSA-4096**, impor PEM/file, salin public key, dan *deploy* ke `~/.ssh/authorized_keys`).
- **Mosh (UDP) (`mosh-rs`):** Bootstrap melalui SSH, prediksi *local echo* adaptif, roaming instan saat berpindah **Wi-Fi ↔ Seluler**, dan *auto-fallback* ke SSH jika `mosh-server` tidak tersedia.
- **Telnet:** Implementasi RFC 854 murni Rust dengan dukungan `NAWS` (auto-resize), `TTYPE` (`xterm-256color`), `SGA`, dan `ECHO`.
- **SFTP File Manager:** Penjelajahan direktori, *streaming* upload/download dengan progres dan pembatalan, `mkdir`/`rename`/`chmod`/`delete`, serta editor teks cepat (tampilan *dual-pane* pada layar lebar `>= 600dp`, toggle pada ponsel).
- **Snippets:** Template perintah dengan parameter `{{var}}` interaktif dan dukungan siaran (*broadcast*) ke banyak tab sekaligus.
- **Android Keystore Vault:** Kredensial sensitif (password & private key) dienkripsi per item menggunakan **AndroidKeyStore `AES-256-GCM`** dengan IV acak 12 byte di `noBackupFilesDir/remote_secrets.enc` (dikecualikan dari backup cloud dan transfer perangkat).

## Arsitektur Hybrid

```text
┌────────────────────────────────────────────────────────────────┐
│  Cinux Android UI (Kotlin + Jetpack Compose)                   │
│  Bottom Bar: Terminal | Remote | VM | Probe                    │
│  TerminalCanvasView · Unified Tab Bar · ExtraKeysBar           │
│  RemoteScreen (Hosts/SFTP/Keys/Snippets) · VmManagerScreen     │
│  CredentialVault (AndroidKeyStore AES-256-GCM)                 │
│  VmForegroundService · AvfBackendBridge (crosvm API 34+/35+)   │
└───────────────────────────────┬────────────────────────────────┘
                                │ JNI (libterapp_core.so)
┌───────────────────────────────┴────────────────────────────────┐
│  Rust Core Workspace                                           │
│  • terapp-jni  : Binding JNI + ELF 16 KB page-aligned .so      │
│  • terapp-core : Probe, VM & Base Manager, Disk (flate2/xz),   │
│                  PtyProcess, NAT & Live Port Forwarding,       │
│                  Remote Store (hosts/keys/snippets/known_hosts)│
│                  SSH (russh), SFTP (russh-sftp),               │
│                  Mosh (mosh-rs), Telnet (RFC 854)              │
│  • terapp-vmm  : Pure-Rust ARM64 KVM VMM, FDT/DTB v17,         │
│                  PL011 UART, VirtIO-MMIO (blk/net/rng)         │
│  • terapp-term : VT100/ANSI/xterm TrueColor terminal engine    │
└────────────────────────────────────────────────────────────────┘
```

## Build & Pengujian

```bash
# 1. Unduh & verifikasi runtime ARM64 UML
./scripts/fetch-uml-runtime.sh

# 2. Bangun disk Alpine Linux OpenRC bawaan (opsional bila belum tersedia)
./scripts/build-alpine-openrc-disk.sh

# 3. Jalankan unit & integration test Rust (terapp-term, terapp-vmm, terapp-core)
cargo test --workspace

# 4. Cross-compile Rust JNI (arm64-v8a, 16 KB page-aligned)
./scripts/build-rust-android.sh

# 5. Jalankan unit test Kotlin & build APK Debug + Release
cd android && ./gradlew testDebugUnitTest assembleDebug assembleRelease

# 6. Install APK release ke perangkat Android ARM64
adb install -r android/app/build/outputs/apk/release/app-release.apk
```

### Catatan AVF (Opsional — Android 15/16+)
Untuk mengaktifkan backend AVF (`crosvm`), berikan izin melalui ADB/Shizuku:

```bash
adb shell pm grant com.cinux.linux android.permission.MANAGE_VIRTUAL_MACHINE
```

## Persyaratan & Lisensi
- **Perangkat:** Android 10+ (API 29+), arsitektur `arm64-v8a`.
- **Lisensi:** MIT.
