# On-board peripherals beyond the boot path: the WCNSS (Bluetooth) firmware
# from the stock partition, Bluetooth, the front OLED as a graphic status display,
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

    display = {
      enable = lib.mkOption {
        type = lib.types.bool;
        default = true;
        description = "Render graphic status pages on the front OLED.";
      };

      package = lib.mkOption {
        type = lib.types.package;
        default = pkgs.callPackage ./display/package.nix { };
        description = "Rust display renderer package.";
      };

      pages = lib.mkOption {
        type = lib.types.attrsOf (lib.types.submodule {
          options = {
            command = lib.mkOption {
              type = lib.types.str;
              description = "Command that prints one page as a JSON object.";
            };
            interval = lib.mkOption {
              type = lib.types.ints.positive;
              default = 10;
              description = "Seconds between plug-in runs.";
            };
            timeout = lib.mkOption {
              type = lib.types.ints.positive;
              default = 5;
              description = "Maximum run time for this plug-in in seconds.";
            };
          };
        });
        default = { };
        description = "Named plug-in commands that provide pages.";
      };

      rotateSeconds = lib.mkOption {
        type = lib.types.ints.positive;
        default = 8;
        description = "Seconds to show each normal page.";
      };

      fps = lib.mkOption {
        type = lib.types.ints.positive;
        default = 25;
        description = "Frames per second while a page has an active flow.";
      };

      night = {
        start = lib.mkOption {
          type = lib.types.str;
          default = "22:00";
          description = "Local time when night dimming starts, in HH:MM format.";
        };
        end = lib.mkOption {
          type = lib.types.str;
          default = "07:00";
          description = "Local time when night dimming ends, in HH:MM format.";
        };
        level = lib.mkOption {
          type = lib.types.float;
          default = 0.25;
          description = "Night brightness from 0.0 to 1.0.";
        };
        blank = lib.mkOption {
          type = lib.types.bool;
          default = false;
          description = "Turn the display off during the night period.";
        };
      };

      dayLevel = lib.mkOption {
        type = lib.types.float;
        default = 1.0;
        description = "Day brightness from 0.0 to 1.0.";
      };

      fontPath = lib.mkOption {
        type = lib.types.nullOr lib.types.path;
        default = null;
        description = "Optional TrueType or OpenType font file. The default uses the bundled Aileron font.";
      };

      address = lib.mkOption {
        type = lib.types.nullOr lib.types.str;
        default = null;
        example = "192.0.2.10";
        description = ''
          Text for the "IP" item of the system page. The default shows the
          first global IPv4 address with a network prefix (not a /32 alias).
        '';
      };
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
      # The renderer owns /dev/fb0: it puts tty1 in graphics mode (KDSETMODE),
      # so the console draws no text over the pages. The small font keeps
      # boot messages readable before the service starts.
      systemd.services."getty@tty1".enable = false;
      systemd.services."autovt@tty1".enable = false;
      systemd.tmpfiles.rules = [
        "d /run/cloudkey-display 0755 root root -"
        "d /run/cloudkey-display/pages 0755 root root -"
      ];
      systemd.services.cloudkey-display = {
        description = "Graphic status pages on the front OLED";
        wantedBy = [ "multi-user.target" ];
        environment = {
          CLOUDKEY_DISPLAY_PAGES = builtins.toJSON cfg.display.pages;
          CLOUDKEY_DISPLAY_ROTATE_SECONDS = toString cfg.display.rotateSeconds;
          CLOUDKEY_DISPLAY_NIGHT = builtins.toJSON cfg.display.night;
          CLOUDKEY_DISPLAY_DAY_LEVEL = toString cfg.display.dayLevel;
          CLOUDKEY_DISPLAY_FPS = toString cfg.display.fps;
        } // lib.optionalAttrs (cfg.display.fontPath != null) {
          CLOUDKEY_DISPLAY_FONT = toString cfg.display.fontPath;
        } // lib.optionalAttrs (cfg.display.address != null) {
          CLOUDKEY_DISPLAY_ADDRESS = cfg.display.address;
        };
        path = [ pkgs.iproute2 ];   # `ip -j addr` for the system page address
        serviceConfig = {
          Type = "simple";
          ExecStart = "${cfg.display.package}/bin/cloudkey-display";
          Restart = "always";
          # Wait longer than 1 s after a crash, and never give up.
          RestartSec = 10;
        };
        unitConfig.StartLimitIntervalSec = 0;
      };
      assertions = [
        {
          assertion = cfg.display.dayLevel >= 0.0 && cfg.display.dayLevel <= 1.0;
          message = "cloudkey.display.dayLevel must be between 0.0 and 1.0.";
        }
        {
          assertion = cfg.display.night.level >= 0.0 && cfg.display.night.level <= 1.0;
          message = "cloudkey.display.night.level must be between 0.0 and 1.0.";
        }
        {
          assertion = cfg.display.fps <= 239;
          message = "cloudkey.display.fps must be between 1 and 239.";
        }
        {
          assertion = builtins.match "([01][0-9]|2[0-3]):[0-5][0-9]" cfg.display.night.start != null;
          message = "cloudkey.display.night.start must use HH:MM local time.";
        }
        {
          assertion = builtins.match "([01][0-9]|2[0-3]):[0-5][0-9]" cfg.display.night.end != null;
          message = "cloudkey.display.night.end must use HH:MM local time.";
        }
      ];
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
