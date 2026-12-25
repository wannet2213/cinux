#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
SDK_DIR="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-/home/wannet/Android/Sdk}}"
NDK_DIR="${ANDROID_NDK_HOME:-}"

if [[ -z "$NDK_DIR" ]]; then
  if [[ -d "$SDK_DIR/ndk/28.2.13676358" ]]; then
    NDK_DIR="$SDK_DIR/ndk/28.2.13676358"
  else
    NDK_DIR="$(find "$SDK_DIR/ndk" -maxdepth 1 -mindepth 1 -type d | sort -V | tail -n 1)"
  fi
fi

if [[ -z "$NDK_DIR" || ! -d "$NDK_DIR" ]]; then
  echo "ERROR: Android NDK not found under $SDK_DIR/ndk" >&2
  exit 1
fi

TOOLCHAIN="$NDK_DIR/toolchains/llvm/prebuilt/linux-x86_64/bin"
API="${ANDROID_API:-29}"

export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$TOOLCHAIN/aarch64-linux-android${API}-clang"
export CC_aarch64_linux_android="$TOOLCHAIN/aarch64-linux-android${API}-clang"
export AR_aarch64_linux_android="$TOOLCHAIN/llvm-ar"
# Enforce 16KB page alignment for Android 15/16+ devices
export CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS="-C link-arg=-Wl,-z,max-page-size=16384"

echo "Building libterapp_core.so (aarch64-linux-android, API $API, NDK $(basename "$NDK_DIR"))..."
(
  cd "$ROOT"
  cargo build -p terapp-jni --target aarch64-linux-android --release
)

OUT_DIR="$ROOT/android/app/src/main/jniLibs/arm64-v8a"
mkdir -p "$OUT_DIR"
cp "$ROOT/target/aarch64-linux-android/release/libterapp_core.so" "$OUT_DIR/libterapp_core.so"
echo "Installed -> $OUT_DIR/libterapp_core.so"
