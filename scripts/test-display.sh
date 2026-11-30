#!/usr/bin/env bash
set -eu

repo_root="$(git -C "$(dirname "$0")/.." rev-parse --show-toplevel)"
docker run --rm \
  -v "$repo_root:/w" \
  -w /w/hardware/ubiquiti-uck-g2-plus/display \
  python:3.12-slim \
  sh -c "pip install -q pillow pytest && python -m pytest -q"
