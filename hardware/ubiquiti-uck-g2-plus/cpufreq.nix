# CPU frequency scaling (device-tree/msm8953-cpufreq.dtsi, patches 0002-0006).
#
# The three drivers are modules. While cloudkey.cpufreq.enable is false they do
# not load by themselves; load them by hand to test:
#   modprobe cpr4pd; modprobe apcs-msm8953; modprobe qcom-cpufreq-nvmem
# A hang or a crash while they load then costs one power cycle, and the next
# boot is the same safe system. Set the option true only after that test.
{ config, lib, ... }:
let
  cfg = config.cloudkey.cpufreq;
  modules = [ "cpr4pd" "apcs-msm8953" "qcom-cpufreq-nvmem" ];
in
{
  options.cloudkey.cpufreq.enable = lib.mkOption {
    type = lib.types.bool;
    default = false;
    description = ''
      Load the CPU frequency scaling drivers at boot. When false (the default)
      they are blacklisted, so they load only with a manual modprobe.
    '';
  };

  config = {
    boot.blacklistedKernelModules = lib.mkIf (!cfg.enable) modules;
    boot.kernelModules = lib.mkIf cfg.enable modules;
  };
}
