#!/bin/sh
# boot-confirm.sh — boot-level rollback for the Cloud Key Gen2 Plus.
# Runs once per boot (cloudkey-boot-confirm.service; never restarted by a
# "switch"). install-bootimg.sh writes the new system's path to
# $state/pending. If THAT system is the one now booted, wait for health:
#   - sshd is active, and
#   - the default gateway answers a ping.
# Healthy within TIMEOUT -> the boot is confirmed (marker removed).
# Not healthy -> the previous boot image goes back into the boot partition
# and the unit reboots. Without a previous image, the stock recovery image
# is used, so the unit lands in Ubiquiti recovery mode (telnet).
# If the pending system is NOT the booted one (switch without reboot yet),
# do nothing: it is confirmed after the reboot that runs it.
# "touch /run/cloudkey-hold" stops a rollback while someone investigates.
#
# Test overrides (tests/unit/boot-confirm-test.sh): CK_STATE,
# CK_BOOTED, CK_BOOTDEV, CK_RECOVERYDEV, CK_REBOOT,
# CK_CONFIRM_TIMEOUT, CK_POLL, CK_HOLD.
set -u
state=${CK_STATE:-/boot/cloudkey}
booted=${CK_BOOTED:-/run/booted-system}
TIMEOUT=${CK_CONFIRM_TIMEOUT:-1200}
POLL=${CK_POLL:-15}
hold=${CK_HOLD:-/run/cloudkey-hold}
# Test only (issue #9): this file makes every health check fail, so the
# rollback branch can be exercised on hardware while sshd stays up.
force_unhealthy=${CK_FORCE_UNHEALTHY:-/etc/cloudkey/force-unhealthy}
log() { echo "cloudkey-boot-confirm: $*"; }

# Every boot: keep the system that the rollback image starts (issue #8).
# CK_PIN_PREVIOUS is an executable store script: the unit PATH has no sh (#9).
if [ -n "${CK_PIN_PREVIOUS:-}" ]; then
    "$CK_PIN_PREVIOUS" "$state/previous.img" ||
        log "WARNING: could not pin the rollback system ($state/previous.img)"
fi

[ -e "$state/pending" ] || { log "boot not pending; nothing to do"; exit 0; }
pending=$(cat "$state/pending")
now=$(readlink -f "$booted" 2>/dev/null || echo none)
if [ "$(readlink -f "$pending" 2>/dev/null || echo "$pending")" != "$now" ]; then
    log "pending image is for $pending, but $now is booted; it is confirmed after its own boot"
    exit 0
fi
log "pending boot of $pending; waiting up to ${TIMEOUT}s for health"

part() {
    for p in /sys/block/mmcblk0/mmcblk0p*; do
        grep -qx "PARTNAME=$1" "$p/uevent" 2>/dev/null && { echo "/dev/${p##*/}"; return 0; }
    done
    return 1
}

t=0
while [ "$t" -lt "$TIMEOUT" ]; do
    gw=$(ip -4 route show default | awk '{print $3; exit}')
    if [ ! -e "$force_unhealthy" ] && systemctl is-active -q sshd.service && [ -n "$gw" ] && ping -c1 -W2 "$gw" >/dev/null 2>&1; then
        rm -f "$state/pending"; sync
        log "healthy after ${t}s (sshd active, gateway $gw answers): boot CONFIRMED"
        exit 0
    fi
    sleep "$POLL"; t=$((t+POLL))
done

if [ -e "$hold" ]; then
    log "not healthy, but $hold exists: no rollback"; exit 1
fi

bootdev=${CK_BOOTDEV:-$(part boot)} || { log "no boot partition?"; exit 1; }
src="$state/previous.img"
if [ ! -s "$src" ] || [ "$(head -c 8 "$src")" != "ANDROID!" ]; then
    src=${CK_RECOVERYDEV:-$(part recovery)}; log "no usable previous image; falling back to recovery ($src)"
fi
log "ROLLBACK: writing $src to $bootdev and rebooting"
dd if="$src" of="$bootdev" bs=1M conv=fsync,notrunc 2>/dev/null; sync
rm -f "$state/pending"; sync
${CK_REBOOT:-systemctl reboot --force}
