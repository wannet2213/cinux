#!/usr/bin/env bash
set -euo pipefail

# Helper script to fetch ARM64 rootfs images for TerApp:
#   - debian-uml : Debian 12 Bookworm + Docker ext4 image for UML ARM64 (zalexdev/linux-um-arm64)
#   - debian-12  : Official Debian 12 Bookworm nocloud ARM64 raw image
#   - debian-13  : Official Debian 13 Trixie nocloud ARM64 raw image
#   - armbian    : Print instructions for Armbian uefi-arm64 / minimal ext4 rootfs

OUT_DIR="${1:-$PWD/images}"
DISTRO="${2:-debian-uml}"
mkdir -p "$OUT_DIR"

case "$DISTRO" in
  debian-uml)
    URL="https://github.com/zalexdev/linux-um-arm64/releases/download/prebuilt-20260816/debian-docker.ext4.gz"
    DEST="$OUT_DIR/debian-docker.ext4.gz"
    ;;
  debian-12)
    URL="https://cloud.debian.org/images/cloud/bookworm/latest/debian-12-nocloud-arm64.raw"
    DEST="$OUT_DIR/debian-12-nocloud-arm64.raw"
    ;;
  debian-13)
    URL="https://cloud.debian.org/images/cloud/trixie/latest/debian-13-nocloud-arm64.raw"
    DEST="$OUT_DIR/debian-13-nocloud-arm64.raw"
    ;;
  armbian)
    cat <<'EOF'
Armbian generic ARM64 cloud/VM image:
  1. Download uefi-arm64 minimal Debian image from:
     https://armbian.com/download/?device_name=uefi-arm64
     or build locally via:
       git clone --depth 1 https://github.com/armbian/build.git
       cd build && ./compile.sh BETA=no BOARD=uefi-arm64 BRANCH=cloud RELEASE=bookworm BUILD_DESKTOP=no BUILD_MINIMAL=yes
  2. For UML ARM64 (non-root), extract the ext4 rootfs partition into a raw ext4 file
     (e.g., armbian-bookworm.ext4) and push it to Android:
       adb push armbian-bookworm.ext4 /sdcard/Download/
     For KVM/QEMU/AVF, also push a generic ARM64 virt kernel `Image`:
       adb push Image /sdcard/Download/
  3. Open TerApp -> tab VMs & Image -> Import Disk (and Import Kernel if using KVM/QEMU/AVF).
EOF
    exit 0
    ;;
  *)
    echo "Usage: $0 [out_dir] [debian-uml|debian-12|debian-13|armbian]" >&2
    exit 1
    ;;
esac

echo "Downloading $URL -> $DEST"
curl -fL --retry 3 --progress-bar -o "$DEST" "$URL"

if [[ "$DEST" == *.gz ]]; then
  echo "Extracting $DEST..."
  gunzip -f "$DEST"
  DEST="${DEST%.gz}"
fi

cat <<EOF

Selesai! File disk tersimpan di: $DEST
Langkah selanjutnya untuk diimpor ke TerApp:
  adb push "$DEST" /sdcard/Download/
Lalu buka TerApp -> tab VMs & Image -> pilih VM -> Import Disk.
(Untuk Debian 12 + Docker UML, Anda juga dapat mengunduh & mengekstrak langsung di dalam aplikasi dari tab VMs & Image.)
EOF
