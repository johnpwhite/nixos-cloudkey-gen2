# On-board peripherals beyond the boot path: the WCNSS (Bluetooth) firmware
# from the stock partition, Bluetooth, the front OLED as a text status display,
# the LP5562 front LEDs and the hardware watchdog. Device-tree side:
# device-tree/msm8953-ubiquiti-uck-g2-plus.dts; drivers: patches 0009-0010.
{ config, lib, pkgs, ... }:
let
  cfg = config.cloudkey;
  fwDir = "/var/lib/cloudkey-firmware";
  pathFor = with pkgs; [ coreutils util-linux gnugrep findutils diffutils ];
in
{
  options.cloudkey = {
    stockFirmware.enable = lib.mkOption {
      type = lib.types.bool;
      default = true;
      description = ''
        Copy the Qualcomm WCNSS firmware (wcnss.mdt, wcnss.b*,
        wlan/prima/WCNSS_qcom_wlan_nv.bin) from the device's own stock
        "rootfs" partition (read-only squashfs) to ${fwDir}, and start the
        WCNSS processor. The firmware is proprietary, so this repository does
        not ship it; each unit uses its own copy.
      '';
    };

    bluetooth.enable = lib.mkOption {
      type = lib.types.bool;
      default = false;
      description = ''
        Bluetooth on the WCNSS core (btqcomsmd) with BlueZ. The controller has
        no address of its own; it gets the Ethernet MAC address plus one.
      '';
    };

    display.enable = lib.mkOption {
      type = lib.types.bool;
      default = true;
      description = ''
        Use the front OLED (160x60) as a text console on tty1 (20 x 7
        characters) and show a status page: host name, address, uptime, load,
        CPU temperature, plus up to three lines from /run/cloudkey-display/extra.
      '';
    };

    leds = lib.mkOption {
      type = lib.types.attrsOf lib.types.str;
      default = { white = "default-on"; blue = "none"; };
      description = ''
        Trigger for each front LED (LP5562 channels "white" and "blue"), for
        example "default-on", "heartbeat", "timer" or "none". Other services
        can still write /sys/class/leds/<name>/brightness.
      '';
    };

    watchdog.enable = lib.mkOption {
      type = lib.types.bool;
      default = false;
      description = ''
        Arm the APSS hardware watchdog from systemd (30 s at run time, 10 min
        for a reboot). A hung kernel or a hung systemd then resets the unit.
      '';
    };
  };

  config = lib.mkMerge [
    (lib.mkIf cfg.stockFirmware.enable {
      # NixOS sets firmware_class.path to its own firmware folder at run time,
      # so a kernel parameter does not stick; the kernel also always searches
      # /lib/firmware, so that is linked here.
      systemd.tmpfiles.rules = [ "d ${fwDir} 0755 root root -" "L+ /lib/firmware - - - - ${fwDir}" ];
      systemd.services.cloudkey-stock-firmware = {
        description = "Copy WCNSS firmware from the stock rootfs partition (read-only)";
        wantedBy = [ "multi-user.target" ];
        after = [ "local-fs.target" ];
        serviceConfig = { Type = "oneshot"; RemainAfterExit = true; };
        path = pathFor;
        script = ''
          set -eu
          dev=""
          for p in /sys/block/mmcblk0/mmcblk0p*; do
            grep -qx PARTNAME=rootfs "$p/uevent" && dev=/dev/''${p##*/}
          done
          [ -n "$dev" ] || { echo "no stock rootfs partition; nothing to copy"; exit 0; }
          mnt=$(mktemp -d /run/cloudkey-stock.XXXXXX)
          mount -t squashfs -o ro "$dev" "$mnt"
          trap 'umount "$mnt"; rmdir "$mnt"' EXIT
          install -d -m 755 ${fwDir}/wlan/prima
          for f in "$mnt"/lib/firmware/wcnss.*; do
            [ -e "$f" ] || continue
            cmp -s "$f" ${fwDir}/''${f##*/} || install -m 644 "$f" ${fwDir}/
          done
          for f in "$mnt"/lib/firmware/wlan/prima/*; do
            [ -e "$f" ] || continue
            cmp -s "$f" ${fwDir}/wlan/prima/''${f##*/} || install -m 644 "$f" ${fwDir}/wlan/prima/
          done
          # The WCNSS remoteproc may have tried before the files were here.
          for r in /sys/class/remoteproc/remoteproc*; do
            [ -e "$r/firmware" ] || continue
            if grep -qx wcnss.mdt "$r/firmware" && grep -qxE "offline|crashed" "$r/state"; then
              echo start > "$r/state" || true
            fi
          done
        '';
      };
    })

    (lib.mkIf cfg.bluetooth.enable {
      hardware.bluetooth.enable = true;
      hardware.bluetooth.powerOnBoot = true;
      # systemd's own rules give hci0 a device unit; also pull the address
      # service in each time it appears.
      services.udev.extraRules = ''
        ACTION=="add", SUBSYSTEM=="bluetooth", KERNEL=="hci0", ENV{SYSTEMD_WANTS}+="cloudkey-bt-address.service"
      '';
      systemd.services.cloudkey-bt-address = {
        description = "Give the WCNSS Bluetooth controller an address";
        # Runs at boot and again each time hci0 appears (WCNSS restart, driver
        # reload): the controller forgets its address then.
        wantedBy = [ "bluetooth.target" ];
        bindsTo = [ "sys-subsystem-bluetooth-devices-hci0.device" ];
        after = [ "bluetooth.service" "cloudkey-stock-firmware.service" "sys-subsystem-bluetooth-devices-hci0.device" ];
        requires = [ "bluetooth.service" ];
        serviceConfig = { Type = "oneshot"; RemainAfterExit = true; };
        path = [ pkgs.bluez pkgs.coreutils pkgs.gawk ];
        script = ''
          set -eu
          for i in $(seq 60); do [ -e /sys/class/bluetooth/hci0 ] && break; sleep 1; done
          [ -e /sys/class/bluetooth/hci0 ] || { echo "no hci0"; exit 1; }
          iface=$(ls /sys/class/net | grep -E "^en" | sort | head -1)
          [ -n "$iface" ] || { echo "no Ethernet interface for the address"; exit 1; }
          mac=$(cat /sys/class/net/$iface/address)
          addr=$(echo "$mac" | awk -F: '{ v=strtonum("0x"$6)+1; printf "%s:%s:%s:%s:%s:%02x", $1,$2,$3,$4,$5, v%256 }')
          # hci0 appears before its setup ends; until then the management
          # interface answers "Invalid Index". Retry for up to 30 s.
          for i in $(seq 30); do
            btmgmt -i hci0 power off >/dev/null 2>&1 || true
            out=$(btmgmt -i hci0 public-addr "$addr" 2>&1) || true
            echo "$out" | grep -q "Invalid Index" || break
            sleep 1
          done
          echo "$out"
          if echo "$out" | grep -qi "failed"; then exit 1; fi
          # Setting the address re-registers the controller for a moment.
          for i in $(seq 10); do
            btmgmt -i hci0 power on 2>&1 | grep -q "Invalid Index" || break
            sleep 1
          done
        '';
      };
    })

    (lib.mkIf cfg.display.enable {
      boot.kernelParams = [ "fbcon=font:VGA8x8" "logo.nologo" "vt.global_cursor_default=0" ];
      # tty1 belongs to the status page, not to a login prompt.
      systemd.services."getty@tty1".enable = false;
      systemd.services."autovt@tty1".enable = false;
      systemd.services.cloudkey-display = {
        description = "Status page on the front OLED (tty1)";
        wantedBy = [ "multi-user.target" ];
        path = with pkgs; [ coreutils iproute2 gawk procps hostname ];
        serviceConfig.Restart = "always";
        script = ''
          tty=/dev/tty1
          extra=/run/cloudkey-display/extra
          mkdir -p /run/cloudkey-display
          while true; do
            if [ -e /dev/fb0 ]; then
              ip4=$(ip -4 -o addr show scope global | awk '{ sub("/.*", "", $4); print $4; exit }')
              up=$(awk '{ d=int($1/86400); h=int($1%86400/3600); m=int($1%3600/60); printf "%dd %02d:%02d", d, h, m }' /proc/uptime)
              load=$(cut -d' ' -f1 /proc/loadavg)
              t=$(cat /sys/class/thermal/thermal_zone0/temp 2>/dev/null || echo 0)
              {
                printf '\033[H\033[2J'
                printf '%.20s\n' "$(hostname)"
                printf '%.20s\n' "''${ip4:-no address}"
                printf 'up %.17s\n' "$up"
                printf 'load %-5s %3sC\n' "$load" "$((t / 1000))"
                [ -r "$extra" ] && head -n 3 "$extra" | cut -c1-20
              } > "$tty" 2>/dev/null || true
            fi
            sleep 10
          done
        '';
      };
    })

    {
      services.udev.extraRules = lib.concatStrings (lib.mapAttrsToList (name: trigger: ''
        ACTION=="add", SUBSYSTEM=="leds", KERNEL=="${name}", ATTR{trigger}="${trigger}"
      '') cfg.leds);
    }

    (lib.mkIf cfg.watchdog.enable {
      systemd.settings.Manager = {
        RuntimeWatchdogSec = "30s";
        RebootWatchdogSec = "10min";
      };
    })
  ];
}
