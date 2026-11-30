#!/bin/sh
# pin-previous.sh <boot-image> [<gc-root-link>]
# Keep the NixOS system that a saved boot image starts, so garbage collection
# cannot remove it (issue #8). The image's kernel command line holds
# init=<system>/init; without that system a rollback to the image fails in
# stage 1 and the unit ends in Ubiquiti recovery.
# Called by install-bootimg.sh after it saves previous.img, and by
# boot-confirm.sh at each boot (for an image saved before this script).
# It changes only the link; it never fails the caller (exit 0).
set -u
img=${1:?usage: pin-previous.sh <boot-image> [<gc-root-link>]}
link=${2:-/nix/var/nix/gcroots/cloudkey-previous-system}
log() { echo "pin-previous: $*"; }

[ -s "$img" ] || { log "no image $img; nothing to pin"; exit 0; }
# Android boot image v0: the command line is in the first 4 KiB header page.
init=$(head -c 4096 "$img" | tr -c '[:print:]' '\n' | grep -o 'init=/[^ ]*/init' | head -n 1)
[ -n "$init" ] || { log "no init= in $img; nothing to pin"; exit 0; }
system=${init#init=}
system=${system%/init}
if [ ! -e "$system" ]; then
    log "WARNING: $system is missing: a rollback to $img would fail in stage 1" >&2
    exit 0
fi
if [ "$(readlink "$link" 2>/dev/null)" = "$system" ]; then
    log "$link already points to $system"; exit 0
fi
mkdir -p "$(dirname "$link")"
ln -sfn "$system" "$link.tmp" && mv -fT "$link.tmp" "$link" \
    && log "$link -> $system" \
    || log "WARNING: could not write $link" >&2
exit 0
