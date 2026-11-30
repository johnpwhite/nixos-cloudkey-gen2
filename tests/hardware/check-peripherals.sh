#!/bin/sh
# On-device check of the hardware roadmap items. Read-only except where a
# step says so. Run as root on the Cloud Key:
#   sh check-peripherals.sh            # report only
#   sh check-peripherals.sh --load     # also modprobe the cpufreq drivers
# Prints one PASS / FAIL / INFO line per check; exit code = number of FAILs.
fails=0
pass() { echo "PASS $*"; }
fail() { echo "FAIL $*"; fails=$((fails + 1)); }
info() { echo "INFO $*"; }

# 1. CPU frequency scaling
if [ "${1:-}" = "--load" ]; then
	for m in cpr4pd apcs-msm8953 qcom-cpufreq-nvmem; do
		modprobe "$m" && info "loaded $m" || fail "modprobe $m"
	done
	sleep 3
fi
if [ -r /sys/devices/system/cpu/cpu0/cpufreq/scaling_available_frequencies ]; then
	pass "cpufreq: cpu0 $(cat /sys/devices/system/cpu/cpu0/cpufreq/scaling_cur_freq) kHz," \
		"available: $(cat /sys/devices/system/cpu/cpu0/cpufreq/scaling_available_frequencies)"
	pass "cpufreq: cpu4 $(cat /sys/devices/system/cpu/cpu4/cpufreq/scaling_cur_freq 2>/dev/null) kHz," \
		"governor $(cat /sys/devices/system/cpu/cpu0/cpufreq/scaling_governor)"
else
	fail "cpufreq: no /sys/devices/system/cpu/cpu0/cpufreq"
fi

# 2. USB 3: the hub's SuperSpeed side and the devices behind it
ss=0
for d in /sys/bus/usb/devices/*; do
	[ -f "$d/speed" ] || continue
	case "$(cat "$d/idVendor"):$(cat "$d/idProduct")" in
	0b95:1790|174c:1153)
		s=$(cat "$d/speed")
		info "usb $(basename "$d") $(cat "$d/idVendor"):$(cat "$d/idProduct") ${s}M"
		[ "$s" -ge 5000 ] && ss=$((ss + 1)) ;;
	esac
done
[ "$ss" -ge 2 ] && pass "usb3: Ethernet and SATA at 5000M" || fail "usb3: $ss of 2 devices at 5000M"

# 3. Watchdog
if [ -c /dev/watchdog0 ]; then
	# The kernel has no watchdog sysfs attributes (WATCHDOG_SYSFS off), and
	# systemd holds the device open, so report the systemd setting.
	pass "watchdog: /dev/watchdog0, systemd $(systemctl show -p RuntimeWatchdogUSec --value 2>/dev/null || echo unknown)"
else
	fail "watchdog: no /dev/watchdog0"
fi

# 4. Memory
info "memory: $(awk '/MemTotal/ { printf "%d MiB", $2 / 1024 }' /proc/meminfo) total"

# 5. Bluetooth (WCNSS)
for r in /sys/class/remoteproc/remoteproc*; do
	[ -e "$r/name" ] && info "remoteproc $(cat "$r/name"): $(cat "$r/state")"
done
# hci0 can exist while the controller never answered its first command
# (WCNSS cold boot incomplete): then the management interface does not list
# it and it has no address. Check the address, not only the device node.
if [ ! -e /sys/class/bluetooth/hci0 ]; then
	fail "bluetooth: no hci0"
elif ! command -v btmgmt >/dev/null; then
	info "bluetooth: hci0 present (btmgmt missing: address not checked)"
else
	addr=$(btmgmt -i hci0 info 2>/dev/null | awk '/addr /{print $2; exit}')
	case "$addr" in
	"" | 00:00:00:00:00:00) fail "bluetooth: hci0 present but not usable (no address; see issue 3)" ;;
	*) pass "bluetooth: hci0 address $addr" ;;
	esac
fi

# 6. Front display and LEDs
[ -c /dev/fb0 ] && pass "display: /dev/fb0 ($(cat /sys/class/graphics/fb0/name 2>/dev/null)," \
	"$(cat /sys/class/graphics/fb0/virtual_size 2>/dev/null))" || fail "display: no /dev/fb0"
# With the DRM ssd130x driver (patch 0015): the panel size must be 160x60
# (solomon,width/height) and the contrast control must exist.
if grep -q ssd130x /sys/class/graphics/fb0/name 2>/dev/null; then
	[ "$(cat /sys/class/graphics/fb0/virtual_size 2>/dev/null)" = "160,60" ] &&
		pass "display: ssd130x at 160x60" ||
		fail "display: ssd130x size $(cat /sys/class/graphics/fb0/virtual_size 2>/dev/null), not 160,60"
	bl=$(ls -d /sys/class/backlight/* 2>/dev/null | head -n 1)
	[ -n "$bl" ] && pass "display: contrast control $(basename "$bl") (max $(cat "$bl/max_brightness"))" ||
		fail "display: no backlight (contrast) device"
else
	info "display: driver $(cat /sys/class/graphics/fb0/name 2>/dev/null) (not ssd130x)"
fi
leds=$(ls /sys/class/leds 2>/dev/null | grep -ciE 'blue|white')
[ "$leds" -ge 2 ] && pass "leds: $(ls /sys/class/leds | tr '\n' ' ')" || fail "leds: $leds of 2 (blue, white)"

# 7. Hardware RNG
cur=$(cat /sys/class/misc/hw_random/rng_current 2>/dev/null)
if [ -n "$cur" ] && [ "$cur" != none ]; then
	pass "rng: $cur ($(dd if=/dev/hwrng bs=64 count=1 2>/dev/null | wc -c) bytes read)"
else
	fail "rng: no hardware RNG"
fi

exit "$fails"
