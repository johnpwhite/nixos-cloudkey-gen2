# nixos-cloudkey-gen2

NixOS for the **Ubiquiti UniFi Cloud Key Gen2 Plus** (UCK-G2-PLUS):
mainline Linux, a device tree, boot image tooling, boot-level rollback, and
backup and recovery tools. Turn an end-of-life controller into a small,
maintainable ARM64 Linux server.

*Giving proven hardware a second life through modern open-source software.*

> Independent community project. Not affiliated with or endorsed by Ubiquiti.
> You use it at your own risk; read the [installation guide](docs/installation-guide.md)
> and make the backup first.

## What works

Tested on real hardware (details and evidence in [docs/hardware.md](docs/hardware.md)):

| Area | Status |
|---|---|
| Linux 6.18 LTS (and 6.19), 8 CPUs, 2.9 GB RAM | works |
| eMMC (HS400), all 47 partitions | works |
| Gigabit Ethernet (ASIX AX88179) | works, at USB 3 speed (5000M link) |
| SATA bridge (ASMedia ASM1153E) + 2.5" bay | works at USB 3 speed on PoE power (1 TB disk tested, 68 MB/s read); no disk on USB-C power |
| Thermal sensors (9 zones) | works |
| NixOS 26.05 from eMMC, updates, firewall | works |
| Boot-level rollback after a bad update | works (forced test passed) |
| Return to Ubiquiti recovery without a button | works |
| CPU frequency scaling (652.8-1804.8 MHz, schedutil) | works |
| Watchdog (armed by systemd) | works |
| Bluetooth | works on every boot |
| Front OLED display (graphic pages) and LEDs | works |
| Hardware random number generator | works |
| Wi-Fi, reset button actions, USB-C power, SSD in the bay, boot menu | not yet ([roadmap](docs/roadmap.md)) |

## How it boots

The stock Qualcomm bootloader stays untouched. NixOS puts an Android-style
boot image (kernel, device tree, initrd) into the `boot` partition and its root
file system into the `appdata` partition. Ubiquiti's own recovery partition is
never written, so the reset-button recovery mode always stays available.
See [docs/boot-architecture.md](docs/boot-architecture.md).

## Quick start

```nix
# flake.nix of your own system
{
  inputs.cloudkey.url = "github:johnpwhite/nixos-cloudkey-gen2";
  outputs = { cloudkey, ... }: {
    nixosConfigurations.my-cloudkey = cloudkey.inputs.nixpkgs.lib.nixosSystem {
      modules = [ cloudkey.nixosModules.default ./configuration.nix ];
    };
  };
}
```

Then follow [docs/installation-guide.md](docs/installation-guide.md):
back up, test-boot, install, update.

## Documentation

| Document | Content |
|---|---|
| [Installation guide](docs/installation-guide.md) | Step by step, from stock firmware to NixOS |
| [Hardware](docs/hardware.md) | What is inside, what each part needs, test results |
| [Display pages](docs/display.md) | Page format, plug-ins, brightness, and previews |
| [Boot architecture](docs/boot-architecture.md) | Bootloader, partitions, rollback layers |
| [Backup](docs/backup.md) and [recovery](docs/recovery.md) | Keep the way back |
| [ZFS root](docs/zfs-root.md) | Root file system on ZFS, and how to move a running unit to it |
| [Research](docs/research.md) | Prior work and the state of mainline MSM8953 support |
| [Roadmap](docs/roadmap.md) | What is missing, in priority order |
| [Lessons learnt](docs/lessons-learnt.md) | Pitfalls that cost time |

## Build host

Builds run on an x86_64 NixOS machine. The kernel is cross-compiled; the rest
of the ARM64 system comes from the NixOS binary cache. Enable
`boot.binfmt.emulatedSystems = [ "aarch64-linux" ];` on the build host. The
Cloud Key never compiles its own system.

## Credits and licence

- Device tree and USB 3 clock fix: derived from
  [jmewing/uckp-gen2](https://github.com/jmewing/uckp-gen2), who first booted
  mainline Linux on this device, and from Ubiquiti's GPL kernel source.
- Mainline MSM8953 support: the Linux kernel and the msm8953-mainline community.
- This repository: MIT (`LICENSE`); kernel-derived files keep their own
  SPDX licence (GPL-2.0 or BSD-3-Clause).
