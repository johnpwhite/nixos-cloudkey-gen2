#!/usr/bin/env bash
# run-test-initramfs.sh — EMULATION test of the first-boot probe image.
# Proves the init logic only; it says nothing about Cloud Key hardware.
#
# Usage: tests/emulation/run-test-initramfs.sh <build-host> <kernel-store-path> <initrd-store-path>
#   The build host needs Nix (QEMU comes from nixpkgs) and holds the paths.
# Scenarios (QEMU "virt", Cortex-A53, TCG, the same kernel as the device image):
#   A  network + SSH with the project key; "touch /run/cloudkey-keep" stops the dead-man
#   B  network, nobody connects: dead-man copies "recovery" over "boot", reboots
#   C  no network: fallback after cloudkey.netwait
# The fake disk has GPT partitions named "boot" and "recovery", like the eMMC.
set -euo pipefail
host=${1:?build host}; kernel=${2:?kernel store path}; initrd=${3:?initrd store path}
key=${CK_TEST_KEY:?set CK_TEST_KEY to the private key matching the test image}
w=/var/tmp/cloudkey-emutest
pass=0; fail=0
ok()  { echo "PASS: $*"; pass=$((pass+1)); }
bad() { echo "FAIL: $*"; fail=$((fail+1)); }

ssh "$host" "rm -rf $w && mkdir -p $w"
# shellcheck disable=SC2087  # local variables are meant to expand here
ssh "$host" "bash -s" <<EOF
set -e
cd $w
QEMU=\$(nix build --no-link --print-out-paths nixpkgs#qemu | grep -vE -- "-(man|doc|ga|debug)\$" | head -1)
echo "\$QEMU" > qemu.path
SG=\$(nix build --no-link --print-out-paths nixpkgs#gptfdisk | grep -vE -- "-(man|doc)\$" | head -1)
truncate -s 64M disk.img
\$SG/bin/sgdisk -o -n 1:2048:+16M -c 1:boot -n 2:0:+16M -c 2:recovery disk.img >/dev/null
# recovery = "ANDROID!" + random; boot = zeros
off2=\$(( \$(\$SG/bin/sgdisk -i 2 disk.img | sed -n 's/^First sector: \([0-9]*\).*/\1/p') * 512 ))
{ printf 'ANDROID!'; head -c \$((16*1024*1024-8)) /dev/urandom; } > rec.bin
dd if=rec.bin of=disk.img bs=1M seek=\$((off2/1048576)) conv=notrunc status=none
echo "\$off2" > off2
EOF

run_qemu() {  # run_qemu <name> <netdev-args> <extra-append> <timeout-s>   (returns serial log path)
    ssh "$host" "cd $w && cp disk.img disk-$1.img && timeout $4 \$(cat qemu.path)/bin/qemu-system-aarch64 \
        -M virt -cpu cortex-a53 -smp 2 -m 1024 -nographic -no-reboot \
        -kernel $kernel/Image -initrd $initrd \
        -append 'console=ttyAMA0 cloudkey.disk=vda $3' \
        -drive file=disk-$1.img,if=virtio,format=raw $2 > serial-$1.log 2>&1; echo qemu-exit=\$? >> serial-$1.log" &
}

echo "== A: network + SSH + keep"
run_qemu A "-netdev user,id=n,hostfwd=tcp:127.0.0.1:2222-:22 -device virtio-net-pci,netdev=n" "cloudkey.netwait=60 cloudkey.deadman=90" 400
qpid=$!
for _ in $(seq 1 60); do ssh "$host" "grep -q 'cloudkey: ready' $w/serial-A.log" 2>/dev/null && break; sleep 5; done
sshA=(ssh -i "$key" -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o ConnectTimeout=10 -J "$host" -p 2222 root@127.0.0.1)
if out=$("${sshA[@]}" 'uname -r; touch /run/cloudkey-keep; echo keep-set' 2>/dev/null); then
    echo "$out" | grep -q keep-set && ok "A: SSH login with project key (kernel $(echo "$out" | head -1))" || bad "A: SSH output: $out"
else bad "A: SSH login failed"; fi
sleep 110   # past the 90 s dead-man
if "${sshA[@]}" true 2>/dev/null; then ok "A: still up after dead-man time (keep honoured)"; else bad "A: system gone after keep"; fi
ssh "$host" "pkill -f 'disk-[A][.]img' || true"; wait $qpid 2>/dev/null || true

echo "== B: network, nobody connects -> recovery copied over boot"
run_qemu B "-netdev user,id=n -device virtio-net-pci,netdev=n" "cloudkey.netwait=60 cloudkey.deadman=40" 400
wait $!
ssh "$host" "cd $w && grep -q 'copying /dev/vda2 (recovery) over /dev/vda1 (boot)' serial-B.log" && ok "B: dead-man fired and copied" || bad "B: no copy message"
ssh "$host" "cd $w && cmp <(dd if=disk-B.img bs=512 skip=2048 count=32768 status=none) rec.bin" && ok "B: boot partition now equals recovery image" || bad "B: boot partition differs from recovery"
ssh "$host" "grep -q 'qemu-exit=0' $w/serial-B.log" && ok "B: system rebooted (QEMU -no-reboot exit)" || bad "B: no reboot"

echo "== C: no network -> fallback after netwait"
run_qemu C "-nic none" "cloudkey.netwait=20 cloudkey.deadman=600" 300
wait $!
ssh "$host" "grep -q 'no network interface after 20s' $w/serial-C.log" && ok "C: no-network fallback fired" || bad "C: no fallback message"
ssh "$host" "cd $w && cmp <(dd if=disk-C.img bs=512 skip=2048 count=32768 status=none) rec.bin" && ok "C: boot partition now equals recovery image" || bad "C: copy missing"

mkdir -p "${CK_LOG_DIR:-/tmp}"; for s in A B C; do ssh "$host" "cat $w/serial-$s.log" > "${CK_LOG_DIR:-/tmp}/emutest-serial-$s.log" 2>/dev/null || true; done
ssh "$host" "rm -rf $w"
echo "== result: $pass passed, $fail failed"
[ "$fail" = 0 ]
