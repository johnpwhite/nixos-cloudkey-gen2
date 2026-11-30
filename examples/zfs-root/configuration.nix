# The minimal system with its root on ZFS (docs/zfs-root.md).
# The pool "ckroot" and the dataset "ckroot/root" must exist before the
# first boot of this system; the emulation test makes them on a test disk.
{ ... }:
{
  imports = [ ../minimal/configuration.nix ];

  cloudkey.root = {
    fsType = "zfs";
    zfsDataset = "ckroot/root";
  };
  # Any 8 hex digits, unique on your network; ZFS records it in the pool.
  networking.hostId = "8425e349";
  boot.kernelParams = [ "zfs.zfs_arc_max=268435456" ];   # 256 MiB cache on a 3 GB unit
}
