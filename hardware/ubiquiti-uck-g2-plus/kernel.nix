# Linux kernel for the Cloud Key Gen2 Plus.
#
# Stage 1 ("reproduce"): upstream Linux v6.19 + the Cloud Key device tree +
# one clock patch, with the config that booted on this hardware for
# jmewing/uckp-gen2 plus our overrides (cloudkey-overrides.config).
# Cross-compiled on x86_64 (fast); the output runs on aarch64.
#
# lts = true (issue #5): the same patch set on nixpkgs' Linux 6.18 LTS source
# (version and tarball pinned by the flake's nixpkgs revision).
{ pkgsCross,   # nixpkgs for localSystem x86_64-linux, crossSystem aarch64-linux
  pkgsBuild,   # nixpkgs for x86_64-linux (build tools)
  lts ? false,
}:
let
  version = if lts then pkgsCross.linux_6_18.version else "6.19.0";
  src = if lts then pkgsCross.linux_6_18.src else pkgsBuild.fetchurl {
    url = "https://cdn.kernel.org/pub/linux/kernel/v6.x/linux-6.19.tar.xz";
    hash = "sha256-MDB5qCULjzgfgrA/kEY9EqyY1PaxSbdh6nWvEyNSE1c=";
  };
  dtsName = "msm8953-ubiquiti-uck-g2-plus";

  # Add our DTS and the clock patch to the source tree.
  patchedSrc = pkgsBuild.runCommand "linux-${version}-cloudkey-src" { } ''
    mkdir src && tar -C src --strip-components=1 -xf ${src}
    cd src
    patch -p1 < ${./patches/0001-clk-qcom-gcc-msm8953-usb3-pipe-clk-parent.patch}
    cp ${./device-tree + "/${dtsName}.dts"} arch/arm64/boot/dts/qcom/${dtsName}.dts
    echo 'dtb-$(CONFIG_ARCH_QCOM) += ${dtsName}.dtb' >> arch/arm64/boot/dts/qcom/Makefile
    cd .. && mv src $out
  '';

  cc = pkgsCross.stdenv.cc;
  # Full .config: base + overrides, resolved by olddefconfig with the real
  # cross compiler (Kconfig probes compiler features).
  configfile = pkgsBuild.stdenv.mkDerivation {
    name = "linux-${version}-cloudkey-config";
    src = patchedSrc;
    nativeBuildInputs = with pkgsBuild; [ flex bison bc perl gnumake ] ++ [ cc ];
    dontConfigure = true;
    buildPhase = ''
      cat ${./kernel-config/uck-6.19-base.config} ${./kernel-config/cloudkey-overrides.config} \
        | sed 's/^\(CONFIG_[A-Z0-9_]*\)=n$/# \1 is not set/' > .config
      make ARCH=arm64 CROSS_COMPILE=${cc.targetPrefix} olddefconfig
      # Fail if an override did not survive olddefconfig.
      grep -E '^CONFIG_' ${./kernel-config/cloudkey-overrides.config} | grep -v '=n$' | while read -r l; do
        grep -qxF "$l" .config || { echo "override lost: $l"; exit 1; }
      done
    '';
    installPhase = "cp .config $out";
  };
in
(pkgsCross.linuxManualConfig {
  inherit version configfile;
  src = patchedSrc;
  modDirVersion = "${version}-cloudkey";
  allowImportFromDerivation = true;   # NixOS reads the real .config
}).overrideAttrs (old: {
  passthru = (old.passthru or { }) // { inherit dtsName configfile; };
})
