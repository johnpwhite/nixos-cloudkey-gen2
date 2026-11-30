#!/usr/bin/env bash
# run-zfs-root-test.sh — EMULATION test of stage 1 with the root on ZFS.
# Proves that the initrd of a cloudkey.root.fsType = "zfs" system loads the
# zfs module, imports the pool and mounts the root dataset, and that a
# missing pool runs the stage-1 failure hook. It says nothing about the
# eMMC or the Cloud Key hardware.
#
# Usage: tests/emulation/run-zfs-root-test.sh <build-host|local> <flake-dir-on-host>
#   "local": run on this machine (for example inside a host-lease on the build host).
#   The build host needs Nix, root, losetup and ZFS (the zfs module loaded);
#   the flake directory is a copy of this repository on that host.
# It builds nixosConfigurations.example-zfs-root, makes a 1 GiB test disk
# with GPT partitions named boot, recovery and appdata, creates the pool
# "ckroot" on appdata (exported again before QEMU starts), and boots the
# system's own kernel and initrd in QEMU "virt" (Cortex-A53, TCG).
# The root dataset holds a static busybox and /test-init, which prints
# what is mounted on / and powers off. Scenarios:
#   A  pool present  -> / is ckroot/root (zfs), test-init runs
#   B  no pool       -> stage 1 fails and runs the cloudkey failure hook
set -euo pipefail
host=${1:?build host}; src=${2:?flake directory on the build host}
w=/var/tmp/cloudkey-zfsroot-test
pass=0; fail=0
ok()  { echo "PASS: $*"; pass=$((pass+1)); }
bad() { echo "FAIL: $*"; fail=$((fail+1)); }
rsh() { if [ "$host" = local ]; then bash -c "$1"; else ssh "$host" "$1"; fi; }

# shellcheck disable=SC2087  # local variables are meant to expand here
rsh "bash -s" <<EOF
set -euo pipefail
if zpool list ckroot >/dev/null 2>&1; then echo "a pool named ckroot exists on this host; refusing" >&2; exit 1; fi
rm -rf $w && mkdir -p $w/mnt && cd $w
TOP=\$(nix build --no-link --print-out-paths "path:$src#nixosConfigurations.example-zfs-root.config.system.build.toplevel")
BB=\$(nix build --no-link --print-out-paths --impure --expr \
  "(builtins.getFlake \"path:$src\").inputs.nixpkgs.legacyPackages.x86_64-linux.pkgsCross.aarch64-multiplatform.pkgsStatic.busybox")
QEMU=\$(nix build --no-link --print-out-paths nixpkgs#qemu | grep -vE -- "-(man|doc|ga|debug)\$" | head -1)
SG=\$(nix build --no-link --print-out-paths nixpkgs#gptfdisk | grep -vE -- "-(man|doc)\$" | head -1)
echo "\$TOP" > top.path; echo "\$QEMU" > qemu.path
ls -lL "\$TOP/initrd" | awk '{print "initrd bytes:", \$5}'

truncate -s 1G disk.img
\$SG/bin/sgdisk -o -n 1:2048:+16M -c 1:boot -n 2:0:+16M -c 2:recovery -n 3:0:0 -c 3:appdata disk.img >/dev/null
off2=\$(( \$(\$SG/bin/sgdisk -i 2 disk.img | sed -n 's/^First sector: \([0-9]*\).*/\1/p') * 512 ))
{ printf 'ANDROID!'; head -c \$((16*1024*1024-8)) /dev/urandom; } > rec.bin
dd if=rec.bin of=disk.img bs=1M seek=\$((off2/1048576)) conv=notrunc status=none
cp --sparse=always disk.img disk-B.img          # scenario B: no pool

LOOP=\$(losetup -fP --show disk.img)
cleanup() { umount $w/mnt 2>/dev/null || true; zpool export ckroot 2>/dev/null || true; losetup -d "\$LOOP" 2>/dev/null || true; }
trap cleanup EXIT
udevadm settle 2>/dev/null || true
zpool create -o cachefile=none -o ashift=12 -O mountpoint=none -O compression=lz4 \
  -O atime=off -O xattr=sa -O acltype=posixacl ckroot "\${LOOP}p3"
zfs create -o mountpoint=legacy ckroot/root
mount -t zfs ckroot/root $w/mnt
mkdir -p $w/mnt/bin $w/mnt/proc $w/mnt/dev $w/mnt/sys
cp "\$BB/bin/busybox" $w/mnt/bin/busybox
cat > $w/mnt/test-init <<'INIT'
#!/bin/busybox sh
/bin/busybox mount -t proc proc /proc
echo "ZFS-ROOT-TEST: test-init running"
/bin/busybox grep ' / ' /proc/mounts | /bin/busybox sed 's/^/ZFS-ROOT-TEST mount: /'
/bin/busybox poweroff -f
INIT
chmod 755 $w/mnt/test-init
umount $w/mnt
zpool export ckroot
losetup -d "\$LOOP"; trap - EXIT
EOF

run_qemu() {  # run_qemu <disk> <log> <timeout-s>
    rsh "cd $w && TOP=\$(cat top.path) && timeout $3 \$(cat qemu.path)/bin/qemu-system-aarch64 \
        -M virt -cpu cortex-a53 -smp 2 -m 1024 -nographic -no-reboot \
        -kernel \$TOP/kernel -initrd \$TOP/initrd \
        -append \"\$(sed 's/console=[^ ]*//g' \$TOP/kernel-params) console=ttyAMA0 init=/test-init boot.shell_on_fail=0\" \
        -drive file=$1,if=none,id=d0,format=raw -device virtio-blk-pci,drive=d0,serial=ckemu > $2 2>&1; echo qemu-exit=\$? >> $2"
}

echo "== A: pool present -> root on ckroot/root"
run_qemu disk.img serial-A.log 900
rsh "grep -q 'ZFS-ROOT-TEST: test-init running' $w/serial-A.log" && ok "A: stage 2 init ran from the ZFS root" || bad "A: test-init did not run"
rsh "grep -qE 'ZFS-ROOT-TEST mount: ckroot/root / zfs' $w/serial-A.log" && ok "A: / is ckroot/root (zfs)" || bad "A: / is not ckroot/root"
rsh "grep -qiE 'zfs.*(loaded|ZFS: Loaded module)' $w/serial-A.log" && ok "A: zfs module loaded in stage 1" || echo "INFO: no zfs load line in the log (quiet loglevel)"

echo "== B: no pool -> stage-1 failure hook"
run_qemu disk-B.img serial-B.log 300
rsh "grep -q 'cloudkey: stage 1 failed' $w/serial-B.log" && ok "B: failure hook ran" || bad "B: no failure hook message"
rsh "! grep -q 'ZFS-ROOT-TEST: test-init running' $w/serial-B.log" && ok "B: no root, no stage 2" || bad "B: stage 2 ran without a pool"

mkdir -p "${CK_LOG_DIR:-/tmp}"; for s in A B; do rsh "cat $w/serial-$s.log" > "${CK_LOG_DIR:-/tmp}/zfsroot-serial-$s.log" 2>/dev/null || true; done
rsh "rm -rf $w"
echo "== result: $pass passed, $fail failed (serial logs in ${CK_LOG_DIR:-/tmp})"
[ "$fail" = 0 ]
