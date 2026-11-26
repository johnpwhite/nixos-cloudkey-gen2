#!/usr/bin/env bash
# ck-backup-recovery.sh — READ-ONLY eMMC backup of a Cloud Key Gen2 Plus that
# is in Ubiquiti RECOVERY mode (telnet only, eMMC not mounted, so every image
# is consistent). Data flows straight from the device to the storage host.
#
# Usage: ck-backup-recovery.sh <ck-host> <store-ssh-host> <store-dir>
#   e.g. ck-backup-recovery.sh 192.0.2.30 backuphost \
#          /srv/backups/cloudkey/primary
#
# Flow (one telnet session on the device):
#   for each source: device runs  sha256sum <dev>   (read 1)
#                    then         dd <dev> | nc -l -p <port>  (read 2)
#   the store host connects to each port in turn, saves the raw image and
#   hashes the bytes it received. Match of read 1 and read 2 = verified.
# Sources: every partition up to 256 MiB, the 64 KiB SPI flash (mtdblock0),
# and the whole eMMC user area (holds both GPT copies and the large
# partitions rootfs/persist/overlay/appdata, which can be cut out by offset).
# Never touched: mmcblk0rpmb. Nothing is written on the device.
# Output on the store host: <store-dir>/<UTC ts>/{images/,manifest.json,SHA256SUMS}
set -euo pipefail

ck=${1:?usage: ck-backup-recovery.sh <ck-host> <store-ssh-host> <store-dir>}
store=${2:?store ssh host}
sdir=${3:?store dir}
here=$(cd "$(dirname "$0")" && pwd)
run_ck() { "$here/../lib/ck-telnet-run.sh" "$ck" "$1" "${2:-600}"; }

ts=$(date -u +%Y%m%dT%H%M%SZ)
work=$(mktemp -d "${TMPDIR:-/tmp}/cloudkey-bkp.XXXXXX")
trap 'rm -rf "$work"' EXIT
dest="$sdir/$ts"
base_port=18100
max_small_kib=262144

echo "[1/5] identify device and list sources"
cat > "$work/list.sh" <<'EOF'
echo "model=$(tr -d '\0' < /proc/device-tree/model)"
echo "kernel=$(uname -r)"
grep -q mmcblk0 /proc/mounts && echo "MOUNTED=yes" || echo "MOUNTED=no"
for p in /sys/block/mmcblk0/mmcblk0p*; do echo "src ${p##*/} $(sed -n 's/^PARTNAME=//p' $p/uevent) $(( $(cat $p/size) * 512 ))"; done
[ -b /dev/mtdblock0 ] && echo "src mtdblock0 spi-flash $(( $(cat /sys/block/mtdblock0/size) * 512 ))"
echo "src mmcblk0 whole-disk $(( $(cat /sys/block/mmcblk0/size) * 512 ))"
[ -b /dev/sda ] && echo "sda $(( $(cat /sys/block/sda/size) * 512 ))"
EOF
run_ck "$work/list.sh" 120 > "$work/list.out"
model=$(sed -n 's/^model=//p' "$work/list.out")
kernel=$(sed -n 's/^kernel=//p' "$work/list.out")
echo "    model: $model; kernel: $kernel"
case "$model" in *CloudKey*|*[Cc]loud[Kk]ey*) ;; *) echo "not a Cloud Key: '$model'" >&2; exit 3 ;; esac
grep -q '^MOUNTED=no' "$work/list.out" || { echo "eMMC is mounted: not in recovery mode?" >&2; exit 3; }

# choose sources: small partitions, spi flash, whole disk; sort partitions by number
grep '^src ' "$work/list.out" | awk -v max=$((max_small_kib*1024)) '
    $3=="whole-disk" || $3=="spi-flash" || $4<=max {print $2, $3, $4}' \
  | sort -V > "$work/sources"
awk '$1 ~ /rpmb$/ {f=1} END{exit !f}' "$work/sources" && { echo "internal error: rpmb device selected" >&2; exit 4; }
n=$(wc -l < "$work/sources")
sda_bytes=$(sed -n 's/^sda //p' "$work/list.out")
total=$(awk '{s+=$3} END{print s}' "$work/sources")
echo "    $n sources, $total bytes; SATA disk present: ${sda_bytes:-no} (not imaged)"

echo "[2/5] prepare $store:$dest"
ssh "$store" "umask 077; mkdir -p '$dest/images' && df -B1 --output=avail '$dest' | tail -1" > "$work/avail"
[ "$(cat "$work/avail")" -gt "$total" ] || { echo "not enough space on $store" >&2; exit 5; }

echo "[3/5] start device side (hash, then serve each source once)"
{
  i=0
  while read -r dev label bytes; do
    port=$((base_port+i))
    echo "echo \"devsha $dev \$(sha256sum /dev/$dev | cut -d' ' -f1)\""
    echo "dd if=/dev/$dev bs=1M 2>/dev/null | nc -l -p $port; echo \"sent $dev rc=\$?\""
    i=$((i+1))
  done < "$work/sources"
} > "$work/serve.sh"
run_ck "$work/serve.sh" 14400 > "$work/serve.out" 2>&1 &
dev_pid=$!

echo "[4/5] store side pulls each source"
{
  echo "set -u; cd '$dest/images'"
  i=0
  while read -r dev label bytes; do
    port=$((base_port+i)); f=$(printf '%02d-%s-%s.img' "$i" "$dev" "$label")
    cat <<EOF
t=0; until nc -d -w 30 $ck $port > '$f' 2>/dev/null && [ -s '$f' ]; do t=\$((t+1)); [ \$t -gt 900 ] && break; sleep 2; done
echo "got $dev $label $bytes $f \$(stat -c %s '$f') \$(sha256sum '$f' | cut -d' ' -f1) \$(date -u +%Y-%m-%dT%H:%M:%SZ)"
EOF
    i=$((i+1))
  done < "$work/sources"
} > "$work/pull.sh"
ssh -o ServerAliveInterval=30 "$store" 'bash -s' < "$work/pull.sh" | tee "$work/pull.out" \
  | awk '{printf "    %-12s %-12s %s\n", $2, $3, ($4==$6 ? "size ok" : "SIZE MISMATCH")}'
wait "$dev_pid" || echo "WARN: device session ended with an error" >&2

echo "[5/5] verify and write manifest"
: > "$work/entries"
while read -r _ dev label bytes file got sha when; do
  devsha=$(awk -v d="$dev" '$1=="devsha" && $2==d {print $3}' "$work/serve.out")
  if [ "$got" != "$bytes" ]; then cons=short-read
  elif [ "$devsha" = "$sha" ]; then cons=verified
  else cons=MISMATCH; fi
  jq -nc --arg label "$label" --arg dev "/dev/$dev" --argjson bytes "$bytes" \
     --arg file "images/$file" --arg sha "$sha" --arg devsha "$devsha" --arg cons "$cons" --arg t "$when" \
     '{label:$label, source:$dev, bytes:$bytes, mount_state:"unmounted (recovery mode)", file:$file,
       sha256_raw:$sha, sha256_device_read:$devsha, consistency:$cons, captured_utc:$t,
       capture_method:"recovery-mode telnet; device dd | nc -l; store host nc pull; separate device sha256sum",
       restore_tested:false, sensitive:true}' >> "$work/entries"
done < <(grep '^got ' "$work/pull.out")

jq -s --arg ts "$ts" --arg model "$model" --arg kernel "$kernel" --arg sda "${sda_bytes:-absent}" '{
  schema:"cloudkey-backup/1", created_utc:$ts, captured_on:"recovery mode, pulled by store host",
  device_model:$model, device_kernel:$kernel,
  excluded:[{source:"/dev/mmcblk0rpmb", reason:"replay-protected memory block; never accessed"},
            {source:"/dev/sda", reason:("SATA disk, \($sda) bytes; user data disk, not firmware; not imaged")}],
  large_partitions_note:"Partitions over 256 MiB (rootfs, persist, overlay, appdata) are inside the whole-disk image; cut them out with the GPT offsets.",
  images:.}' "$work/entries" > "$work/manifest.json"

ssh "$store" "cat > '$dest/manifest.json'" < "$work/manifest.json"
ssh "$store" "cd '$dest' && sha256sum images/* manifest.json > SHA256SUMS && chmod -R go-rwx ."
cp "$work/serve.out" "$work/pull.out" "${CK_LOG_DIR:-$work}/" 2>/dev/null || true

bad=$(jq '[.images[]|select(.consistency!="verified")]|length' "$work/manifest.json")
echo "done: $store:$dest  ($(jq '.images|length' "$work/manifest.json") images, $bad not verified)"
[ "$bad" = 0 ]
