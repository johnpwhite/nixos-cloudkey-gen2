# Boot architecture: stock aboot, boot image in p42, root on p47

## Context

- The stock Qualcomm LK bootloader (`aboot`, p40/p41) boots any valid Android
  boot image in the `boot` partition (p42) without a signature check, and
  needs no button press: tested on hardware.
- Holding the reset button at power-on boots Ubiquiti's recovery image (p43):
  telnet, a RAM root, and a firmware upload page. This is the manufacturer's
  own recovery path; we never write p43, p40, p41 or any earlier stage.
- The SATA bridge runs at USB 3 speed (5000M) on mainline. The eMMC is fast
  (HS400) and fully backed up.
- lk2nd (second-stage bootloader with extlinux menus) has no Cloud Key board
  support and cannot boot from USB storage; it would add a component that
  has not run on this hardware.

## Decision

1. **Bootloader:** keep the stock `aboot`. Do not install lk2nd now.
2. **Kernel + initrd:** one Android boot image (header v0, page 4096, base
   0x80000000, `Image.gz` with the DTB appended) in p42, built by NixOS's
   `boot.loader.external` hook (`hardware/ubiquiti-uck-g2-plus/boot/install-bootimg.sh`)
   on every `nixos-rebuild switch|boot`.
3. **Root file system:** ext4 on eMMC p47 (`appdata`, 19.1 GiB), mounted by
   partition label. The stock UniFi OS partitions p44–p46 stay untouched.
   A SATA SSD can hold bulk data later. Optional: the root on a ZFS pool on
   p47 instead of ext4 (`cloudkey.root.fsType = "zfs"`, [zfs-root.md](zfs-root.md)).
4. **Rollback, three layers:**
   - stage 1 fails (no root file system) → initrd copies the stock recovery
     image into p42 and reboots → recovery mode (telnet);
   - a new image boots but is unhealthy (no sshd or no gateway within 20 min)
     → `cloudkey-boot-confirm.service` writes `/boot/cloudkey/previous.img`
     back to p42 and reboots. `previous.img` is the last image that was
     confirmed after a reboot, not the last one switched to: after several
     `switch` deploys without a reboot it can be much older (issue #2);
   - kernel hangs before userspace → hold reset at power-on
     (Ubiquiti recovery), then [recovery.md](recovery.md).
5. **Return to stock:** restore p42 and p47 from the verified backup set
   ([backup.md](backup.md)).

## Consequences

- The NixOS generation list exists, but only the newest generation is in p42;
  rolling back to an older generation = `nixos-rebuild switch --rollback`
  from a running system, or the automatic previous-image restore. No boot
  menu yet (roadmap item 8) and no serial console yet.
- A kernel that hangs before userspace still needs a person at the device.
  A serial console (header J22, 3.3 V) would remove that; see roadmap.
- NixOS 26.05 marks the scripted stage 1 as deprecated (removal in 26.11).
  Port `preFailCommands` to a systemd-initrd unit before 26.11.
