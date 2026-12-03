#!/bin/sh
# install-bootimg.sh <system-toplevel>
# NixOS boot-loader hook for the Cloud Key Gen2 Plus (boot.loader.external).
#
# Builds an Android boot image (header v0, the layout the stock LK "aboot"
# accepts) from the new system's kernel, DTB and initrd, then:
#   1. saves the image now in the boot partition to /boot/cloudkey/previous.img
#   2. writes the new image to the boot partition (GPT name "boot")
#   3. marks the boot "pending": cloudkey-boot-confirm.service must confirm it,
#      or the previous image is restored (boot-level rollback).
# It refuses to write if any check fails. It never touches another partition.
set -eu
top=${1:?usage: install-bootimg.sh <system-toplevel>}
# Test overrides (tests/unit/install-bootimg-pin-test.sh): CK_STATE,
# CK_BOOTDEV, CK_BOOT_MAX_BYTES.
state=${CK_STATE:-/boot/cloudkey}
mkdir -p "$state"

# Keep the rollback system alive (GC root). The hook PATH has no sh, so call the
# helper through the absolute shell from Nix. A failure must not stop the
# install, but it must be visible.
pin_previous() {
    @runtimeShell@ @pinPrevious@ "$state/previous.img" ||
        echo "install-bootimg: WARNING: could not pin the rollback system ($state/previous.img)" >&2
}

part() {
    for p in /sys/block/mmcblk0/mmcblk0p*; do
        grep -qx "PARTNAME=$1" "$p/uevent" 2>/dev/null && { echo "/dev/${p##*/}"; return 0; }
    done
    return 1
}
if [ -n "${CK_BOOTDEV:-}" ]; then
    bootdev=$CK_BOOTDEV
else
    bootdev=$(part boot) || { echo "no partition named boot" >&2; exit 1; }
fi

dtb=$(find "$top/dtbs/" -name '@dtbName@' | head -1)
[ -n "$dtb" ] || { echo "DTB @dtbName@ not found in $top/dtbs" >&2; exit 1; }
cmdline="init=$top/init $(cat "$top/kernel-params")"

work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
gzip -9n -c "$top/kernel" > "$work/Image.gz"
cat "$work/Image.gz" "$dtb" > "$work/Image.gz-dtb"
cat > "$work/bootimg.cfg" <<EOF
pagesize = 0x1000
kerneladdr = 0x80008000
ramdiskaddr = 0x81000000
secondaddr = 0x80f00000
tagsaddr = 0x80000100
name =
cmdline = $cmdline
EOF
abootimg --create "$work/boot.img" -f "$work/bootimg.cfg" -k "$work/Image.gz-dtb" -r "$top/initrd"

[ "$(head -c 8 "$work/boot.img")" = "ANDROID!" ] || { echo "bad image header" >&2; exit 1; }
size=$(stat -c %s "$work/boot.img")
if [ -n "${CK_BOOT_MAX_BYTES:-}" ]; then
    max=$CK_BOOT_MAX_BYTES
else
    max=$(( $(cat "/sys/class/block/${bootdev#/dev/}/size") * 512 ))
fi
[ "$size" -le "$max" ] || { echo "image $size > partition $max" >&2; exit 1; }

new_sha=$(sha256sum "$work/boot.img" | cut -d' ' -f1)
cur_sha=$(head -c "$size" "$bootdev" | sha256sum | cut -d' ' -f1)
# Keep an existing rollback image's system alive on every install-hook run,
# including when the new image is already present or a boot is still pending.
if [ -e "$state/previous.img" ]; then
    pin_previous
fi
if [ "$new_sha" = "$cur_sha" ]; then
    echo "boot partition already holds this image"; exit 0
fi

# Keep the image that booted us as the rollback target (only when the
# current boot is confirmed; never overwrite a good previous with a bad one).
if [ ! -e "$state/pending" ]; then
    dd if="$bootdev" of="$state/previous.img.tmp" bs=1M 2>/dev/null
    mv "$state/previous.img.tmp" "$state/previous.img"
    # Keep the system that previous.img starts: gc must not remove it (issue #8).
    pin_previous
fi
cp "$work/boot.img" "$state/current.img"
dd if="$work/boot.img" of="$bootdev" bs=1M conv=fsync 2>/dev/null
sync
[ "$(head -c "$size" "$bootdev" | sha256sum | cut -d' ' -f1)" = "$new_sha" ] || { echo "write verify FAILED" >&2; exit 1; }
echo "$top" > "$state/pending"
echo "installed boot image for $top (sha256 $new_sha); boot is pending confirmation"
