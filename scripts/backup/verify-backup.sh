#!/usr/bin/env bash
# verify-backup.sh — OFFLINE check of a backup set made by ck-backup.sh.
# Never touches a device. Read-only on the backup set.
#
# Usage: verify-backup.sh <backup-set-dir>
#
# Checks:
#   1. SHA256SUMS of the compressed files and the manifest.
#   2. Each image decompresses, has the recorded size and the recorded
#      raw SHA-256 (independent re-hash; proves the stored copy is intact).
#   3. Content sanity where the format is known:
#        whole-disk  -> protective MBR + "EFI PART" GPT header at LBA 1
#        boot/recovery -> Android boot image magic "ANDROID!"
#        aboot/abootbak/sbl1/tz/rpm/devcfg -> ELF magic
#        squashfs partitions -> "hsqs" magic
#   4. Reports images whose consistency is not "verified".
# Exit 0 only if every image passes 1-3. Consistency warnings do not fail
# the run but are listed (they need an offline re-capture).
set -uo pipefail

set_dir=${1:?usage: verify-backup.sh <backup-set-dir>}
cd "$set_dir" || exit 2
[ -f manifest.json ] || { echo "no manifest.json" >&2; exit 2; }

fail=0
echo "[1] SHA256SUMS"
if sha256sum --quiet -c SHA256SUMS; then echo "    ok"; else echo "    FAIL"; fail=1; fi

rd() { case "$1" in *.zst) zstd -q -dc "$1" ;; *) cat "$1" ;; esac; }   # raw or zstd image

magic_at() {  # magic_at <img.zst> <offset> <len>  -> hex string
    rd "$1" 2>/dev/null | head -c $(( $2 + $3 )) | od -An -tx1 -j "$2" -N "$3" | tr -d ' \n'
}

echo "[2/3] images"
n=$(jq '.images | length' manifest.json)
for i in $(seq 0 $((n-1))); do
    label=$(jq -r ".images[$i].label" manifest.json)
    file=$(jq -r ".images[$i].file" manifest.json)
    want_sha=$(jq -r ".images[$i].sha256_raw" manifest.json)
    want_bytes=$(jq -r ".images[$i].bytes" manifest.json)
    cons=$(jq -r ".images[$i].consistency" manifest.json)

    tmpd=$(mktemp -d); mkfifo "$tmpd/f"
    sha256sum < "$tmpd/f" | cut -d' ' -f1 > "$tmpd/sha" &
    got_bytes=$(rd "$file" | tee "$tmpd/f" | wc -c)
    wait
    got_sha=$(cat "$tmpd/sha"); rm -rf "$tmpd"
    status=ok
    [ "$got_sha" = "$want_sha" ] || status="sha-mismatch"
    [ "$got_bytes" = "$want_bytes" ] || status="size-mismatch($got_bytes!=$want_bytes)"

    content=""
    case "$label" in
        whole-disk)
            [ "$(magic_at "$file" 510 2)" = "55aa" ] && [ "$(magic_at "$file" 512 8)" = "4546492050415254" ] \
                && content="gpt-ok" || { content="gpt-missing"; status=bad-content; } ;;
        boot|recovery)
            [ "$(magic_at "$file" 0 8)" = "414e44524f494421" ] && content="android-bootimg" \
                || { content="not-bootimg"; status=bad-content; } ;;
        aboot|abootbak|sbl1|sbl1bak|tz|tzbak|rpm|rpmbak|devcfg|devcfgbak)
            [ "$(magic_at "$file" 0 4)" = "7f454c46" ] && content="elf" \
                || { content="not-elf"; status=bad-content; } ;;
        system|rootfs)
            [ "$(magic_at "$file" 0 4)" = "68737173" ] && content="squashfs" || content="(not squashfs)" ;;
    esac

    flag=""; [ "$cons" = "verified" ] || flag="  [consistency: $cons]"
    printf '    %-14s %-6s %s%s\n' "$label" "$status" "$content" "$flag"
    [ "$status" = ok ] || fail=1
done

echo "[4] needs offline re-capture:"
jq -r '.images[] | select(.consistency!="verified") | "    \(.label) (\(.consistency))"' manifest.json
[ "$fail" = 0 ] && echo "RESULT: PASS" || echo "RESULT: FAIL"
exit "$fail"
