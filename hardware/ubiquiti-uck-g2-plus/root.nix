# Root file system on the "appdata" partition (p47): ext4 (default) or ZFS.
#
# ext4: the install images from lib.mkInstallImages; nothing else to do.
# zfs:  a pool on p47 (or on any disk the initrd can see) holds the root
#       dataset. Stage 1 loads the zfs module and imports the pool. You get
#       compression, datasets that you snapshot and send one by one, and
#       checksums. Move an existing ext4 install with docs/zfs-root.md.
#
# The rollback layers do not depend on the root file system: the stage-1
# failure hook and cloudkey-boot-confirm write raw images to the boot
# partition. A failed pool import is a stage-1 failure, so the unit goes
# to Ubiquiti recovery as before. Ubiquiti's partitions are never touched.
{ config, lib, ... }:
let
  cfg = config.cloudkey.root;
  zfs = cfg.fsType == "zfs";
in
{
  options.cloudkey.root = {
    fsType = lib.mkOption {
      type = lib.types.enum [ "ext4" "zfs" ];
      default = "ext4";
      description = ''
        File system of the root. "ext4": partition "appdata" (p47), as made
        by the install images. "zfs": the dataset in cloudkey.root.zfsDataset;
        create the pool first (docs/zfs-root.md). Set networking.hostId.
      '';
    };
    zfsDataset = lib.mkOption {
      type = lib.types.str;
      default = "rpool/root";
      example = "emmc/root";
      description = "ZFS dataset mounted as / when fsType is \"zfs\" (mountpoint=legacy).";
    };
  };

  config = lib.mkMerge [
    (lib.mkIf (!zfs) {
      fileSystems."/" = {
        device = "/dev/disk/by-partlabel/appdata";
        fsType = "ext4";
        autoResize = true;
      };
    })
    (lib.mkIf zfs {
      fileSystems."/" = {
        device = cfg.zfsDataset;
        fsType = "zfs";
      };
      boot.supportedFilesystems.zfs = true;
      boot.initrd.supportedFilesystems.zfs = true;
      assertions = [{
        assertion = config.networking.hostId != null;
        message = "cloudkey.root.fsType = \"zfs\" needs networking.hostId (8 hex digits).";
      }];
    })
  ];
}
