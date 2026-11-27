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
| CPU | 8 × Cortex-A53 r0p4; fp asimd aes pmull sha1 sha2 crc32 | works; clock fixed at the bootloader rate (no cpufreq yet) |
| RAM | 3 GB; 2.8 GB usable on mainline | works |
| eMMC | 29.1 GiB, HS400, 47 GPT partitions, 4 MiB boot0/boot1, 4 MiB RPMB | works |
| Ethernet | ASIX AX88179 (`0b95:1790`) behind a TI USB 3 hub (`0451:8440`/`8442`) | works at USB 2 speed |
| SATA | ASMedia ASM1153E bridge (`174c:1153`), 2.5" bay (power: GPIO 101) | works on PoE (1 TB 2.5" disk seen, 931.5 GiB). On USB-C power the bridge reports "media removed": the disk does not spin up (stock firmware shows "bad USB-C power") |
| microSD | slot, card detect GPIO 133 | enabled in DT, not tested |
| PMIC | PM8953 + PMI8950 (RPM regulators, power key, RTC, ADC) | works (regulators, RTC, thermal alarm) |
| Thermal | tsens, 9 zones; trips 80 C (passive), 100 C (critical) | works |
| Display | Visionox SP8110 OLED, 160×60, on SPI3 | missing |
| LEDs | LP5562 on I2C 5 | missing |
| Reset button | GPIO 93 | works (input key) |
| Watchdog | APSS watchdog | missing (no upstream DT node) |
| Hardware RNG | qcom_rng | detected, not bound |
| Serial console | header J22, 3.3 V TTL, 115200 8N1, `ttyMSM0` on mainline | pin order unknown |
| USB-C | power input. Needs a Quick Charge 2.0/3.0 charger (9 V, 2 A): the PMI8950 charger must ask the charger for 9 V. USB Power Delivery (PD) chargers and plain 5 V chargers give "bad USB-C power" on stock firmware. Mainline Linux has no PMI8950 charger driver yet, so NixOS cannot ask for 9 V | not supported under NixOS; use PoE |
| Battery | revision dependent (630 mAh in the vendor DT; some units have none) | not tested |

Network and SATA both sit on the USB 3 hub. The SuperSpeed root hub registers,
but the hub's SuperSpeed side does not enumerate yet, so both run at
480 Mbit/s ([roadmap](roadmap.md)).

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
- This repository adds `msm8953-ubiquiti-uck-g2-plus.dts` and one clock fix
  (`gcc_usb3_pipe_clk` gets its PHY parent), both from jmewing/uckp-gen2.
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
| Full load, 8 cores, 630 s | hottest zone 39.0 C (start 35.8 C) |
| Boot time | about 4 min 15 s (CPU at the bootloader clock) |

Boot logs: see the issue tracker (a sanitised log per tested unit is welcome).
