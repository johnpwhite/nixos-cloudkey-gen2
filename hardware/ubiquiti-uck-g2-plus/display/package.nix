{ lib, rustPlatform }:

rustPlatform.buildRustPackage {
  pname = "cloudkey-display";
  version = "0.1.0";
  src = lib.cleanSourceWith {
    src = ./.;
    filter = path: type:
      builtins.baseNameOf path != "target" && lib.cleanSourceFilter path type;
  };
  cargoLock.lockFile = ./Cargo.lock;
  # cargo test runs in scripts/test-display.sh.
  doCheck = false;
  meta = {
    description = "Small grayscale status display renderer";
    platforms = lib.platforms.linux;
  };
}
