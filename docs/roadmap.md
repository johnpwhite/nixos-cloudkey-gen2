# Roadmap

In priority order. Each item says why it matters and what "done" means.

## 1. CPU frequency scaling

**Why:** the CPUs run at the bootloader's clock. Boot takes about 4 minutes,
SSH handshakes take tens of seconds, compression runs at about 1 MB/s.
**How:** carry the msm8953-mainline fork's APCS clock, CPR4 and OPP patches
on 6.18 LTS, add the OPP table to the Cloud Key DTS, add CPU cooling maps to
the thermal zones.
**Done when:** `/sys/devices/system/cpu/cpu0/cpufreq` exists, the clock
scales under load, the full-load thermal test stays below the passive trip.

## 2. USB 3 SuperSpeed

**Why:** Ethernet and SATA share the USB 3 hub but run at 480 Mbit/s.
**How:** debug the QMP PHY node and the pipe clock against the vendor DTS;
check the hub's VBUS and reset GPIOs.
**Done when:** the AX88179 and the SATA bridge enumerate at 5000M and Ethernet
passes about 900 Mbit/s.

## 3. SATA disk

**Why:** the 2.5" bay is the natural place for data and logs.
**How:** test the ASM1153E with UAS and with usb-storage, TRIM support, power
loss behaviour.
**Done when:** a disk survives a long read/write test and power cuts.

## 4. Watchdog

**Why:** an appliance must reboot itself after a hang.
**How:** add the APSS watchdog node to the DTS (vendor DTS as reference);
enable `systemd.watchdog.runtimeTime` only after shutdown and update tests.
**Done when:** a forced hang reboots the unit.

## 5. Systemd stage 1

**Why:** NixOS 26.05 deprecates the scripted initrd (removal in 26.11). The
stage-1 failure hook (restore recovery image) lives there.
**Done when:** the hook runs as a systemd-initrd unit and the forced-failure
test passes.

## 6. Front display, LEDs, reset button actions

**Why:** status at a glance without a network.
**How:** SP8110 OLED on SPI3 (no mainline driver; vendor `fb_sp8110` as
reference, likely a small DRM/fbtft driver), LP5562 LEDs on I2C 5 (mainline
driver exists, needs DT nodes).
**Done when:** a userspace service can draw text and set LED colours.

## 7. Serial console

**Why:** the only way to see a kernel that hangs before userspace.
**How:** confirm the J22 pin order with a multimeter (3.3 V TTL, 115200 8N1).
**Done when:** the pinout is documented with a photo.

## 8. USB-C power (Quick Charge)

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

## 9. Boot menu (optional)

**Why:** choose an older NixOS generation at boot.
**How:** an lk2nd board entry for the Cloud Key, then extlinux generations.

## 10. Upstreaming

Send the board DTS and the clock fix to the msm8953-mainline project and then
to the kernel; send the hardware module to nixos-hardware.

## Done

- Mainline Linux (6.18 LTS and 6.19) boots; NixOS 26.05 installs to eMMC.
- Read-only backup and verification tools; hands-free return to recovery.
- Boot-level rollback, tested by forcing a failure.
- nftables firewall, zram swap, full-load thermal test at the stock clock.
