# Recovery procedure

How to get a Cloud Key Gen2 Plus back to a known state. Read the whole page
before you start. Steps that change the device are marked **WRITE**.

## 1. Enter Ubiquiti recovery mode (always possible, needs hands)

1. Remove power (unplug the PoE cable).
2. Hold the reset button (small hole) with a paper clip.
3. Connect power while you hold it. Keep holding for about 10 seconds, until
   the LED loops.
4. The unit gets an address by DHCP. Without DHCP it uses 192.168.1.30.
5. Check: a browser shows "Ubiquiti Cloudkey Recovery" at `http://<ip>/`, and
   `telnet <ip>` accepts the login `root` / `ubnt`.

The recovery image (eMMC p43) is never written by this project, so this
always works while the bootloader stages (p3–p10, p40/p41) are intact. We
never write those either.

## 2. Get back to recovery without hands (from a running Linux on the unit)

**WRITE (p42):** copy the recovery image into the boot partition and reboot:

```sh
dd if=/dev/disk/by-partlabel/recovery of=/dev/disk/by-partlabel/boot bs=1M conv=fsync && sync && reboot -f
```

(In the busybox test image, find the partitions by name under
`/sys/block/mmcblk0/mmcblk0p*/uevent`.)
The automatic versions of this are in the test image's dead-man switch, the
NixOS stage-1 failure hook, and `cloudkey-boot-confirm.service`.

> **Before sections 3 to 5: remove any disk from the 2.5" bay** if it holds
> data you want to keep. Stock UniFi OS repartitions the bay disk when it
> boots; this destroyed a ZFS pool on unit 1 in November 2026. Restoring
> `appdata` (p47) also erases the NixOS root file system and everything on it.

## 3. Restore the stock UniFi OS boot image

From recovery mode (telnet), **WRITE (p42)**: stream the saved image
`images/41-mmcblk0p42-boot.img` (sha256 `782c50f7…ba39`) from the backup set
on your backup host to the device and `dd` it to `/dev/mmcblk0p42`. The transfer method
is the one in `scripts/backup/ck-backup-recovery.sh`, in reverse: the device
listens with `nc -l -p <port> > /tmp/boot.img`, the backup host sends the file, the
device checks the sha256 before `dd`. Then `reboot`.

## 4. Restore the stock application data (p47)

Needed only after NixOS was installed (it reuses p47). The whole-disk image
holds p47 at its GPT offset (start sector from `sgdisk -i 47` on the image).
**WRITE (p47):** cut it out on the backup host with `dd skip=<start> count=<sectors>`
and stream it to `/dev/mmcblk0p47` in recovery mode, then check its sha256.

## 5. Full stock restore (last resort)

Upload the official UniFi OS firmware `.bin` for UCK-G2-PLUS through the
recovery web page ("Choose firmware" / upload). This rewrites the system
partitions from Ubiquiti's own image. Per-unit data (keys, calibration) are
in the backup set if they were ever lost.

## What is not covered

- A kernel that hangs before userspace: only section 1 helps (needs hands).
- RPMB and the eFuses: never accessed, nothing to restore.
- Restore tested on unit 1 (November 2026): stock p42 and p47 written from
  the backup set in recovery mode, sha256 checked on the device, stock UniFi
  OS booted (on PoE power).
