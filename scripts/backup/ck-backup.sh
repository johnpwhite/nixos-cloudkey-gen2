#!/usr/bin/env bash
# ck-backup.sh — READ-ONLY image backup of a Cloud Key Gen2 Plus eMMC over SSH.
#
# Usage: ck-backup.sh <ssh-target> <private-output-root> [--no-whole-disk]
#
# Reads (never writes) on the device:
#   * every partition /dev/mmcblk0pN, one raw image each (zstd on this side)
#   * the whole user area /dev/mmcblk0 (unless --no-whole-disk), which also
#     holds both GPT copies and any gaps between partitions
#   * the eMMC hardware boot areas /dev/mmcblk0boot0 and boot1, if present
# Never reads: /dev/mmcblk0rpmb (replay-protected area; any access is
# avoided on purpose). Never mounts, remounts, or writes anything.
#
# Verification: for each source the device computes its own SHA-256 in a
# separate read. This side hashes the bytes it received. A match proves the
# transfer AND that the source did not change between the two reads. A
# mismatch on a mounted read-write partition is expected on a live system:
# the manifest marks it "inconsistent-live"; take that image again from the
# recovery environment before relying on it.
#
# Output (PRIVATE — holds per-unit data, keys and identifiers):
#   <root>/<UTC timestamp>/images/*.img.zst
#   <root>/<UTC timestamp>/manifest.json   (see docs/backup-procedure.md)
#   <root>/<UTC timestamp>/SHA256SUMS      (of the compressed files)
set -euo pipefail

target=${1:?usage: ck-backup.sh <ssh-target> <private-output-root> [--no-whole-disk]}
root=${2:?usage: ck-backup.sh <ssh-target> <private-output-root> [--no-whole-disk]}
whole=1; [ "${3:-}" = "--no-whole-disk" ] && whole=0

case "$root" in
    /mnt/user/*) echo "refusing /mnt/user (FUSE); use the pool path" >&2; exit 2 ;;
    /*) ;;
    *) echo "output root must be an absolute path" >&2; exit 2 ;;
esac
command -v zstd >/dev/null || { echo "zstd missing" >&2; exit 2; }
command -v jq   >/dev/null || { echo "jq missing" >&2; exit 2; }

ts=$(date -u +%Y%m%dT%H%M%SZ)
out="$root/$ts"
mkdir -p "$out/images"
chmod 700 "$root" "$out"

ctl=$(mktemp -u /tmp/cloudkey-ssh.XXXXXX)
disk=${CK_DISK:-mmcblk0}
# CK_SSH_CMD is a test hook only (tests/backup/run-loop-test.sh sets it to
# "docker exec -i <container> sh -c"). Never set it in real use.
ssh_() {
    if [ -n "${CK_SSH_CMD:-}" ]; then $CK_SSH_CMD "$*"; return; fi
    ssh -o ControlMaster=auto -o ControlPath="$ctl" -o ControlPersist=600 \
        -o ConnectTimeout=10 -o ServerAliveInterval=15 "$target" "$@"
}
trap 'ssh -o ControlPath="$ctl" -O exit "$target" 2>/dev/null || true' EXIT

# --- identify the device: refuse anything that is not an APQ8053 Cloud Key ----
model=$( { ssh_ "${CK_MODEL_CMD:-cat /proc/device-tree/model} 2>/dev/null" || true; } | tr -d '\0')   # CK_MODEL_CMD: test hook only
boardid=$( { ssh_ 'od -An -tx1 /proc/device-tree/qcom,board-id 2>/dev/null' || true; } | tr -s ' \n' ' ' | sed 's/^ //; s/ $//')   # optional; absent on some kernels
echo "device model: ${model:-unknown}; qcom,board-id: ${boardid:-unknown}"
case "$model" in
    "") echo "device has no device-tree model string; refusing" >&2; exit 3 ;;
    *[Cc]loud*[Kk]ey*|*UCK*|*APQ*8053*|*MSM*8953*|*apq8053*|*msm8953*) ;;
    *) if [ "${CK_FORCE_MODEL:-}" != "$model" ]; then
           echo "model string does not look like a Cloud Key Gen2 Plus." >&2
           echo "If you are sure, re-run with CK_FORCE_MODEL='$model'." >&2
           exit 3
       fi ;;
esac

# --- list sources: name, device, bytes, mounted-rw flag --------------------
# One line each: "<label> <dev> <bytes> <mount-state>"
ssh_ "DISK=$disk sh -s" > "$out/sources.txt" <<'REMOTE'
set -u
mstate() {   # ro | rw | unmounted
    m=$(awk -v d="$1" '$1==d {print $4; exit}' /proc/mounts)
    case "$m" in "") echo unmounted ;; ro,*|ro) echo ro ;; *) echo rw ;; esac
}
for p in /sys/block/$DISK/${DISK}p*; do
    [ -d "$p" ] || continue
    n=${p##*/}
    label=$(sed -n 's/^PARTNAME=//p' "$p/uevent")
    sectors=$(cat "$p/size")
    echo "${label:-$n} /dev/$n $((sectors*512)) $(mstate /dev/$n)"
done
for b in ${DISK}boot0 ${DISK}boot1; do
    [ -b /dev/$b ] && echo "$b /dev/$b $(( $(cat /sys/block/$b/size) * 512 )) unmounted"
done
echo "whole-disk /dev/$DISK $(( $(cat /sys/block/$DISK/size) * 512 )) n/a"
REMOTE

if awk '$2 ~ /rpmb$/ {f=1} END{exit !f}' "$out/sources.txt"; then   # exact device, not labels like rpmbak
    echo "internal error: rpmb in source list" >&2; exit 4
fi
[ "$whole" = 1 ] || sed -i '/^whole-disk /d' "$out/sources.txt"

total=$(awk '{s+=$3} END{print s}' "$out/sources.txt")
avail=$(df -B1 --output=avail "$out" | tail -1)
echo "sources: $(wc -l < "$out/sources.txt"); raw bytes: $total; free here: $avail"
if [ "$avail" -lt "$total" ]; then
    echo "not enough free space for the worst case (no compression)" >&2; exit 5
fi

entries="$out/.entries.jsonl"; : > "$entries"
i=0
while read -r label dev bytes mstate; do
    i=$((i+1))
    safe=$(printf '%s' "$label" | tr -c 'A-Za-z0-9_.-' '_')
    img="images/$(printf '%02d' "$i")-$safe.img.zst"
    echo "[$i] $label ($dev, $bytes bytes, $mstate)"

    t0=$(date -u +%Y-%m-%dT%H:%M:%SZ)
    # read 1: device-side hash
    dev_sha=$(ssh_ "sha256sum $dev" </dev/null | cut -d' ' -f1)
    # read 2: stream once; hash and count the received bytes, and compress.
    # Named pipes + plain background jobs, so "wait" really waits for them.
    fifo_h="$out/.h.fifo"; fifo_c="$out/.c.fifo"
    rm -f "$fifo_h" "$fifo_c"; mkfifo "$fifo_h" "$fifo_c"
    sha256sum < "$fifo_h" | cut -d' ' -f1 > "$out/.sha" &
    wc -c < "$fifo_c" > "$out/.cnt" &
    ssh_ "dd if=$dev bs=4M 2>/dev/null" </dev/null \
        | tee "$fifo_h" "$fifo_c" | zstd -q -T0 -3 -o "$out/$img"
    wait
    local_sha=$(cat "$out/.sha"); got=$(tr -d ' ' < "$out/.cnt")
    rm -f "$fifo_h" "$fifo_c" "$out/.sha" "$out/.cnt"

    if [ "$got" != "$bytes" ]; then
        consistency="short-read"
    elif [ "$dev_sha" = "$local_sha" ]; then
        consistency="verified"
    elif [ "$mstate" = "rw" ] || [ "$label" = "whole-disk" ]; then
        consistency="inconsistent-live"
    else
        consistency="MISMATCH"
    fi
    echo "    -> $consistency"

    jq -nc --arg label "$label" --arg dev "$dev" --argjson bytes "$bytes" \
        --arg mstate "$mstate" --arg file "$img" --arg sha "$local_sha" \
        --arg devsha "$dev_sha" --arg cons "$consistency" --arg t "$t0" \
        '{label:$label, source:$dev, bytes:$bytes, mount_state:$mstate,
          file:$file, sha256_raw:$sha, sha256_device_read:$devsha,
          consistency:$cons, captured_utc:$t,
          capture_method:"ssh dd stream, zstd -3; separate device-side sha256sum",
          restore_tested:false, sensitive:true}' >> "$entries"
done < "$out/sources.txt"

jq -s --arg ts "$ts" --arg model "$model" --arg boardid "$boardid" \
    --arg host "$(hostname)" '{
      schema:"cloudkey-backup/1", created_utc:$ts, captured_on:$host,
      device_model:$model, qcom_board_id:$boardid,
      excluded:[{source:"/dev/mmcblk0rpmb", reason:"replay-protected memory block; never accessed"}],
      notes:"Live capture. Entries marked inconsistent-live must be re-captured offline before use as a restore source.",
      images:.}' "$entries" > "$out/manifest.json"
rm -f "$entries"
( cd "$out" && sha256sum images/* manifest.json sources.txt > SHA256SUMS )
chmod -R go-rwx "$out"

bad=$(jq '[.images[] | select(.consistency=="MISMATCH" or .consistency=="short-read")] | length' "$out/manifest.json")
echo "done: $out"
jq -r '.images[] | "\(.consistency)\t\(.label)"' "$out/manifest.json" | sort | uniq -c -w 12 | sed 's/^/  /' || true
[ "$bad" = 0 ] || { echo "ERROR: $bad image(s) failed verification" >&2; exit 6; }
