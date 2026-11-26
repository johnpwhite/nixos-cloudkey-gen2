#!/usr/bin/env bash
# run-loop-test.sh — integration test for scripts/backup/ck-backup.sh and
# verify-backup.sh without a Cloud Key.
#
# It builds a 96 MiB fake eMMC with a GPT (aboot, boot, system, userdata),
# attaches it as a loop device inside a short-lived privileged container, and
# runs the real backup script against it through the CK_SSH_CMD test hook.
# Then it checks the manifest and runs verify-backup.sh (positive test), and
# corrupts one stored image to prove verification fails (negative test).
#
# Touches nothing outside its own temp folder and its own container.
# Needs: docker, jq, zstd, bash >= 4.4.
set -euo pipefail

repo=$(cd "$(dirname "$0")/../.." && pwd)
work=$(mktemp -d "${TMPDIR:-/tmp}/cloudkey-looptest.XXXXXX")
ctr="cloudkey-looptest-$$"
loop=""

cleanup() {
    if [ -n "$loop" ]; then docker exec "$ctr" losetup -d "/dev/$loop" 2>/dev/null || true; fi
    docker rm -f "$ctr" >/dev/null 2>&1 || true
    rm -rf "$work"
}
trap cleanup EXIT

pass=0; failn=0
ok()   { echo "PASS: $*"; pass=$((pass+1)); }
bad()  { echo "FAIL: $*"; failn=$((failn+1)); }

echo "== start fixture container"
docker run -d --rm --privileged --name "$ctr" \
    --label cloudkey.temp=1 --label cloudkey.purpose=loop-test \
    alpine:3.20 sleep 900 >/dev/null
docker exec "$ctr" apk add --no-cache sgdisk util-linux coreutils >/dev/null

echo "== build fake eMMC"
loop=$(docker exec -i "$ctr" sh -eu <<'FIX'
img=/tmp/emmc.img
truncate -s 96M $img
sgdisk -o \
  -n 1:2048:+1M   -c 1:aboot \
  -n 2:0:+8M      -c 2:boot \
  -n 3:0:+16M     -c 3:system \
  -n 4:0:+1M      -c 4:rpmbak \
  -n 5:0:0        -c 5:userdata $img >/dev/null
dev=$(losetup -P -f --show $img)
name=${dev##*/}
# create partition nodes (no udev in the container)
for p in /sys/block/$name/${name}p*; do
  n=${p##*/}; [ -b /dev/$n ] || mknod /dev/$n b $(cut -d: -f1 $p/dev) $(cut -d: -f2 $p/dev)
done
# content with known magic numbers
printf '\177ELF' | dd of=/dev/${name}p1 conv=notrunc 2>/dev/null
printf 'ANDROID!' | dd of=/dev/${name}p2 conv=notrunc 2>/dev/null
printf 'hsqs' | dd of=/dev/${name}p3 conv=notrunc 2>/dev/null
printf '\177ELF' | dd of=/dev/${name}p4 conv=notrunc 2>/dev/null
head -c 4M /dev/urandom | dd of=/dev/${name}p5 conv=notrunc 2>/dev/null
sync
echo $name
FIX
)
echo "   loop device: $loop"

echo "== run ck-backup.sh"
out="$work/out"
CK_SSH_CMD="docker exec -i $ctr sh -c" CK_DISK="$loop" \
CK_MODEL_CMD="echo 'Test UCK loop fixture'" \
    "$repo/scripts/backup/ck-backup.sh" test-fixture "$out" > "$work/backup.log" 2>&1 \
    && ok "backup script exit 0" || { bad "backup script failed"; cat "$work/backup.log"; exit 1; }
set_dir=$(ls -d "$out"/*/ | head -1)

m="$set_dir/manifest.json"
[ "$(jq ".images|length" "$m")" = 6 ] && ok "6 images (5 partitions incl. rpmbak + whole disk)" || bad "image count $(jq '.images|length' "$m")"
[ "$(jq "[.images[]|select(.consistency==\"verified\")]|length" "$m")" = 6 ] && ok "all images verified by two reads" || bad "consistency: $(jq -c '[.images[].consistency]' "$m")"
jq -e '.excluded[0].source=="/dev/mmcblk0rpmb"' "$m" >/dev/null && ok "rpmb recorded as excluded" || bad "rpmb exclusion missing"
jq -e '[.images[]|.label]==["aboot","boot","system","rpmbak","userdata","whole-disk"]' "$m" >/dev/null && ok "labels come from GPT names" || bad "labels $(jq -c '[.images[].label]' "$m")"

# independent cross-check: whole-disk hash equals the fixture file hash
fix_sha=$(docker exec "$ctr" sha256sum /tmp/emmc.img | cut -d' ' -f1)
[ "$(jq -r '.images[]|select(.label=="whole-disk").sha256_raw' "$m")" = "$fix_sha" ] && ok "whole-disk hash equals fixture" || bad "whole-disk hash differs"

echo "== verify-backup.sh (positive)"
if "$repo/scripts/backup/verify-backup.sh" "$set_dir" > "$work/verify.log" 2>&1; then ok "verify PASS on intact set"; else bad "verify failed on intact set"; cat "$work/verify.log"; fi
grep -q 'aboot .*ok .*elf' "$work/verify.log" && grep -q 'boot .*ok .*android-bootimg' "$work/verify.log" \
  && grep -q 'whole-disk .*ok .*gpt-ok' "$work/verify.log" && ok "content checks recognise ELF, boot image, GPT" || { bad "content checks"; cat "$work/verify.log"; }

echo "== verify-backup.sh (negative: corrupt the boot image)"
f="$set_dir/$(jq -r '.images[]|select(.label=="boot").file' "$m")"
printf 'X' | zstd -q -c > "$f"
if "$repo/scripts/backup/verify-backup.sh" "$set_dir" > "$work/verify-neg.log" 2>&1; then bad "verify passed on a corrupt set"; else ok "verify FAILS on a corrupt set"; fi

echo "== refuse unsafe input"
if CK_SSH_CMD="docker exec -i $ctr sh -c" CK_DISK="$loop" CK_MODEL_CMD="true" \
    "$repo/scripts/backup/ck-backup.sh" t "$work/out2" >/dev/null 2>&1; then bad "accepted an empty model"; else ok "refuses an empty model string"; fi
if "$repo/scripts/backup/ck-backup.sh" t /mnt/user/x >/dev/null 2>&1; then bad "accepted /mnt/user"; else ok "refuses /mnt/user output"; fi

echo "== result: $pass passed, $failn failed"
[ "$failn" = 0 ]
