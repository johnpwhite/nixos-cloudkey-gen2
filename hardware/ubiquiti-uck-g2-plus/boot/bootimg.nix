# Android boot image (header v0) for the stock Qualcomm LK ("aboot") on the
# Cloud Key Gen2 Plus. Layout as found on the device by jmewing/uckp-gen2 and
# matching the stock boot partition: page size 4096, base 0x80000000, kernel
# offset 0x8000, ramdisk offset 0x01000000, tags offset 0x100.
# Kernel payload: gzip(Image) with the DTB appended (aboot matches the DTB on
# qcom,msm-id = <304 0> and qcom,board-id = <250 0>).
{ pkgsBuild, kernel, initrd, cmdline ? "console=ttyMSM0,115200n8 earlycon loglevel=7", name ? "cloudkey-boot.img" }:
pkgsBuild.runCommand name {
  nativeBuildInputs = [ pkgsBuild.android-tools pkgsBuild.gzip ];
} ''
  # The board DTB is built apart from the kernel (kernel.nix `dtbs`).
  dtb=${kernel.dtbs}/qcom/${kernel.dtsName}.dtb
  [ -f "$dtb" ] || { echo "missing DTB $dtb"; exit 1; }
  gzip -9n -c ${kernel}/Image > Image.gz
  cat Image.gz "$dtb" > Image.gz-dtb
  mkbootimg --header_version 0 --pagesize 4096 --base 0x80000000 \
    --kernel_offset 0x00008000 --ramdisk_offset 0x01000000 --tags_offset 0x00000100 \
    --kernel Image.gz-dtb --ramdisk ${initrd} --cmdline "${cmdline}" --output $out
  [ "$(head -c 8 $out)" = "ANDROID!" ]
  size=$(stat -c %s $out)
  [ "$size" -le 67108864 ] || { echo "boot image $size bytes > 64 MiB partition"; exit 1; }
''
