# The kernel options. The flake's nixosModules.default sets them to the
# cross-built Linux 6.18 LTS kernel with the Cloud Key patch set, and to a
# cross-compiling package set for out-of-tree kernel modules (for example ZFS).
{ lib, pkgs, ... }:
{
  options.cloudkey.kernel = lib.mkOption {
    type = lib.types.package;
    description = ''
      Linux kernel for the Cloud Key Gen2 Plus, built by ./kernel.nix (it must
      carry passthru.dtsName and passthru.dtbs: the board DTB is built apart
      from the kernel). Set by nixosModules.default; override only to
      test another kernel line.
    '';
  };

  options.cloudkey.linuxPackagesFor = lib.mkOption {
    type = lib.types.functionTo lib.types.raw;
    default = pkgs.linuxPackagesFor;
    defaultText = lib.literalExpression "pkgs.linuxPackagesFor";
    description = ''
      Function that makes the kernel package set from cloudkey.kernel.
      nixosModules.default sets it to the cross-compiling
      pkgsCross.linuxPackagesFor, so out-of-tree modules (ZFS and others) are
      built with the same cross compiler as the kernel, not under emulation.
    '';
  };
}
