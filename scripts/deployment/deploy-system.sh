#!/usr/bin/env bash
# deploy-system.sh — CHANGES THE DEVICE. Copy a built NixOS system to a
# Cloud Key that already runs NixOS, and activate it.
#
# Usage: deploy-system.sh <build-host> <system-store-path> <device-ip> <switch|boot>
#   switch : activate now and install the boot image (p42) for the next boot
#   boot   : install the boot image only; activate at the next reboot
#
# Steps: list the closure on the build host; ask the device which paths it
# lacks; stream only those (nix-store --export | --import, through this
# host); set the system profile; run switch-to-configuration. The boot-loader
# hook writes p42 and marks the boot pending; cloudkey-boot-confirm.service
# confirms it after the next reboot, or restores the previous image.
set -euo pipefail
build=${1:?build host}; sys=${2:?system store path}; dev=${3:?device ip}; action=${4:?switch|boot}
case "$action" in switch|boot) ;; *) echo "action must be switch or boot" >&2; exit 2 ;; esac
key=${CK_SSH_KEY:?set CK_SSH_KEY to the private key for root on the device}
D=(ssh -i "$key" -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR -o ConnectTimeout=60 -o ServerAliveInterval=15 "root@$dev")

"${D[@]}" 'test -e /etc/NIXOS' || { echo "$dev does not run NixOS" >&2; exit 3; }
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
ssh "$build" "nix-store -qR $sys" > "$work/closure"
"${D[@]}" 'xargs nix-store --check-validity --print-invalid 2>/dev/null || true' < "$work/closure" > "$work/missing"
echo "closure $(wc -l < "$work/closure") paths; device lacks $(wc -l < "$work/missing")"
if [ -s "$work/missing" ]; then
    # export in closure order so references arrive before their users
    grep -Fxf "$work/missing" "$work/closure" > "$work/ordered" || true
    ssh "$build" "nix-store --export $(tr '\n' ' ' < "$work/ordered")" | "${D[@]}" 'nix-store --import >/dev/null'
fi
"${D[@]}" "nix-store --check-validity $sys" || { echo "system path not valid on device" >&2; exit 4; }
"${D[@]}" "nix-env -p /nix/var/nix/profiles/system --set $sys && $sys/bin/switch-to-configuration $action"
echo "deployed $sys ($action)"
