#!/bin/sh
# ck-probe.sh — READ-ONLY hardware and firmware probe for a Cloud Key Gen2 Plus.
#
# Runs ON the device, fed over SSH by run-discovery.sh:
#     ssh <ck> 'sh -s' < ck-probe.sh > probe.txt
#
# Safety contract:
#   * Writes NOTHING on the device. All output goes to stdout.
#   * Does not mount anything (no debugfs), load modules, open watchdog devices,
#     touch RPMB, or write to sysfs.
#   * Missing tools or paths are recorded as "MISSING", never an error.
# Output: sections that start with a line "@@@@ <name>" and end at the next one.
# The output holds device identifiers (serials, MACs). Treat it as PRIVATE.

PATH=/usr/sbin:/usr/bin:/sbin:/bin:$PATH
export PATH LC_ALL=C

have() { command -v "$1" >/dev/null 2>&1; }
TO=""
have timeout && TO="timeout 20"

sec() { printf '\n@@@@ %s\n' "$1"; }

# run <name> <command...> — run a command if its program exists
run() {
    name=$1; shift
    sec "$name"
    if have "$1"; then
        $TO "$@" 2>&1
        printf '@@ rc=%s\n' "$?"
    else
        printf 'MISSING: %s\n' "$1"
    fi
}

# rf <name> <file...> — read files if they exist
rf() {
    name=$1; shift
    sec "$name"
    for f in "$@"; do
        if [ -r "$f" ]; then
            printf -- '--- %s\n' "$f"
            $TO cat "$f" 2>&1
        else
            printf 'MISSING: %s\n' "$f"
        fi
    done
}

# sysdump <name> <dir-glob> — print every readable regular attribute file
# (one level deep) of each matching sysfs directory. Skips write-only files.
sysdump() {
    name=$1; shift
    sec "$name"
    for d in "$@"; do
        [ -d "$d" ] || { printf 'MISSING: %s\n' "$d"; continue; }
        printf -- '--- %s\n' "$d"
        for a in "$d"/*; do
            [ -f "$a" ] && [ -r "$a" ] || continue
            case "$a" in
                */uevent|*/name|*/type|*/temp|*/mode|*/policy|*/trip_point_*|*/status|*/capacity|*/health|*/technology|*/voltage_now|*/current_now|*/present|*/online|*/brightness|*/max_brightness|*/trigger|*/microvolts|*/state|*/num_users|*/scaling_*|*/cpuinfo_*|*/size|*/ro|*/removable|*/model|*/vendor|*/manfid|*/oemid|*/date|*/fwrev|*/hwrev|*/prv|*/rev|*/preferred_erase_size|*/erase_size|*/data_role|*/power_role|*/port_type|*/role|*/soc_id|*/family|*/machine|*/revision|*/serial_number|*/hw_platform|*/platform_version|*/platform_subtype|*/raw_id|*/raw_version|*/build_id|*/foundry_id|*/pmic_model|*/pmic_die_revision|*/function|*/mode_*|*/speed|*/version|*/maxchild|*/manufacturer|*/product|*/idVendor|*/idProduct|*/bcdDevice)
                    printf '%s=' "${a##*/}"; head -c 4096 "$a" 2>/dev/null | tr '\n' ' '; echo ;;
            esac
        done
    done
}

sec "probe-meta"
echo "probe_version=1"
date -u '+utc=%Y-%m-%dT%H:%M:%SZ' 2>/dev/null
id 2>&1

# --- identity and firmware ---------------------------------------------------
run  uname            uname -a
rf   os-release       /etc/os-release /etc/debian_version /etc/version /usr/lib/version
rf   ubnt-version     /usr/lib/version /etc/unifi-os/version /etc/board.info
rf   ubnt-system-info /proc/ubnthal/system.info /proc/ubnthal/board
run  ubnt-device-info ubnt-device-info summary
rf   cmdline          /proc/cmdline
rf   cpuinfo          /proc/cpuinfo
rf   meminfo          /proc/meminfo
rf   iomem            /proc/iomem
rf   interrupts       /proc/interrupts
rf   soc0             /sys/devices/soc0/machine /sys/devices/soc0/family /sys/devices/soc0/soc_id /sys/devices/soc0/revision /sys/devices/soc0/hw_platform /sys/devices/soc0/platform_version /sys/devices/soc0/platform_subtype /sys/devices/soc0/build_id /sys/devices/soc0/foundry_id /sys/devices/soc0/pmic_model /sys/devices/soc0/pmic_die_revision /sys/devices/soc0/raw_id /sys/devices/soc0/raw_version
rf   dt-model         /proc/device-tree/model /proc/device-tree/compatible /proc/device-tree/qcom,msm-id /proc/device-tree/qcom,board-id

# --- CPU exception level -----------------------------------------------------
sec  "exception-level"
dmesg 2>/dev/null | grep -iE 'started at el|psci|smccc|\bgic' | head -100

# --- kernel ------------------------------------------------------------------
run  lsmod            lsmod
rf   modules          /proc/modules
run  modinfo-list     sh -c 'for m in $(cut -d" " -f1 /proc/modules); do echo "== $m"; modinfo "$m" 2>&1 | grep -E "^(filename|description|author|license|version|srcversion|depends|vermagic|firmware|alias):" ; done'
run  kconfig          sh -c 'zcat /proc/config.gz'
run  lib-modules      find /lib/modules -type f
run  lib-firmware     sh -c 'find /lib/firmware /vendor/firmware /firmware /system/etc/firmware -type f 2>/dev/null | while read -r f; do ls -l "$f"; done'
run  dmesg            dmesg

# --- storage -----------------------------------------------------------------
rf   partitions       /proc/partitions
rf   mtd              /proc/mtd
run  lsblk            lsblk -o NAME,MAJ:MIN,SIZE,RO,TYPE,FSTYPE,LABEL,PARTLABEL,MOUNTPOINT
run  lsblk-json       lsblk -J -b -o NAME,SIZE,RO,TYPE,FSTYPE,PARTLABEL,PARTUUID,MOUNTPOINT
run  blkid            blkid
run  findmnt          findmnt
rf   mounts           /proc/mounts
run  df               df -h
run  by-partlabel     ls -l /dev/disk/by-partlabel/
run  by-uuid          ls -l /dev/disk/by-uuid/
run  by-name          sh -c 'ls -l /dev/block/platform/*/by-name/ /dev/block/bootdevice/by-name/ 2>&1'
run  sgdisk-mmc       sgdisk -p /dev/mmcblk0
run  fdisk-mmc        fdisk -l
sysdump mmc-card      /sys/class/mmc_host/mmc*/mmc*:*
sysdump block-mmc     /sys/block/mmcblk0 /sys/block/mmcblk0boot0 /sys/block/mmcblk0boot1 /sys/block/mmcblk1
rf   mmc-boot-ro      /sys/block/mmcblk0boot0/force_ro /sys/block/mmcblk0boot1/force_ro
run  smartctl-sda     smartctl -i -H -A /dev/sda
run  hdparm-sda       hdparm -I /dev/sda
sysdump sda           /sys/block/sda /sys/block/sda/device

# --- USB, network ------------------------------------------------------------
run  lsusb            lsusb
run  lsusb-t          lsusb -t
run  lsusb-v          lsusb -v
sysdump usb-devices   /sys/bus/usb/devices/*
sysdump typec         /sys/class/typec/* /sys/class/usb_role/* /sys/class/dual_role_usb/*
sec  udc
ls -l /sys/class/udc 2>&1
run  ip-addr          ip addr
run  ip-link          ip -d link
run  ip-route         ip route
run  ethtool-eth0     ethtool -i eth0
run  ethtool-eth0-s   ethtool eth0
sec  net-drivers
for n in /sys/class/net/*; do printf '%s -> %s\n' "${n##*/}" "$(readlink -f "$n/device/driver" 2>/dev/null)"; done

# --- power, thermal, regulators, LEDs, display, input ------------------------
sysdump thermal       /sys/class/thermal/thermal_zone* /sys/class/thermal/cooling_device*
sysdump power-supply  /sys/class/power_supply/*
sysdump regulators    /sys/class/regulator/*
sysdump cpufreq       /sys/devices/system/cpu/cpu*/cpufreq
rf   cpuidle          /sys/devices/system/cpu/cpuidle/current_driver
sysdump leds          /sys/class/leds/*
sysdump backlight     /sys/class/backlight/*
sysdump fb            /sys/class/graphics/fb*
sec  drm
ls -l /sys/class/drm 2>&1
rf   input            /proc/bus/input/devices
sec  watchdog
ls -l /dev/watchdog* /sys/class/watchdog 2>&1
sysdump watchdog-sys  /sys/class/watchdog/*
sec  gpio
ls -l /sys/class/gpio 2>&1
run  gpiodetect       gpiodetect
run  gpioinfo         gpioinfo
sysdump rtc           /sys/class/rtc/*
sec  hwrng
ls -l /dev/hwrng 2>&1; cat /sys/class/misc/hw_random/rng_current 2>&1
sec  spi-i2c
ls -l /sys/bus/i2c/devices /sys/bus/spi/devices 2>&1
for d in /sys/bus/i2c/devices/* /sys/bus/spi/devices/*; do printf '%s name=%s driver=%s\n' "$d" "$(cat "$d/name" 2>/dev/null)" "$(readlink "$d/driver" 2>/dev/null)"; done
sec  platform-drivers
for d in /sys/bus/platform/devices/*; do printf '%s -> %s\n' "${d##*/}" "$(readlink "$d/driver" 2>/dev/null | sed 's#.*/##')"; done

# --- userland ---------------------------------------------------------------
run  dpkg             dpkg -l
run  systemd-units    systemctl list-units --all --no-pager
run  ps               ps -ef
run  ubnt-files       sh -c 'ls -la / /data /persistent /srv /mnt 2>&1'
run  boot-files       sh -c 'ls -la /boot 2>&1'

sec  "probe-end"
echo ok
