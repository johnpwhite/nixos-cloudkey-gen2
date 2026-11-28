# CPU frequency scaling (device-tree/msm8953-cpufreq.dtsi, patches 0002-0007, 0011, 0012).
#
# The three drivers are modules. With cloudkey.cpufreq.enable (default true,
# tested on unit 1: 652.8-1804.8 MHz with the 855 mV floor) they load at boot.
# While the option is false they do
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
    default = true;
    description = ''
      Load the CPU frequency scaling drivers at boot. When false
      they are blacklisted, so they load only with a manual modprobe.
    '';
  };

  options.cloudkey.cpufreq.minMicrovolts = lib.mkOption {
    type = lib.types.ints.unsigned;
    default = 855000;
    description = ''
      Lowest CPU rail voltage (cpr4pd min_uv, patch 0012). 855 mV is one
      regulator step above the 850 mV APM threshold, so the memory arrays
      stay on the CPU rail and mem-acc matches. Unit 1 resets
      within seconds at any step whose fused voltage is below the 850 mV APM
      threshold, and is stable at 1804.8 MHz / 850 mV under full load. 0 uses
      the fused voltages.
    '';
  };

  config = {
    boot.blacklistedKernelModules = lib.mkIf (!cfg.enable) modules;
    boot.kernelModules = lib.mkIf cfg.enable modules;
    # Load order matters: the APCS clock controller and the cpufreq driver
    # need the CPR power domain already bound, or they give up at boot.
    boot.extraModprobeConfig = ''
      softdep apcs-msm8953 pre: cpr4pd
      softdep qcom-cpufreq-nvmem pre: cpr4pd apcs-msm8953
    '' + lib.optionalString (cfg.minMicrovolts > 0) ''
      options cpr4pd min_uv=${toString cfg.minMicrovolts}
    '';
  };
}
