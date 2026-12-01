{ lib, rustPlatform }:

rustPlatform.buildRustPackage {
  pname = "cloudkey-display";
  version = "0.1.0";
  src = ./.;
  cargoLock.lockFile = ./Cargo.lock;
  meta = {
    description = "Small grayscale status display renderer";
    platforms = lib.platforms.linux;
  };
}
