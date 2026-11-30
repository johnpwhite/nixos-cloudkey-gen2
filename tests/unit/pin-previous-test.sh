#!/usr/bin/env bash
# Unit test for hardware/ubiquiti-uck-g2-plus/boot/pin-previous.sh (issue #8).
# No device, no root. Run: tests/unit/pin-previous-test.sh
set -u
repo=$(cd "$(dirname "$0")/../.." && pwd)
script="$repo/hardware/ubiquiti-uck-g2-plus/boot/pin-previous.sh"
t=$(mktemp -d); trap 'rm -rf "$t"' EXIT
pass=0; fail=0
ok()  { echo "PASS: $*"; pass=$((pass+1)); }
bad() { echo "FAIL: $*"; fail=$((fail+1)); }

# image <file> <cmdline>: a fake boot image v0 header (magic, sizes, cmdline at 64).
image() {
    { printf 'ANDROID!'; head -c 56 /dev/zero; printf '%s' "$2"; head -c 8192 /dev/zero; } > "$1"
}
mkdir -p "$t/store/aaa-system-a" "$t/store/bbb-system-b"
link="$t/gcroots/cloudkey-previous-system"

image "$t/a.img" "console=ttyMSM0 init=$t/store/aaa-system-a/init loglevel=4"
sh "$script" "$t/a.img" "$link" >/dev/null
[ "$(readlink "$link")" = "$t/store/aaa-system-a" ] && ok "pins the system named by init=" || bad "link is $(readlink "$link")"

image "$t/b.img" "init=$t/store/bbb-system-b/init"
sh "$script" "$t/b.img" "$link" >/dev/null
[ "$(readlink "$link")" = "$t/store/bbb-system-b" ] && ok "a new previous image moves the pin" || bad "link not moved: $(readlink "$link")"

image "$t/gone.img" "init=$t/store/ccc-gone/init"
out=$(sh "$script" "$t/gone.img" "$link" 2>&1); rc=$?
[ $rc = 0 ] && echo "$out" | grep -q "WARNING: .*ccc-gone is missing" && [ "$(readlink "$link")" = "$t/store/bbb-system-b" ] \
    && ok "missing system: warning, exit 0, old pin kept" || bad "missing system: rc=$rc out=$out"

printf 'ANDROID!PREVIOUS' > "$t/noinit.img"
sh "$script" "$t/noinit.img" "$link" >/dev/null; rc=$?
[ $rc = 0 ] && [ "$(readlink "$link")" = "$t/store/bbb-system-b" ] && ok "no init=: nothing changes" || bad "no init=: rc=$rc"

sh "$script" "$t/none.img" "$link" >/dev/null; rc=$?
[ $rc = 0 ] && ok "no image: exit 0" || bad "no image: rc=$rc"

echo "== result: $pass passed, $fail failed"
[ "$fail" = 0 ]
