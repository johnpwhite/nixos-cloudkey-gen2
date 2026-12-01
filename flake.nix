{
  description = "nixos-cloudkey-gen2: NixOS and hardware enablement for the Ubiquiti UniFi Cloud Key Gen2 Plus";

  inputs = {
    # nixos-26.05, pinned by commit (see flake.lock).
    nixpkgs.url = "github:NixOS/nixpkgs/fa1373130d5a21c040a47c5dbe1913d59ed91808";
  };

  outputs = { self, nixpkgs }:
    let
      # Builds run on an x86_64-linux host: the kernel is cross-compiled; the
      # rest of the aarch64 system comes from the NixOS binary cache (enable
      # boot.binfmt.emulatedSystems = [ "aarch64-linux" ] on the build host).
      buildSystem = "x86_64-linux";
      pkgsBuild = nixpkgs.legacyPackages.${buildSystem};
      pkgsCross = import nixpkgs { localSystem = buildSystem; crossSystem = "aarch64-linux"; };

      hw = ./hardware/ubiquiti-uck-g2-plus;
      kernel = import (hw + "/kernel.nix") { inherit pkgsCross pkgsBuild; lts = true; };
      kernel_6_19 = import (hw + "/kernel.nix") { inherit pkgsCross pkgsBuild; };
      displayPackage = pkgsCross.rustPlatform.buildRustPackage {
        pname = "cloudkey-display";
        version = "0.1.0";
        src = ./hardware/ubiquiti-uck-g2-plus/display;
        cargoLock.lockFile = ./hardware/ubiquiti-uck-g2-plus/display/Cargo.lock;
        doCheck = false;
        meta = {
          description = "Small grayscale status display renderer";
          platforms = [ "aarch64-linux" ];
        };
      };
      bootimg = args: import (hw + "/boot/bootimg.nix") ({ inherit pkgsBuild; } // args);

      # First-boot probe: static busybox + dropbear, key-only SSH, dead-man
      # switch (docs/installation-guide.md, step 4).
      mkTestBootimg = { authorizedKeys, kernel ? self.packages.${buildSystem}.kernel }:
        bootimg {
          inherit kernel;
          initrd = import ./installer/test-initramfs { inherit pkgsCross pkgsBuild authorizedKeys; };
          name = "cloudkey-test-boot.img";
        };

      # First NixOS install: an ext4 root image for the "appdata" partition
      # (p47) and the matching boot image for "boot" (p42).
      mkInstallImages = nixosSystem:
        let top = nixosSystem.config.system.build.toplevel; in {
          rootfs = pkgsBuild.callPackage "${nixpkgs}/nixos/lib/make-ext4-fs.nix" {
            storePaths = [ top ];
            volumeLabel = "cloudkey-root";
            populateImageCommands = ''
              mkdir -p ./files/boot/cloudkey
              echo ${top} > ./files/boot/cloudkey/pending   # first boot must confirm itself
            '';
          };
          bootimg = bootimg {
            kernel = nixosSystem.config.cloudkey.kernel;
            initrd = "${top}/initrd";
            cmdline = "init=${top}/init ${builtins.concatStringsSep " " nixosSystem.config.boot.kernelParams}";
            name = "cloudkey-nixos-boot.img";
          };
        };
    in
    {
      nixosModules.cloudkey-gen2 = hw;
      nixosModules.default = { lib, ... }: {
        imports = [ hw ];
        cloudkey.kernel = lib.mkDefault kernel;
        cloudkey.linuxPackagesFor = lib.mkDefault pkgsCross.linuxPackagesFor;
        cloudkey.display.package = lib.mkDefault displayPackage;
      };

      lib = { inherit mkTestBootimg mkInstallImages; };

      packages.${buildSystem} = {
        inherit kernel kernel_6_19;
        cloudkey-display = displayPackage;
        default = kernel;
        kernel-config = kernel.configfile;
      };

      # Example system; replace the SSH key before you install it.
      nixosConfigurations.example = nixpkgs.lib.nixosSystem {
        modules = [ self.nixosModules.default ./examples/minimal/configuration.nix ];
      };
      # The same system with its root on ZFS (docs/zfs-root.md).
      nixosConfigurations.example-zfs-root = nixpkgs.lib.nixosSystem {
        modules = [ self.nixosModules.default ./examples/zfs-root/configuration.nix ];
      };
    };
}
