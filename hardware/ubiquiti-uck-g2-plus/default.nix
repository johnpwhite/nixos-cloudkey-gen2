# NixOS hardware module: Ubiquiti UniFi Cloud Key Gen2 Plus (UCK-G2-PLUS).
# Hardware enablement only; no application configuration lives here.
#
# Boot architecture (docs/adr/0002-boot-architecture.md):
#   stock LK "aboot" -> Android boot image in eMMC partition "boot" (p42)
#   -> NixOS stage 1 -> root file system on eMMC partition "appdata" (p47),
#      ext4 or a ZFS pool (root.nix).
# The stock recovery image (p43) is never written.
{ config, lib, pkgs, ... }:
let
  dtbName = "${config.cloudkey.kernel.dtsName}.dtb";
  # A real store script (not a path inside the flake source), so it is part of
  # the system closure on the device, and executable without sh on PATH (#9).
  pinPrevious = pkgs.writeShellScript "cloudkey-pin-previous" (builtins.readFile ./boot/pin-previous.sh);
  pathFor = with pkgs; [ coreutils gnugrep gawk gzip findutils abootimg util-linux iproute2 iputils systemd ];
  installHook = pkgs.writeShellScript "cloudkey-install-bootimg" ''
    export PATH=${lib.makeBinPath pathFor}
    exec ${pkgs.runtimeShell} ${pkgs.replaceVars ./boot/install-bootimg.sh { inherit dtbName; inherit (pkgs) runtimeShell; inherit pinPrevious; }} "$@"
  '';
in
{
  imports = [ ./root.nix ./boot/confirm-options.nix ./kernel-option.nix ./cpufreq.nix ./peripherals.nix ];

  boot.kernelPackages = config.cloudkey.linuxPackagesFor config.cloudkey.kernel;
  boot.kernelParams = [ "console=ttyMSM0,115200n8" "loglevel=4" ];

  # Everything the boot needs is built into the kernel; no initrd modules,
  # except zfs (out of tree) when the root is on ZFS (root.nix).
  boot.initrd.includeDefaultModules = false;
  boot.initrd.availableKernelModules = lib.mkForce [ ];
  boot.initrd.kernelModules = lib.mkForce
    (lib.optionals (config.cloudkey.root.fsType == "zfs") [ "zfs" ]);
  boot.initrd.systemd.enable = false;      # scripted stage 1 (preFailCommands)
  boot.initrd.compressor = "gzip";

  # Stage 1 cannot continue (for example the root fs is missing): put the
  # stock recovery image into the boot partition and reboot into recovery.
  boot.initrd.preFailCommands = ''
    echo "cloudkey: stage 1 failed; restoring recovery image to boot partition"
    rec=""; boot=""
    for p in /sys/block/mmcblk0/mmcblk0p*; do
      grep -qx PARTNAME=recovery $p/uevent && rec=/dev/''${p##*/}
      grep -qx PARTNAME=boot $p/uevent && boot=/dev/''${p##*/}
    done
    if [ -n "$rec" ] && [ -n "$boot" ] && [ "$(head -c 8 $rec)" = "ANDROID!" ]; then
      dd if=$rec of=$boot bs=1048576 conv=fsync && sync
      echo "cloudkey: recovery image copied; rebooting"
      sleep 3; reboot -f
    fi
  '';

  boot.loader.grub.enable = false;
  boot.loader.generic-extlinux-compatible.enable = false;
  boot.loader.external = {
    enable = true;
    installHook = installHook;
  };

  # Boot-level rollback (see boot/boot-confirm.sh).
  systemd.services.cloudkey-boot-confirm = {
    description = "Confirm a new boot image, or roll back to the previous one";
    wantedBy = [ "multi-user.target" ];
    after = [ "network-online.target" "sshd.service" ];
    wants = [ "network-online.target" ];
    environment.CK_PIN_PREVIOUS = "${pinPrevious}";
    path = pathFor;
    # Never run because of a "switch": the new image has not booted yet.
    restartIfChanged = false;
    stopIfChanged = false;
    serviceConfig = {
      Type = "simple";
      ExecStart = "${pkgs.runtimeShell} ${./boot/boot-confirm.sh}";
    };
  };

  # The first boot after an image install registers the store paths.
  boot.postBootCommands = ''
    if [ -f /nix-path-registration ]; then
      ${config.nix.package.out}/bin/nix-store --load-db < /nix-path-registration
      touch /etc/NIXOS
      ${config.nix.package.out}/bin/nix-env -p /nix/var/nix/profiles/system --set /run/current-system
      rm -f /nix-path-registration
    fi
  '';

  hardware.enableRedistributableFirmware = lib.mkDefault false;
  hardware.deviceTree.enable = true;
  # The board DTB is built apart from the kernel (kernel.nix `dtbs`), so a
  # device-tree change needs no kernel rebuild.
  hardware.deviceTree.package = lib.mkForce config.cloudkey.kernel.dtbs;
  nixpkgs.hostPlatform = "aarch64-linux";
}
