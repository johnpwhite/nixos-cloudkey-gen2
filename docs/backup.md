# Backup

Make a verified image of the eMMC **before** you change anything.

## Where to keep it

- Two copies on two independent storage systems; at least one encrypted
  (for example a ZFS dataset with native encryption, or `age`).
- Never in a git repository: the images contain per-unit keys, calibration
  data, serial numbers and MAC addresses.
- Size: up to 32 GB raw; empty space compresses well.

## Make the backup (recovery mode, preferred)

Enter recovery mode (installation guide, step 1). Nothing is mounted there, so
every image is consistent.

```sh
scripts/backup/ck-backup-recovery.sh <cloudkey-ip> <backup-host> /path/on/backup-host
```

Read-only on the device. It images every partition up to 256 MiB, the 64 KiB
SPI flash and the whole eMMC user area (both GPT copies and the large
partitions). It never touches `mmcblk0rpmb`. For each source the device
computes its own SHA-256 (read 1), then serves the data once with `nc`
(read 2); the backup host hashes what it received. Equal hashes = `verified`.
The backup host needs `nc`, `sha256sum` and SSH access; the device is
reached over telnet (helper: `scripts/lib/ck-telnet-run.sh`, runs `expect` in
a throw-away container).

The eMMC hardware boot areas (`mmcblk0boot0/1`, 4 MiB each) are only visible
to a mainline kernel. Image them once from the test probe or NixOS:
`ssh root@<ip> 'dd if=/dev/mmcblk0boot1 bs=1M' > boot1.img`.

From a running Linux with SSH, `scripts/backup/ck-backup.sh` does the same
over SSH; mounted read-write partitions are then marked `inconsistent-live`.

## Check it (offline, any time)

```sh
ssh <backup-host> 'bash -s <set-dir>' < scripts/backup/verify-backup.sh
```

Re-hashes every image against `manifest.json`, checks content markers (ELF
bootloaders, Android boot headers, GPT) and lists images that need an offline
re-capture. Then copy the set to the second location and check `SHA256SUMS`.

## Test without a device

`tests/backup/run-loop-test.sh` builds a fake eMMC on a loop device in a
short-lived container and runs the real backup and verify scripts against it,
including a corrupted-image case.
