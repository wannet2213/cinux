#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
ASSET_DIR="$ROOT/android/app/src/main/assets"
OUT_XZ="$ASSET_DIR/alpine-openrc-arm64.ext4.xz"

ALPINE_BRANCH="v3.25"
ALPINE_VER="3.25.1"
MINIROOTFS_URL="https://dl-cdn.alpinelinux.org/alpine/${ALPINE_BRANCH}/releases/aarch64/alpine-minirootfs-${ALPINE_VER}-aarch64.tar.gz"
MINIROOTFS_SHA256_URL="${MINIROOTFS_URL}.sha256"
X86_MAIN_INDEX_URL="https://dl-cdn.alpinelinux.org/alpine/${ALPINE_BRANCH}/main/x86_64/"
APK_STATIC_FALLBACK="apk-tools-static-3.0.15-r0.apk"

TMP_DIR="$(mktemp -d /tmp/cinux-alpine-build.XXXXXX)"
trap 'rm -rf "$TMP_DIR"' EXIT

MINIROOTFS_TGZ="$TMP_DIR/alpine-minirootfs.tar.gz"
MINIROOTFS_SHA="$TMP_DIR/alpine-minirootfs.tar.gz.sha256"
APK_TOOLS_APK="$TMP_DIR/apk-tools-static.apk"
APK_STATIC="$TMP_DIR/apk.static"
ROOTFS="$TMP_DIR/rootfs"
IMG="$TMP_DIR/alpine-openrc-arm64.ext4"
TMP_XZ="$TMP_DIR/alpine-openrc-arm64.ext4.xz"

mkdir -p "$ROOTFS" "$ASSET_DIR"

echo "[1/6] Downloading Alpine minirootfs ${ALPINE_VER} (aarch64)..."
curl -fL --retry 3 --progress-bar -o "$MINIROOTFS_TGZ" "$MINIROOTFS_URL"
curl -fsSL --retry 3 -o "$MINIROOTFS_SHA" "$MINIROOTFS_SHA256_URL"
EXPECTED_SHA="$(awk '{print $1}' "$MINIROOTFS_SHA")"
ACTUAL_SHA="$(sha256sum "$MINIROOTFS_TGZ" | awk '{print $1}')"
if [[ "$EXPECTED_SHA" != "$ACTUAL_SHA" ]]; then
  echo "ERROR: SHA-256 mismatch for minirootfs (expected $EXPECTED_SHA, got $ACTUAL_SHA)" >&2
  exit 1
fi
echo "  SHA-256 OK: $ACTUAL_SHA"

echo "[2/6] Downloading host x86_64 apk-tools-static..."
APK_FILE="$(curl -fsSL --retry 3 "$X86_MAIN_INDEX_URL" \
  | grep -oE 'apk-tools-static-[0-9][^"]+\.apk' \
  | sort -V \
  | tail -n 1 || true)"
if [[ -z "$APK_FILE" ]]; then
  APK_FILE="$APK_STATIC_FALLBACK"
fi
echo "  Using $APK_FILE"
curl -fL --retry 3 --progress-bar -o "$APK_TOOLS_APK" "${X86_MAIN_INDEX_URL}${APK_FILE}"

python3 - "$APK_TOOLS_APK" "$APK_STATIC" <<'PY'
import io, os, sys, tarfile

apk_path, out_path = sys.argv[1], sys.argv[2]
with open(apk_path, "rb") as f:
    data = f.read()

pos = 0
found = False
while True:
    idx = data.find(b"\x1f\x8b\x08", pos)
    if idx == -1:
        break
    try:
        with tarfile.open(fileobj=io.BytesIO(data[idx:]), mode="r:gz") as tf:
            for member in tf.getmembers():
                if member.name.lstrip("./") == "sbin/apk.static" and member.isfile():
                    src = tf.extractfile(member)
                    with open(out_path, "wb") as dst:
                        dst.write(src.read())
                    os.chmod(out_path, 0o755)
                    found = True
                    break
    except Exception:
        pass
    if found:
        break
    pos = idx + 3

if not found:
    sys.exit("ERROR: sbin/apk.static not found inside apk-tools-static archive")
PY

echo "[3/6] Building Alpine rootfs with OpenRC inside fakeroot..."
fakeroot -- bash -euo pipefail -c '
  MINIROOTFS_TGZ="$1"
  APK_STATIC="$2"
  ROOTFS="$3"
  IMG="$4"

  tar --numeric-owner -xzf "$MINIROOTFS_TGZ" -C "$ROOTFS"

  "$APK_STATIC" \
    --arch aarch64 \
    --root "$ROOTFS" \
    --repositories-file "$ROOTFS/etc/apk/repositories" \
    --keys-dir "$ROOTFS/etc/apk/keys" \
    --no-scripts \
    --no-cache \
    add alpine-base openrc iproute2-minimal iptables ca-certificates-bundle e2fsprogs-extra

  chown -hR 0:0 "$ROOTFS"
  chown 0:42 "$ROOTFS/etc/shadow"
  chmod 0640 "$ROOTFS/etc/shadow"

  # apk.static bypasses fakeroot LD_PRELOAD, so execute-only setuid files (e.g. bbsuid 4111)
  # are unreadable by mke2fs unless owner-read is enabled inside fakeroot.
  find "$ROOTFS" -type f ! -perm -u+r -exec chmod u+r {} +
  for bbsuid in "$ROOTFS/bin/bbsuid" "$ROOTFS/usr/bin/bbsuid"; do
    if [ -f "$bbsuid" ]; then
      chmod 4755 "$bbsuid"
    fi
  done

  mkdir -p \
    "$ROOTFS/root" \
    "$ROOTFS/tmp" \
    "$ROOTFS/run" \
    "$ROOTFS/mnt/cinux" \
    "$ROOTFS/usr/local/sbin" \
    "$ROOTFS/usr/local/bin" \
    "$ROOTFS/etc/runlevels/sysinit" \
    "$ROOTFS/etc/runlevels/boot" \
    "$ROOTFS/etc/runlevels/default" \
    "$ROOTFS/etc/runlevels/shutdown"
  chmod 0700 "$ROOTFS/root"
  chmod 1777 "$ROOTFS/tmp"

  printf "cinux\n" > "$ROOTFS/etc/hostname"
  printf "127.0.0.1\tlocalhost cinux\n::1\t\tlocalhost\n" > "$ROOTFS/etc/hosts"

  cat <<'\''EOF'\'' >> "$ROOTFS/etc/rc.conf"

# cinux-rc-begin
rc_sys="uml"
rc_interactive="NO"
rc_depend_strict="NO"
rc_cgroup_mode="unified"
# cinux-rc-end
EOF

  add_runlevel() {
    local level="$1"
    shift
    for svc in "$@"; do
      if [ -e "$ROOTFS/etc/init.d/$svc" ]; then
        ln -sfn "/etc/init.d/$svc" "$ROOTFS/etc/runlevels/$level/$svc"
      fi
    done
  }

  add_runlevel sysinit devfs dmesg cgroups
  add_runlevel boot procfs root localmount hostname loopback sysctl bootmisc
  add_runlevel default local
  add_runlevel shutdown killprocs mount-ro savecache

  if [ -f "$ROOTFS/etc/inittab" ] && [ ! -f "$ROOTFS/etc/inittab.cinux.orig" ]; then
    cp -p "$ROOTFS/etc/inittab" "$ROOTFS/etc/inittab.cinux.orig"
  fi
  cat <<'\''EOF'\'' > "$ROOTFS/etc/inittab"
::sysinit:/sbin/openrc sysinit
::sysinit:/sbin/openrc boot
::wait:/sbin/openrc default
tty0::respawn:/usr/local/sbin/cinux-console.sh
::ctrlaltdel:/sbin/reboot
::shutdown:/sbin/openrc shutdown
EOF

  for rel in \
    bin/busybox \
    bin/sh \
    sbin/init \
    sbin/openrc \
    sbin/openrc-run \
    sbin/rc-service \
    sbin/service \
    bin/rc-status \
    sbin/rc-update \
    etc/alpine-release \
    etc/ssl/certs/ca-certificates.crt
  do
    if [ ! -e "$ROOTFS/$rel" ] && [ ! -L "$ROOTFS/$rel" ]; then
      echo "ERROR: Missing required file in rootfs: $rel" >&2
      exit 1
    fi
  done

  for tool in ip iptables resize2fs; do
    if [ ! -e "$ROOTFS/sbin/$tool" ] && [ ! -L "$ROOTFS/sbin/$tool" ] \
       && [ ! -e "$ROOTFS/usr/sbin/$tool" ] && [ ! -L "$ROOTFS/usr/sbin/$tool" ]; then
      echo "ERROR: Missing required tool in rootfs (sbin/ or usr/sbin/): $tool" >&2
      exit 1
    fi
  done

  echo "  Creating 512 MiB sparse ext4 image..."
  /usr/sbin/mke2fs -t ext4 -L cinux-alpine -m 1 \
    -E lazy_itable_init=0,lazy_journal_init=0 \
    -d "$ROOTFS" "$IMG" 512M
' _ "$MINIROOTFS_TGZ" "$APK_STATIC" "$ROOTFS" "$IMG"

echo "[4/6] Checking ext4 filesystem integrity..."
/usr/sbin/e2fsck -fn "$IMG"

echo "[5/6] Compressing single-stream xz image (xz -6 -c)..."
xz -6 -c "$IMG" > "$TMP_XZ"

echo "[6/6] Installing to $OUT_XZ..."
install -m 0644 "$TMP_XZ" "$OUT_XZ"
ls -lh "$OUT_XZ"
sha256sum "$OUT_XZ"
