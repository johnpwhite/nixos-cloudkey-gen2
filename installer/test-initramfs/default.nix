# Test initramfs: static busybox + dropbear + init.sh (dead-man switch).
# Built from x86_64 with cross-compiled static binaries; no emulation needed.
{ pkgsCross, pkgsBuild, authorizedKeys }:
let
  busybox = pkgsCross.pkgsStatic.busybox;
  dropbear = pkgsCross.pkgsStatic.dropbear;
  applets = [
    "sh" "ash" "mount" "umount" "mkdir" "echo" "grep" "head" "tail" "cat" "dd" "sync"
    "sleep" "ip" "udhcpc" "chmod" "cp" "mv" "rm" "ln" "dmesg" "sed" "awk" "cut" "tr"
    "uname" "ls" "ps" "kill" "reboot" "poweroff" "df" "free" "top" "vi" "less" "hexdump"
    "od" "sha256sum" "md5sum" "find" "lsusb" "blkid" "nc" "wget" "tar" "gzip" "zcat"
    "date" "uptime" "touch" "wc" "sort" "uniq" "xargs" "devmem" "stat" "ping" "true" "false"
    "test" "[" "printf" "env" "id" "hostname" "sh" "lsmod" "modprobe" "insmod" "fdisk"
    "losetup" "mknod" "readlink" "realpath" "basename" "dirname" "seq" "expr" "which"
  ];
in
pkgsBuild.runCommand "cloudkey-test-initramfs.cpio.gz" {
  nativeBuildInputs = [ pkgsBuild.cpio pkgsBuild.gzip ];
} ''
  r=$PWD/root
  mkdir -p $r/{bin,sbin,etc,proc,sys,dev,run,tmp,root,var}
  cp ${busybox}/bin/busybox $r/bin/busybox
  for a in ${toString (map (a: "'${a}'") applets)}; do ln -sf busybox "$r/bin/$a"; done
  cp ${dropbear}/bin/dropbear $r/sbin/dropbear
  install -m 755 ${./init.sh} $r/init
  install -m 755 ${./udhcpc.script} $r/etc/udhcpc.script
  printf '%s\n' ${pkgsBuild.lib.escapeShellArgs authorizedKeys} > $r/etc/cloudkey_authorized_keys
  echo 'root:x:0:0:root:/root:/bin/sh' > $r/etc/passwd
  echo 'root:x:0:' > $r/etc/group
  echo '/bin/sh' > $r/etc/shells
  # mknod is not allowed in the sandbox; the kernel's devtmpfs provides /dev.
  (cd $r && find . -print0 | sort -z | cpio --null -o -H newc --reproducible --owner=0:0 2>/dev/null) \
    | gzip -9n > $out
''
