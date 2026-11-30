# Root file system on ZFS

The install images put an ext4 root on the eMMC partition `appdata` (p47).
You can move the root to a ZFS pool on that partition instead. You then get:

- compression (lz4: about 2 to 1 on databases and logs; zstd on `/nix`);
- datasets (`/`, `/nix`, `/var`, `/home`) that you snapshot, send and back up
  one by one;
- checksums on every block.

The cost: ZFS writes more than ext4 (eMMC wear), and its cache uses RAM. Cap
the cache on a 3 GB unit (`zfs.zfs_arc_max=268435456`, 256 MiB).

**Status:** the option is tested in emulation
(`tests/emulation/run-zfs-root-test.sh`). The move on real hardware below is
not tested yet.

## What does not change

- The bootloader, the recovery image (p43) and Ubiquiti's partitions
  (p44–p46) are never written.
- The rollback layers write raw images to the `boot` partition. They do not
  read the root file system:
  - a pool that does not import is a stage-1 failure: the failure hook puts
    the recovery image into `boot`, and the unit starts in recovery mode;
  - an unhealthy new system: `cloudkey-boot-confirm` writes
    `/boot/cloudkey/previous.img` back. That file is now on the ZFS root.
- **Return to stock** is the same: write the saved `boot` (p42) and
  `appdata` (p47) images back ([recovery.md](recovery.md)). The `appdata`
  image covers the whole partition, so it also overwrites the ZFS labels at
  the end of the partition. If you write a smaller image, run
  `wipefs -a` on the partition first.

## Configuration

```nix
{
  cloudkey.root = {
    fsType = "zfs";
    zfsDataset = "emmc/root";       # mountpoint=legacy
  };
  networking.hostId = "8425e349";   # 8 hex digits; ZFS records it in the pool
  boot.kernelParams = [ "zfs.zfs_arc_max=268435456" ];

  # More datasets (all mountpoint=legacy). /nix and /var are mounted in stage 1.
  fileSystems."/nix"  = { device = "emmc/nix";  fsType = "zfs"; };
  fileSystems."/var"  = { device = "emmc/var";  fsType = "zfs"; };
  fileSystems."/home" = { device = "emmc/home"; fsType = "zfs"; };

  services.zfs.trim.enable = true;  # the eMMC supports discard
}
```

`fsType = "zfs"` adds the zfs module and tools to the initrd. The boot image
grows by a few MB; it must stay below the 64 MiB `boot` partition (the
install hook refuses a larger image).

## Moving a running unit to a ZFS root

You cannot format the partition that the running system uses. Move the root
in two steps through a second disk (for example an SSD in the 2.5" bay with
a pool named `data`). At each step the unit boots a new boot image, and the
image before it stays the rollback target. No step needs hands at the unit.

Before you start:

- Make a backup ([backup.md](backup.md)), and a backup of your application
  data.
- The current boot must be **confirmed**: `/boot/cloudkey/pending` must not
  exist. If it exists, reboot first and wait for "boot CONFIRMED". The
  rollback target is the last image that was confirmed after a reboot.
- The second pool needs free space for the used part of the root (`df -h /`).
- Keep the unit on PoE power (on USB-C the bay disk gets no power).

### Step 1: the root on the second disk

1. Create the staging dataset:
   `zfs create -o mountpoint=legacy -o compression=lz4 data/stage-root`
2. Set `cloudkey.root = { fsType = "zfs"; zfsDataset = "data/stage-root"; }`
   (and `networking.hostId`). Deploy it with **`boot`**, not `switch`.
   This writes the new boot image to `boot` and marks it pending; the
   running system does not change.
3. Stop the services that write a lot (databases).
4. Copy the root, with the new system and the pending marker in it:
   ```sh
   mkdir -p /mnt/stage && mount -t zfs data/stage-root /mnt/stage
   rsync -aHAXx --numeric-ids / /mnt/stage/
   umount /mnt/stage
   ```
   `-x` stays on the root file system, so `/proc`, `/sys`, `/dev`, `/run`
   and other mounts are not copied (their empty directories are).
5. Reboot. Check: `findmnt /` shows `data/stage-root`, and
   `journalctl -u cloudkey-boot-confirm` shows "boot CONFIRMED".
   If the new boot fails, the previous image (the ext4 root) comes back by
   itself; p47 is still unchanged.

### Step 2: the root on the eMMC

1. Check that p47 is not in use: `findmnt /` shows `data/stage-root`.
2. Create the pool on p47 (this erases the old ext4 root):
   ```sh
   wipefs -a /dev/disk/by-partlabel/appdata
   zpool create -o ashift=12 -o autotrim=on \
     -O compression=lz4 -O atime=off -O xattr=sa -O acltype=posixacl \
     -O dnodesize=auto -O mountpoint=none \
     emmc /dev/disk/by-id/mmc-<name>-part47
   zfs create -o mountpoint=legacy emmc/root
   zfs create -o mountpoint=legacy -o compression=zstd emmc/nix
   zfs create -o mountpoint=legacy emmc/var
   zfs create -o mountpoint=legacy emmc/home
   zfs create -o refreservation=1G -o mountpoint=none emmc/reserved
   ```
   `emmc/reserved` keeps 1 GiB free, so a full pool can still be cleaned up
   (destroy the reservation to get the space back).
3. Set `zfsDataset = "emmc/root"` and the `fileSystems` entries above.
   Deploy with **`boot`**.
4. Stop the services that write a lot. Mount the new datasets and copy:
   ```sh
   mkdir -p /mnt/emmc && mount -t zfs emmc/root /mnt/emmc
   for d in nix var home; do mkdir -p /mnt/emmc/$d && mount -t zfs emmc/$d /mnt/emmc/$d; done
   rsync -aHAXx --numeric-ids / /mnt/emmc/
   umount -R /mnt/emmc
   ```
   The source (`data/stage-root`) is one dataset, so `-x` copies `/nix`
   and `/var` too; they land in the mounted target datasets.
5. Reboot. Check `findmnt /` (`emmc/root`), `zfs list`, and "boot CONFIRMED".
   If the boot fails, the previous image (the root on `data/stage-root`)
   comes back by itself.
6. After some days without problems: `zfs destroy -r data/stage-root`.

## Snapshots and backups

Each dataset can have its own snapshot policy (for example sanoid) and its
own `zfs send` target. `/nix` needs no backup: the system configuration
rebuilds it. Back up `/var` and `/home`, and `/` for `/etc` state such as
SSH host keys.
