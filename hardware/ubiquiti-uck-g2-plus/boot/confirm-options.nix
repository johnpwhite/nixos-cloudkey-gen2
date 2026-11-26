# Options for cloudkey-boot-confirm (see boot-confirm.sh).
{ config, lib, ... }:
let cfg = config.cloudkey.bootConfirm; in
{
  options.cloudkey.bootConfirm = {
    timeout = lib.mkOption {
      type = lib.types.ints.positive;
      default = 1200;
      description = "Seconds a pending boot may take to become healthy before the previous boot image is restored.";
    };
    forceUnhealthyForTest = lib.mkOption {
      type = lib.types.bool;
      default = false;
      description = "TEST ONLY (issue #9): every health check fails, so the rollback branch runs on hardware. Never set in production.";
    };
  };

  config = {
    systemd.services.cloudkey-boot-confirm.environment.CK_CONFIRM_TIMEOUT = toString cfg.timeout;
    environment.etc."cloudkey/force-unhealthy" = lib.mkIf cfg.forceUnhealthyForTest {
      text = "Test image: cloudkey-boot-confirm treats every boot as unhealthy.\n";
    };
  };
}
