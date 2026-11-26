# Contributing

Reports from other Cloud Key Gen2 / Gen2 Plus units are the most useful
contribution: hardware revision label, what booted, what did not, and logs.

- Open an issue with the output of `scripts/discovery/run-discovery.sh`
  **after** you remove serial numbers and MAC addresses (the raw output holds
  them).
- Changes that write to a device must say which partition they write, and
  never touch the bootloader stages (p1–p41) or the recovery partition (p43).
- Run `tests/unit/boot-confirm-test.sh`, `tests/backup/run-loop-test.sh` and,
  for kernel or initrd changes, `tests/emulation/run-test-initramfs.sh`.
- Keep the evidence words honest: "builds" is not "works on hardware".
