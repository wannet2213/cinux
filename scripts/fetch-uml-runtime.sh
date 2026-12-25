#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
BASE_URL="https://github.com/zalexdev/linux-um-arm64/releases/download/prebuilt-20260816"
JNI_DIR="$ROOT/android/app/src/main/jniLibs/arm64-v8a"
ASSET_DIR="$ROOT/android/app/src/main/assets"
TMP_DIR="$(mktemp -d)"
trap 'rm -rf "$TMP_DIR"' EXIT

mkdir -p "$JNI_DIR" "$ASSET_DIR"

echo "Downloading SHA256SUMS and ARM64 UML runtime assets from prebuilt-20260816..."
for f in SHA256SUMS linux stub_exe umnet passt initramfs-alpine.cpio.gz; do
  echo "  -> $f"
  curl -fL --retry 3 --progress-bar -o "$TMP_DIR/$f" "$BASE_URL/$f"
done

echo "Verifying SHA-256 checksums..."
(
  cd "$TMP_DIR"
  grep -E ' (linux|stub_exe|umnet|passt|initramfs-alpine\.cpio\.gz)$' SHA256SUMS | sha256sum -c -
)

install -m 0755 "$TMP_DIR/linux" "$JNI_DIR/libuml_kernel.so"
install -m 0755 "$TMP_DIR/stub_exe" "$JNI_DIR/libuml_stub.so"
install -m 0755 "$TMP_DIR/umnet" "$JNI_DIR/libuml_umnet.so"
install -m 0755 "$TMP_DIR/passt" "$JNI_DIR/libuml_passt.so"
install -m 0644 "$TMP_DIR/initramfs-alpine.cpio.gz" "$ASSET_DIR/initramfs-alpine.cpio.gz"

echo "Installed UML runtime assets:"
ls -lh "$JNI_DIR"/libuml_*.so "$ASSET_DIR/initramfs-alpine.cpio.gz"
