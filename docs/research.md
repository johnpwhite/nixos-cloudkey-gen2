# Research

What this project builds on, checked against the sources in November 2026.
Evidence words: **verified** (we read the source or tested it), **documented**
(a third party says so; not checked).

## Cloud Key Gen2 Plus prior work

| Source | What it gives | Licence | Status |
|---|---|---|---|
| [jmewing/uckp-gen2](https://github.com/jmewing/uckp-gen2) | First mainline boot on this device (Linux 6.19, Oct 2026): board DTS, `gcc_usb3_pipe_clk` fix, boot image layout, recovery notes, bootloader dumps | none for the repo; the DTS is BSD-3-Clause by its SPDX header | DTS and patch verified; boot reproduced by this project |
| [hutchx86/ckg2plus-kernel-src](https://github.com/hutchx86/ckg2plus-kernel-src) | Ubiquiti's GPL kernel 3.18.44 for the device; vendor DTS `arch/arm/boot/dts/qcom/apq8053-ck-plus.dts`, `msm8953-ck-plus.dtsi` | GPL-2.0 | verified (read) |
| [jnovack/cloudkey](https://github.com/jnovack/cloudkey) | Front-panel daemon and runbook for the stock OS; panel and LED facts | CC BY-NC-SA 4.0 | documented |
| Colin Cogle, "UniFi Cloud Key rescue" (blog) | Serial header J22 (3.3 V), recovery via `ubnt-tool fwupdate` | — | documented |
| Ubiquiti quick-start guide and specs | Recovery mode by reset button; USB-C is power input (9 V QC) | vendor | documented |

The official Ubiquiti GPL download for this model was not found; the mirror
above is the reference.

## Boot chain (verified on hardware)

`PBL → sbl1 (p3) → rpm, tz, devcfg → aboot (p40, Qualcomm LK) → boot (p42)`,
or `recovery (p43)` when reset is held at power-on.

- aboot boots an **unsigned** Android boot image (header v0, page 4096,
  base 0x80000000, kernel +0x8000, ramdisk +0x1000000, tags +0x100,
  `Image.gz` with the DTB appended) from p42, without a button.
- aboot picks the DTB by `qcom,msm-id = <304 0>`, `qcom,board-id = <250 0>`.
- The stock kernel command line uses `console=ttyHSL0,115200n8`; on mainline
  the console is `ttyMSM0`.
- Recovery mode: RAM root, telnet (`root` / `ubnt`), firmware upload page on
  port 80, DHCP with fallback 192.168.1.30.
- The aboot build on the tested unit (SHA-256 prefix `29576e57`) equals the
  one jmewing published.

## Mainline MSM8953 support

Upstream Linux has supported the MSM8953 SoC since v5.18: clocks (GCC, RPM),
pin control, SPMI and both PMICs, RPM regulators and power domains, SDHCI
(eMMC, SD), DWC3 USB with the QUSB2 high-speed PHY, tsens thermal, PSCI, PRNG,
pshold reboot, IOMMU, display controller and Adreno 506 nodes. 6.18 LTS adds
the CPU interconnect paths.

Not upstream (verified in the 6.12, 6.18 and master device trees):

| Gap | Where it exists | Effect on the Cloud Key |
|---|---|---|
| CPU frequency scaling (APCS clock, CPR4, OPP table) | [msm8953-mainline/linux](https://github.com/msm8953-mainline/linux) fork (tag `v7.1.3-r0`) | this project ports it (patches 0002-0007, 0011, 0012); without it the CPUs stay at the bootloader clock |
| Watchdog DT node | — (hardware exists) | `/dev/watchdog0` works on this device; see [hardware.md](hardware.md) |
| PMI8950 charger and fuel gauge | fork | battery not monitored |
| USB 3 SuperSpeed PHY node for MSM8953 | vendor DTS (QMP PHY at 0x78000); this project's DTS adds it | this project adds it (patch 0008 and DTS); the TI hub's SuperSpeed side enumerates and runs at 5000M |
| Board file for any APQ8053 Cloud Key | this project | — |

Upstream boards on the same SoC (useful references): Xiaomi daisy, mido,
tissot, vince; Motorola potter; and in the fork `apq8053-lenovo-cd-18781y`
(an APQ8053 without modem, the closest relative).

## Booting NixOS on Android-style Qualcomm devices

| Option | Verdict for this device |
|---|---|
| Stock aboot + one boot image in p42 + NixOS boot-loader hook | **chosen**: works today, keeps every vendor stage untouched |
| lk2nd (second-stage loader with extlinux menus) | maintained in [msm8916-mainline/lk2nd](https://github.com/msm8916-mainline/lk2nd) (target `lk2nd-msm8953`); no Cloud Key board entry; boots from eMMC or SD only, not USB; would give boot menus later |
| [Mobile NixOS](https://github.com/mobile-nixos/mobile-nixos) | good boot image tooling; its only MSM8953 device is marked broken; its own stage 1. Not used. |
| U-Boot | no port for this device |

Build approach: cross-compile only the kernel on x86_64; take the rest of the
ARM64 system from the NixOS binary cache through binfmt emulation. A full
NixOS closure then needs only small local builds.

## Sources not reachable

The XDA thread "UniFi Cloud Key Gen 2 Plus" (4664639) and a Reddit thread
refused automated reading. Contributions summarising them are welcome.
