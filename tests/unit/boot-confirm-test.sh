#!/usr/bin/env bash
# Unit test for hardware/ubiquiti-uck-g2-plus/boot/boot-confirm.sh with fake
# systemctl / ip / ping. No device, no root. Run: tests/unit/boot-confirm-test.sh
set -u
repo=$(cd "$(dirname "$0")/../.." && pwd)
script="$repo/hardware/ubiquiti-uck-g2-plus/boot/boot-confirm.sh"
t=$(mktemp -d); trap 'rm -rf "$t"' EXIT
pass=0; fail=0
ok()  { echo "PASS: $*"; pass=$((pass+1)); }
bad() { echo "FAIL: $*"; fail=$((fail+1)); }

mkdir -p "$t/bin" "$t/sysA" "$t/sysB"
# fakes: health is controlled by files in $t
cat > "$t/bin/systemctl" <<EOF
#!/bin/sh
[ "\$1" = is-active ] && { [ -e "$t/sshd-up" ]; exit \$?; }
exit 0
EOF
cat > "$t/bin/ip" <<EOF
#!/bin/sh
[ -e "$t/gw" ] && echo "default via 192.0.2.1 dev eth0"
exit 0
EOF
cat > "$t/bin/ping" <<EOF
#!/bin/sh
[ -e "$t/gw" ]
EOF
chmod +x "$t/bin/"*

run() {  # run <booted-system> ; extra env from caller
    PATH="$t/bin:$PATH" CK_STATE="$t/state" CK_BOOTED="$1" CK_BOOTDEV="$t/bootdev" \
    CK_RECOVERYDEV="$t/recovery" CK_REBOOT="touch $t/rebooted" CK_HOLD="$t/hold" \
    CK_FORCE_UNHEALTHY="$t/force" CK_CONFIRM_TIMEOUT=3 CK_POLL=1 sh "$script"
}
reset() {
    rm -rf "$t/state" "$t/rebooted" "$t/sshd-up" "$t/gw" "$t/hold" "$t/force"; mkdir -p "$t/state"
    printf 'CURRENTIMAGE' > "$t/bootdev"
    { printf 'ANDROID!'; printf 'PREVIOUS'; } > "$t/state/previous.img"
    { printf 'ANDROID!'; printf 'RECOVERY'; } > "$t/recovery"
}

# 1. Regression (2026-11-27): a "switch" activates system B while A is booted.
#    The service must NOT confirm B before B has booted.
reset; echo "$t/sysB" > "$t/state/pending"; touch "$t/sshd-up" "$t/gw"
out=$(run "$t/sysA")
[ -e "$t/state/pending" ] && ok "switch without reboot: pending kept" || bad "pending removed before boot: $out"
[ ! -e "$t/rebooted" ] && ok "switch without reboot: no rollback" || bad "rolled back on switch"

# 2. Booted pending system, healthy -> confirmed
reset; echo "$t/sysB" > "$t/state/pending"; touch "$t/sshd-up" "$t/gw"
out=$(run "$t/sysB")
[ ! -e "$t/state/pending" ] && echo "$out" | grep -q CONFIRMED && ok "healthy boot confirmed" || bad "healthy boot not confirmed: $out"

# 3. Booted pending system, unhealthy -> previous image restored, reboot
reset; echo "$t/sysB" > "$t/state/pending"
out=$(run "$t/sysB")
[ "$(cat "$t/bootdev")" = "ANDROID!PREVIOUS" ] && ok "unhealthy: previous image restored" || bad "boot dev: $(cat "$t/bootdev")"
[ -e "$t/rebooted" ] && ok "unhealthy: reboot requested" || bad "no reboot"

# 4. Unhealthy and no previous image -> recovery image
reset; echo "$t/sysB" > "$t/state/pending"; rm -f "$t/state/previous.img"
out=$(run "$t/sysB")
[ "$(cat "$t/bootdev")" = "ANDROID!RECOVERY" ] && ok "no previous: recovery image used" || bad "boot dev: $(cat "$t/bootdev")"

# 5. Hold file stops the rollback
reset; echo "$t/sysB" > "$t/state/pending"; touch "$t/hold"
out=$(run "$t/sysB")
[ "$(cat "$t/bootdev")" = "CURRENTIMAGE" ] && [ ! -e "$t/rebooted" ] && ok "hold: no rollback" || bad "hold ignored"

# 6. Nothing pending -> nothing happens
reset
out=$(run "$t/sysA")
echo "$out" | grep -q "not pending" && [ "$(cat "$t/bootdev")" = "CURRENTIMAGE" ] && ok "not pending: no action" || bad "not pending: $out"

# 7. Test-only force-unhealthy switch: a healthy host still rolls back (issue #9)
reset; echo "$t/sysB" > "$t/state/pending"; touch "$t/sshd-up" "$t/gw" "$t/force"
out=$(run "$t/sysB")
[ "$(cat "$t/bootdev")" = "ANDROID!PREVIOUS" ] && [ -e "$t/rebooted" ] && ok "force-unhealthy: rollback even though healthy" || bad "force-unhealthy ignored: $out"

echo "== result: $pass passed, $fail failed"
[ "$fail" = 0 ]
