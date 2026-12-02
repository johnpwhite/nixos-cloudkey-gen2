# Hardware

Read from a real unit (label: UniFi Cloudkey Plus, `UCKP`, part
`113-02570-24`, recovery firmware v2.3.15) in recovery mode and on mainline
Linux. Other hardware revisions may differ; please report yours.

Status words: **works** (tested on hardware, with a log), **detected** (the
kernel sees it, not exercised), **missing** (no driver or device-tree node yet).

## Main parts

| Part | Detail | Mainline status |
|---|---|---|
| SoC | Qualcomm APQ8053 (MSM8953 family, "Snapdragon 625"), socinfo id 304, rev 1.1 | works |
| CPU | 8 × Cortex-A53 r0p4; fp asimd aes pmull sha1 sha2 crc32; one shared PLL, one cpufreq policy | works: 652.8-1804.8 MHz, schedutil (patches 0002-0007, 0011, 0012). The bootloader leaves 1497.6 MHz at 870 mV. Unit 1 resets at any step below 850 mV and at 2016 MHz, so the CPR voltage floor is 855 mV (one regulator step above) and the table stops at 1804.8 MHz |
| RAM | 3 GB; 2.9 GB usable on mainline (modem, audio DSP and video firmware regions given back: the APQ8053 has no modem) | works (2.1 GB random fill, read back twice, no fault) |
| eMMC | 29.1 GiB, HS400, 47 GPT partitions, 4 MiB boot0/boot1, 4 MiB RPMB | works |
| Ethernet | ASIX AX88179 (`0b95:1790`) behind a TI USB 3 hub (`0451:8440`/`8442`) | works at USB 3 (5000M), 1000 Mbit/s link (patch 0008, DTS: no `select-utmi-as-pipe-clk`) |
| SATA | ASMedia ASM1153E bridge (`174c:1153`), 2.5" bay (power: GPIO 101) | works at USB 3 (5000M; 68 MB/s sequential read from a 1 TB 2.5" disk) on PoE (1 TB 2.5" disk seen, 931.5 GiB). On USB-C power the bridge reports "media removed": the disk does not spin up (stock firmware shows "bad USB-C power") |
| microSD | slot, card detect GPIO 133 | enabled in DT, not tested |
| PMIC | PM8953 + PMI8950 (RPM regulators, power key, RTC, ADC) | works (regulators, RTC, thermal alarm) |
| Thermal | tsens, 9 zones; trips 80 C (passive), 100 C (critical) | works |
| Display | Visionox SP8110 OLED, 160×60, 4-bit grey, SSD1322-class controller, on SPI3 (reset GPIO 35, D/C GPIO 87) | works: `/dev/fb0` (patch 0010, `fb_sp8110`), graphic status pages (`cloudkey.display`; see [display.md](display.md)) |
| LEDs | LP5562 on I2C 5, address 0x30: white (channel 3), blue (channel 2) | works: `/sys/class/leds/{white,blue}` (`cloudkey.leds` sets triggers) |
| Reset button | GPIO 93 | works (input key) |
| Watchdog | APSS watchdog at 0xb017000 | works: `/dev/watchdog0`; a stop of petting resets the unit in about 35 s and it boots normally (`cloudkey.watchdog` arms it from systemd) |
| Bluetooth (and Wi-Fi) | WCNSS (Pronto) core + iris RF chip (wcn3680 family) | works: `hci0` (btqcomsmd) on every boot with patches 0013 (the RF cold boot takes 8-9.5 s; mainline waits only 5 s) and 0014 (without it, hci0 setup times out when the CPU runs at 1228.8 MHz or faster), also `wlan0` (wcn36xx, not tested). Firmware is proprietary: `cloudkey.stockFirmware` copies it at boot from the unit's own stock rootfs partition (read-only) |
| Hardware RNG | Qualcomm PRNG at 0xe3000 | works: `qcom_hwrng` in `/dev/hwrng` (patch 0009, half entropy credit) |
| Serial console | header J22, 3.3 V TTL, 115200 8N1, `ttyMSM0` on mainline | pin order unknown |
| USB-C | power input. Needs a Quick Charge 2.0/3.0 charger (9 V, 2 A): the PMI8950 charger must ask the charger for 9 V. USB Power Delivery (PD) chargers and plain 5 V chargers give "bad USB-C power" on stock firmware. Mainline Linux has no PMI8950 charger driver yet, so NixOS cannot ask for 9 V | not supported under NixOS; use PoE |
| Second USB-C (not the power input; Ubiquiti calls it "reserved") | USB 2 data to port 3 of the TI USB 2 hub (`1-1.3`). 5 V output switched by GPIO 118, active low (vendor name `usbc_ext_vbus`) | works with a USB-C to USB-A OTG adapter: a full-speed USB HID device enumerated once GPIO 118 was low. The DTS keeps the 5 V on |
| Battery | revision dependent (630 mAh in the vendor DT; some units have none) | not tested |

Network and SATA both sit on the USB 3 hub. Both run at SuperSpeed since two
fixes: the mainline dtsi made the controller take the UTMI clock as its pipe
clock (`qcom,select-utmi-as-pipe-clk`, deleted in our DTS), and the USB3 QMP
PHY needs its own driver entry (patch 0008: the MSM8996 register layout, but
the PCS block at 0x800 and the init values from the vendor device tree).

## Partition map

| # | Name | Size | | # | Name | Size |
|---|---|---|---|---|---|---|
| 1 | fsc | 1 KiB | | 25 | dip | 1 MiB |
| 2 | ssd | 8 KiB | | 26 | mdtp | 32 MiB |
| 3–4 | sbl1, sbl1bak | 512 KiB each | | 27 | syscfg | 512 KiB |
| 5–6 | rpm, rpmbak | 512 KiB each | | 28 | mcfg | 4 MiB |
| 7–8 | tz, tzbak | 2 MiB each | | 29–30 | lksecapp, …bak | 128 KiB each |
| 9–10 | devcfg, devcfgbak | 256 KiB each | | 31–34 | cmnlib, cmnlib64 (+bak) | 256 KiB each |
| 11 | dsp | 16 MiB | | 35–36 | keymaster (+bak) | 256 KiB each |
| 12–13 | modemst1/2 | 1.5 MiB each | | 37–39 | apdp, msadp, dpo | small |
| 14 | DDR | 32 KiB | | 40–41 | **aboot**, abootbak (LK) | 1 MiB each |
| 15 | fsg | 1.5 MiB | | 42 | **boot** (used by this project) | 64 MiB |
| 16 | sec | 16 KiB | | 43 | **recovery** (never written) | 64 MiB |
| 17 | splash | 11 MiB | | 44 | rootfs (UniFi OS) | 2 GiB |
| 18 | devinfo | 1 MiB | | 45 | persist | 1 GiB |
| 19 | misc | 1 MiB | | 46 | overlay | 6 GiB |
| 20 | keystore | 512 KiB | | 47 | **appdata** (NixOS root) | 19.1 GiB |
| 21–24 | config, oem, limits, mota | small, oem 256 MiB | | | | |

## Kernel and device tree

- Upstream Linux already supports the MSM8953 SoC well (clocks, pins, eMMC,
  USB, thermal, regulators, SPMI). It has no board file for the Cloud Key.
- This repository adds `msm8953-ubiquiti-uck-g2-plus.dts` (from
  jmewing/uckp-gen2, extended) and `msm8953-cpufreq.dtsi`, and the kernel
  patches in `hardware/ubiquiti-uck-g2-plus/patches/`:
  - 0001: `gcc_usb3_pipe_clk` gets its PHY parent (jmewing/uckp-gen2);
  - 0002-0007, 0011: CPU frequency scaling, from the msm8953-mainline fork
    (APCS clock, CPR4, cpufreq match, QFPROM, icc-clk OPP, platdev blocklist);
  - 0008: the MSM8953 USB3 QMP PHY;
  - 0009: the PRNG as a hardware RNG;
  - 0010: the front OLED (fbtft `fb_sp8110`, written from the stock driver's
    behaviour);
  - 0012: a CPU voltage floor for the CPR4 power domain (`min_uv`);
  - 0013, 0014: Bluetooth on every boot (wait up to 30 s for the WCNSS cold
    boot; check that the controller answers after HCI_Reset).
- The board DTB is built apart from the kernel (`kernel.nix` `dtbs`), so a
  device-tree change does not rebuild the kernel.
- Mainline's PMIC driver has no `qcom,pm8953` entry; the DTS adds the
  `qcom,pm8950` fallback so the second PMIC ID (regulators) probes.
- Do not read raw QFPROM outside the defined cells: reading near offset 0x124
  through `/sys/bus/nvmem/devices/qfprom0/nvmem` reset the unit (secure fault).
- The bootloader picks the DTB by `qcom,msm-id = <304 0>` and
  `qcom,board-id = <250 0>`; a wrong id stops the boot.
- Everything the boot needs is built in; the initrd loads no modules.
- Kernel config: `hardware/ubiquiti-uck-g2-plus/kernel-config/`
  (base + overrides; the build fails if an override does not survive).

## Test results (unit 1, November 2026)

| Test | Result |
|---|---|
| Mainline 6.19 first boot (busybox probe) | SSH after 98 s; no kernel errors |
| NixOS 26.05 first boot | SSH after 202 s; root grown to 19 GB |
| Linux 6.18.60 LTS | boots, same device set as 6.19 |
| Update path (copy missing paths, switch, hook) | works; 127 MB delta in 104 s |
| Forced rollback (health check forced to fail) | previous image restored and rebooted in about 4 min, no human action |
| Full load, 8 cores, 630 s (at the bootloader clock) | hottest zone 39.0 C (start 35.8 C) |
| Full load, 8 cores, 30 min at 1804.8 MHz | no reset, 76-77 C plateau (trip 80 C) |
| Boot time | 1 min 10 s from kernel start to multi-user (systemd-analyze, with CPU scaling); about 4 min 15 s at the bootloader clock |

Boot logs: see the issue tracker (a sanitised log per tested unit is welcome).
