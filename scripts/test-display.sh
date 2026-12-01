#!/usr/bin/env bash
set -eu

repo_root="$(git -C "$(dirname "$0")/.." rev-parse --show-toplevel)"
cargo fmt --manifest-path "$repo_root/hardware/ubiquiti-uck-g2-plus/display/Cargo.toml" --all -- --check
cargo_manifest="$repo_root/hardware/ubiquiti-uck-g2-plus/display/Cargo.toml"
cargo test --manifest-path "$cargo_manifest" &
test_pid=$!
cargo clippy --manifest-path "$cargo_manifest" --all-targets -- -D warnings &
clippy_pid=$!
status=0
wait "$test_pid" || status=$?
wait "$clippy_pid" || status=$?
exit "$status"
