#!/usr/bin/env bash
# run-discovery.sh — READ-ONLY discovery of a Cloud Key Gen2 Plus over SSH.
#
# Usage: run-discovery.sh <ssh-target> [private-output-root]
#   <ssh-target>          e.g. root@192.0.2.50 or an ssh_config alias
#   [private-output-root] default: $CK_PRIVATE/discovery (must be set)
#
# What it does (nothing is written on the device):
#   1. Streams ck-probe.sh to the device and saves the text output.
#   2. Copies the binary device tree (/sys/firmware/fdt), the device-tree
#      directory (as a tar stream) and /proc/config.gz, if present.
#   3. Splits the probe output into one file per section.
#   4. Decompiles the device tree with dtc in a throw-away container.
#   5. Writes SHA256SUMS for everything it saved.
# The output holds serials and MAC addresses: it is PRIVATE. Use
# redact-report.sh to make a shareable copy.
set -euo pipefail

target=${1:?usage: run-discovery.sh <ssh-target> [private-output-root]}
root=${2:-${CK_PRIVATE:?set CK_PRIVATE or pass an output root}/discovery}
here=$(cd "$(dirname "$0")" && pwd)

case "$root" in
    /mnt/user/*) echo "refusing /mnt/user (FUSE); use the pool path" >&2; exit 2 ;;
esac

ts=$(date -u +%Y%m%dT%H%M%SZ)
out="$root/$ts"
mkdir -p "$out/sections"
chmod 700 "$root" "$out"

ctl=$(mktemp -u /tmp/cloudkey-ssh.XXXXXX)   # short path: unix sockets max 108 bytes
ssh_() { ssh -o ControlMaster=auto -o ControlPath="$ctl" -o ControlPersist=120 \
             -o ConnectTimeout=10 "$target" "$@"; }
trap 'ssh -o ControlPath="$ctl" -O exit "$target" 2>/dev/null || true' EXIT

echo "[1/5] probe -> $out/probe.txt"
ssh_ 'sh -s' < "$here/ck-probe.sh" > "$out/probe.txt"
grep -q '^@@@@ probe-end' "$out/probe.txt" || echo "WARN: probe did not reach its end marker" >&2

echo "[2/5] binary artefacts"
ssh_ 'cat /sys/firmware/fdt'                    > "$out/fdt.dtb"          2>/dev/null || rm -f "$out/fdt.dtb"
ssh_ 'tar -C /sys/firmware/devicetree -cf - base' > "$out/devicetree-base.tar" 2>/dev/null || rm -f "$out/devicetree-base.tar"
ssh_ 'cat /proc/config.gz'                      > "$out/config.gz"        2>/dev/null || rm -f "$out/config.gz"
for f in "$out"/fdt.dtb "$out"/devicetree-base.tar "$out"/config.gz; do
    [ -s "$f" ] || rm -f "$f"
done

echo "[3/5] split sections"
awk -v d="$out/sections" '
    /^@@@@ /{ name=$2; gsub(/[^A-Za-z0-9_.-]/,"_",name); f=d "/" name ".txt"; next }
    f { print > f }' "$out/probe.txt"

echo "[4/5] decompile device tree"
if [ -s "$out/fdt.dtb" ] || [ -s "$out/devicetree-base.tar" ]; then
    docker run --rm -v "$out:/w" -w /w alpine:3.20 sh -c '
        apk add --no-cache dtc >/dev/null &&
        { [ -s fdt.dtb ] && dtc -q -I dtb -O dts -o fdt.dts fdt.dtb || true; } &&
        { [ -s devicetree-base.tar ] && mkdir -p /tmp/dt && tar -C /tmp/dt -xf devicetree-base.tar &&
          dtc -q -I fs -O dts -o devicetree-fs.dts /tmp/dt/base || true; }' \
        || echo "WARN: dtc step failed" >&2
fi

echo "[5/5] checksums"
( cd "$out" && find . -type f ! -name SHA256SUMS ! -name '.ssh-ctl' -print0 | sort -z | xargs -0 sha256sum > SHA256SUMS )
chmod -R go-rwx "$out"
echo "done: $out"
