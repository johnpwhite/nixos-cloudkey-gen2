# The kernel option. The flake's nixosModules.default sets it to the
# cross-built Linux 6.18 LTS kernel with the Cloud Key patch set.
{ lib, ... }:
{
  options.cloudkey.kernel = lib.mkOption {
    type = lib.types.package;
    description = ''
      Linux kernel for the Cloud Key Gen2 Plus, built by ./kernel.nix (it must
      carry passthru.dtsName). Set by nixosModules.default; override only to
      test another kernel line.
    '';
  };
}
