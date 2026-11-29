# Lessons learnt

Project-specific gotchas. Each one cost real time once.

## Device and boot

- **Recovery mode has telnet, not SSH** (root / ubnt). Its busybox shell stalls
  on long input lines and on its own `ESC[6n` cursor query. Never type a long
  script into it: `scripts/lib/ck-telnet-run.sh` starts a non-interactive
  `sh -s | cat`, stages the job in `/tmp` as a here-document, then runs it.
- **The tty input buffer is about 4 KB.** Text sent while a command runs can be
  lost. Stage the whole job first (above), then run it.
- **The recovery kernel (3.18) hides `mmcblk0boot0/1`.** Only a mainline
  kernel shows the eMMC hardware boot areas; back them up from there.
- **The stock aboot boots whatever valid Android image is in p42**, without a
  button. Copying p43 (recovery) into p42 is the hands-free way back to
  recovery mode.
- **Upstream mainline puts NIC and SATA on USB 2.** The SuperSpeed hub does
  not enumerate without patch 0008 and the DTS change in
  [hardware.md](hardware.md). With both, the link runs at 5000M.
- **No cpufreq upstream:** without patches 0002-0007, 0011 and 0012 the CPU
  stays at the bootloader clock, and SSH + gzip streams run at about 1 MB/s.
  Stream big images through RAM (`/tmp`) first when possible: eMMC writes
  45 MB/s from RAM.
- **The CPU resets at a voltage below 850 mV and at 2016 MHz** (unit 1). Keep
  the 855 mV floor and the 1804.8 MHz cap.
- **An SSH session that runs `reboot` hangs forever** unless it has
  `ServerAliveInterval`. Detach the reboot: `(sleep 2; reboot -f) &`.

## NixOS

- **`switch` restarts changed units**, so a boot-confirmation service ran
  during the switch and confirmed an unbooted image (issue #2). Such a unit
  needs `restartIfChanged = false` AND must compare the pending system with
  `/run/booted-system`.
- **iptables-nft needs `xt_*` match modules** the kernel does not have; use
  `networking.nftables.enable = true` (native rules).
- **`nix build --print-out-paths` prints every output** (man, doc). Select
  the main one before using it as a program path.

## Tooling

- **`pkill -f <pattern>` matches its own shell's command line** over SSH and
  kills the session. Use a bracket pattern: `pkill -f 'disk-[A][.]img'`.
- **Expect: a one-line `expect { "a" {} timeout {...} }` is ONE pattern.**
  Write the block over several lines.
- **The GitHub API rate limit** can block a flake input that names a
  branch. Pin nixpkgs to a commit SHA.
- **Unix socket paths max 108 bytes:** SSH ControlPath under the session
  scratch folder is too long; use `mktemp -u /tmp/ck-ssh.XXXXXX`.
- **A partition label can contain another name:** `rpmbak` contains `rpmb`.
  Match device names exactly, never by substring.
