#!/usr/bin/env bash
# ck-telnet-run.sh <host> <script-file> [timeout]  — runs ck-telnet-run.exp
# in a throw-away alpine container (the host does not need expect installed).
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
script=$(readlink -f "$2")
docker run --rm -i --network host -v "$here:/lib-ck:ro" -v "$script:/job.sh:ro" alpine:3.20 \
  sh -c 'apk add --no-cache expect busybox-extras >/dev/null 2>&1 && expect /lib-ck/ck-telnet-run.exp "$0" /job.sh "$1"' \
  "$1" "${3:-600}" | tr -d '\r' | sed -n '/@@OUT-BEGIN/,/@@OUT-END/{/@@OUT-/d;p}'
