# Installation guide

From a stock Cloud Key Gen2 Plus to NixOS. Every step that **changes the
device** is marked **WRITE**. Read the whole guide first.

What you need:

- A Cloud Key Gen2 Plus on wired Ethernet with DHCP, powered by PoE. PoE is required for the 2.5" drive bay: on USB-C power the disk does not spin up.
- An x86_64 NixOS build host with `boot.binfmt.emulatedSystems = [ "aarch64-linux" ];`.
- A computer on the same LAN with `ssh`, `docker` (for the telnet helper) and
  this repository.
- About 32 GB of free space somewhere for the backup.
- An SSH key pair for the device.

What you lose: the UniFi application data on the `appdata` partition (it is
in your backup). The stock UniFi OS partitions stay intact.

## 1. Enter Ubiquiti recovery mode

1. Unplug the PoE cable.
2. Hold the reset button (paper clip) and plug the cable back in.
3. Keep holding about 10 seconds, until the LED loops.
4. The unit takes an address by DHCP (fallback 192.168.1.30). Your router's
   client list shows it.
5. Check: `http://<ip>/` shows "Ubiquiti Cloudkey Recovery", and
   `telnet <ip>` accepts the login `root` / `ubnt`.

Recovery mode runs from RAM; no eMMC partition is mounted. This is the best
moment for a consistent backup.

## 2. Back up the eMMC (read-only)

```sh
scripts/backup/ck-backup-recovery.sh <ip> <backup-host> /path/on/backup-host
ssh <backup-host> 'bash -s /path/on/backup-host/<timestamp>' < scripts/backup/verify-backup.sh
```

The device hashes each partition, then serves it once with `nc`; the backup
host pulls it and hashes what it received. Every image must say `verified`.
The tool never touches the replay-protected area (`mmcblk0rpmb`). Copy the set
to a second disk. The images hold per-unit keys and identifiers: keep them
private. Details: [backup.md](backup.md).

## 3. Prove the way back (WRITE: boot partition)

From the recovery telnet shell, copy Ubiquiti's recovery image into the boot
partition and reboot normally (no button):

```sh
dd if=/dev/mmcblk0p43 of=/dev/mmcblk0p42 bs=1M conv=fsync && sync && reboot
```

Check the partition names first: `grep PARTNAME /sys/block/mmcblk0/mmcblk0p4[23]/uevent`
must show `boot` (p42) and `recovery` (p43). The unit must come back in
recovery mode by itself. This proves that the bootloader boots whatever is in
`boot`, and that every later safety net works on your unit.

## 4. Test-boot mainline Linux (WRITE: boot partition)

Build a probe image with your public key:

```sh
nix build --impure --expr '(builtins.getFlake (toString ./.)).lib.mkTestBootimg {
  authorizedKeys = [ (builtins.readFile ./my-key.pub) ]; }'
```

Optional but recommended: run the same kernel and initrd in QEMU first
(`tests/emulation/run-test-initramfs.sh`, needs `CK_TEST_KEY`).

Write `result` to the boot partition from recovery mode (stream it with `nc`
into `/tmp`, check its sha256, then `dd` to `/dev/mmcblk0p42`) and reboot.
Within about 2 minutes, `ssh -i my-key root@<ip>` reaches a busybox shell on
mainline Linux.

The probe has a **dead-man switch**: without network, or if nobody runs
`touch /run/cloudkey-keep` within 45 minutes, it copies the recovery image
back into `boot` and reboots into recovery mode.

## 5. Install NixOS (WRITE: appdata and boot partitions)

Write your system configuration (start from `examples/minimal/configuration.nix`,
put in YOUR public key), then build the two install images:

```nix
# in your flake: packages.x86_64-linux.install = cloudkey.lib.mkInstallImages self.nixosConfigurations.my-cloudkey;
```

```sh
nix build .#install.rootfs .#install.bootimg
```

From the probe's SSH session (step 4), with the keep flag set:

```sh
# appdata (p47): about 2 GB, slow on the stock CPU clock (~1 MB/s over SSH)
cat rootfs.img | gzip -1 | ssh root@<ip> 'grep -qx PARTNAME=appdata /sys/block/mmcblk0/mmcblk0p47/uevent && zcat | dd of=/dev/mmcblk0p47 bs=4M'
# boot (p42): copy to /tmp first, check sha256, then dd
```

Reboot. The first NixOS boot takes about 4 minutes (it registers the store
and grows the root file system to 19 GB). The boot starts **pending**:
`cloudkey-boot-confirm` confirms it when `sshd` runs and the gateway answers;
otherwise it puts the recovery image back and reboots.

## 6. Update

```sh
CK_SSH_KEY=my-key scripts/deployment/deploy-system.sh <build-host> <system-store-path> <ip> switch
```

The script copies only missing store paths, sets the system profile and runs
`switch-to-configuration`. The boot-loader hook rebuilds the boot image on the
device, keeps the previous one, and marks the boot pending. After a reboot the
new system confirms itself, or the previous image comes back automatically.

## If something goes wrong

See [recovery.md](recovery.md). The reset-button recovery mode is always
available, because this project never writes the recovery partition or the
bootloader.
