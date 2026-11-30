# Roadmap

In priority order. Each item says why it matters and what "done" means.

## 1. SATA disk: an SSD in the bay

**Why:** the 2.5" bay is the natural place for data and logs. A hard disk is
too slow for a database: the 1 TB laptop disk in unit 1 does about 19 random
4 KiB reads/s (fio, under load), so a 4 GB SQLite database made queries run
for hours (73% I/O wait). The eMMC does about 7,400 random reads/s, but it
also holds the system and wears with every write. Any SATA SSD does thousands.
**How:** fit a 2.5" SATA SSD (256 GB is plenty for an appliance); move the
ZFS pool across with `zfs send | zfs receive` (or a mirror attach and detach);
test the ASM1153E with UAS and with usb-storage, TRIM (`autotrim`), power-loss
behaviour.
**Done when:** the pool is on the SSD, random 4 KiB reads are in the
thousands per second, and the disk survives a long read/write test and power
cuts.

## 2. Systemd stage 1

**Why:** NixOS 26.05 deprecates the scripted initrd (removal in 26.11). The
stage-1 failure hook (restore recovery image) lives there.
**Done when:** the hook runs as a systemd-initrd unit and the forced-failure
test passes.

## 3. Reset button actions

**Why:** a short press could show the status page, a long press reboot.
**Done when:** a service acts on the GPIO 93 key (input event).

## 4. CPU: the 2016 MHz step and lower voltages

**Why:** unit 1 resets at 2016 MHz and at any step below 850 mV, so it runs
at most 1804.8 MHz with an 855 mV floor (one step above 850 mV). Other units, or the fork's newer CPR
data, may allow more speed and less power.
**How:** test with a serial console attached (item 5); compare the speed-bin
and CPR fuse handling with the vendor kernel.
**Done when:** the cause is known, and the table and floor follow it.

## 5. Serial console

**Why:** the only way to see a kernel that hangs before userspace.
**How:** confirm the J22 pin order with a multimeter (3.3 V TTL, 115200 8N1).
**Done when:** the pinout is documented with a photo.

## 6. USB-C power (Quick Charge)

**Why:** today the unit needs PoE. On USB-C the input stays at 5 V, and the
2.5" drive does not spin up (stock firmware shows "bad USB-C power"). Ubiquiti
requires a Quick Charge 2.0/3.0 charger (9 V, 2 A); USB Power Delivery (PD)
chargers do not work. The PMI8950 charger must ask the charger for 9 V, and
mainline Linux has no driver for it.
**How:** port the PMI8950 SMBCHG charger with HVDCP (Quick Charge) detection
from the msm8953-mainline fork or the vendor kernel; add the DT node; read the
input voltage through the PMI8950 ADC.
**Done when:** with an 18 W Quick Charge 3.0 charger (USB-A port, USB-A to
USB-C cable) the input reads 9 V and the drive spins up without PoE.

## 7. Wi-Fi

**Why:** the WCNSS core that gives Bluetooth also has Wi-Fi (`wlan0`,
wcn36xx); it is not tested.
**Done when:** `wlan0` joins a network and passes traffic.

## 8. Boot menu (optional)

**Why:** choose an older NixOS generation at boot.
**How:** an lk2nd board entry for the Cloud Key, then extlinux generations.

## 9. Front display: DRM driver and graphic status pages (in test)

**Why:** the fbtft `fb_sp8110` driver is a staging-style driver that cannot
go upstream, and the text-only status page is hard to read at a distance.
**How:** SSD1322 support in the mainline DRM `ssd130x` driver (issue #4) and
graphic status pages with icons and bars from JSON page plug-ins (issue #5).
**Done when:** the hardware test shows `fb0` from `ssd130x` at 160x60, the
pages rotate, and the display dims at night.

## 10. Root file system on ZFS

**Why:** compression, datasets with their own snapshots and backups, and
checksums for the root on the eMMC.
**How:** option `cloudkey.root.fsType = "zfs"` and the two-step move in
[zfs-root.md](zfs-root.md) (issue #6). Tested in emulation.
**Done when:** the move works on hardware, and a forced rollback in step 2
returns to the step-1 root.

## 11. Upstreaming

Send the board DTS, the clock fix, the msm8953 USB3 QMP PHY entry, the
qcom-spmi-pmic `qcom,pm8953` entry and the SSD1322 support for the DRM
`ssd130x` driver to the kernel (or the
msm8953-mainline project first); send the hardware module to nixos-hardware.

## Done

- Mainline Linux (6.18 LTS and 6.19) boots; NixOS 26.05 installs to eMMC.
- Read-only backup and verification tools; hands-free return to recovery.
- Boot-level rollback, tested by forcing a failure.
- nftables firewall, zram swap, full-load thermal test at the stock clock.
- CPU frequency scaling (November 2026): 652.8-1804.8 MHz, schedutil, on at
  boot. Step test (each step idle and full load) and a 30-minute full-load
  soak (76-77 °C, below the 80 °C trip). A fixed CPU test runs 2.2 times
  faster than at the bootloader clock.
- USB 3 SuperSpeed: Ethernet and SATA at 5000M; Ethernet 833 Mbit/s in, 827
  Mbit/s out (iperf3, 2 streams); disk read 68 MB/s.
- Watchdog: `/dev/watchdog0`, armed by systemd (`cloudkey.watchdog`); a stop
  of petting resets the unit in about 35 s and it boots normally.
- Memory: 2.9 GB usable (modem, audio DSP and video regions given back);
  2.1 GB random fill read back twice, and a 75-minute soak (75 rounds, 0
  errors).
- Bluetooth: WCNSS boots from the unit's own stock firmware; `hci0` with an
  address, LE scan finds devices (`cloudkey.bluetooth`). Reliable at full CPU
  speed since patches 0013 and 0014 (4 of 4 boots, 5 of 5 driver rebinds at
  1804.8 MHz).
- Front display and LEDs: `fb_sp8110` text console with a status page
  (`cloudkey.display`); white and blue LEDs with triggers (`cloudkey.leds`).
- Hardware RNG: `qcom_hwrng` in `/dev/hwrng`.
- On-device check: `tests/hardware/check-peripherals.sh`.
