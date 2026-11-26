#!/bin/sh
# nixos-cloudkey-gen2 test initramfs: first-boot probe for the Cloud Key Gen2 Plus.
#
# Goal: prove kernel + userspace + network, and give SSH access (key only).
# Safety ("dead-man switch"): this image lives in the boot partition (p42).
# If the network is not up after NET_WAIT seconds, or nobody touches
# /run/cloudkey-keep within DEADMAN seconds, it copies Ubiquiti's recovery image
# (p43) over p42 and reboots, so the next boot is recovery mode again
# (telnet), with no button press. It writes nothing else.
NET_WAIT=150
DEADMAN=2700

export PATH=/bin:/sbin
mount -t proc proc /proc
mount -t sysfs sysfs /sys
mount -t devtmpfs devtmpfs /dev 2>/dev/null
mkdir -p /dev/pts /run /tmp /root/.ssh /etc/dropbear /var/log
mount -t devpts devpts /dev/pts
mount -t tmpfs tmpfs /run
mount -t pstore pstore /sys/fs/pstore 2>/dev/null

log() { echo "cloudkey: $*" > /dev/kmsg; echo "cloudkey: $*"; }
log "init start, kernel $(uname -r)"

# Test overrides from the kernel command line (QEMU tests only; the device
# boot image does not set them): cloudkey.disk= cloudkey.netwait= cloudkey.deadman=
DISK=mmcblk0
for a in $(cat /proc/cmdline); do
    case "$a" in
        cloudkey.disk=*)    DISK=${a#*=} ;;
        cloudkey.netwait=*) NET_WAIT=${a#*=} ;;
        cloudkey.deadman=*) DEADMAN=${a#*=} ;;
    esac
done
log "disk=$DISK netwait=$NET_WAIT deadman=$DEADMAN"

# Find a partition by its GPT name.
part() {
    for p in /sys/block/$DISK/$DISK*; do
        grep -qx "PARTNAME=$1" "$p/uevent" 2>/dev/null && { echo "/dev/${p##*/}"; return 0; }
    done
    return 1
}

# Put recovery into the boot partition, then reboot. Verifies the source
# first; refuses if anything looks wrong (then just reboots).
fallback_to_recovery() {
    log "dead-man: $1"
    dmesg > /run/dmesg-at-fallback.txt 2>/dev/null
    rec=$(part recovery); boot=$(part boot)
    if [ -n "$rec" ] && [ -n "$boot" ] && [ "$(head -c 8 "$rec")" = "ANDROID!" ] \
       && [ "$(cat /sys/class/block/${rec#/dev/}/size)" = "$(cat /sys/class/block/${boot#/dev/}/size)" ]; then
        log "copying $rec (recovery) over $boot (boot)"
        dd if="$rec" of="$boot" bs=1M conv=fsync 2>/dev/null && sync
        log "copy rc=$?; rebooting into recovery image"
    else
        log "recovery image not usable (rec=$rec boot=$boot); plain reboot"
    fi
    sync; sleep 2
    reboot -f
    echo b > /proc/sysrq-trigger   # last resort if reboot -f returns
}

# Wait for any wired interface (the AX88179 behind the USB3 hub).
i=0; ifc=""
while [ $i -lt "$NET_WAIT" ]; do
    for n in /sys/class/net/eth* /sys/class/net/enx*; do [ -e "$n" ] && ifc=${n##*/} && break 2; done
    sleep 1; i=$((i+1))
done
[ -n "$ifc" ] || fallback_to_recovery "no network interface after ${NET_WAIT}s"
log "interface $ifc after ${i}s"
ip link set lo up
ip link set "$ifc" up
udhcpc -i "$ifc" -s /etc/udhcpc.script -t 30 -T 3 -n -q || fallback_to_recovery "no DHCP lease"
log "address: $(ip -4 addr show "$ifc" | sed -n 's/.*inet \([0-9.\/]*\).*/\1/p')"

# SSH: key only, host key generated in RAM.
cp /etc/cloudkey_authorized_keys /root/.ssh/authorized_keys
chmod 700 /root /root/.ssh; chmod 600 /root/.ssh/authorized_keys
dropbear -R -s -g -p 22 -P /run/dropbear.pid
log "dropbear started"

# Dead-man timer: "touch /run/cloudkey-keep" over SSH to keep the system up.
(
    sleep "$DEADMAN"
    [ -e /run/cloudkey-keep ] || fallback_to_recovery "nobody confirmed within ${DEADMAN}s"
) &

log "ready"
# Keep PID 1 alive; reap children.
while true; do sleep 3600; done
