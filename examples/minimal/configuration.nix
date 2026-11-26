# Minimal headless Cloud Key Gen2 Plus: SSH with a key, DHCP, firewall.
# Start here and add your own services.
{ lib, pkgs, ... }:
{
  networking.hostName = "cloudkey";
  networking.useDHCP = true;
  networking.firewall.enable = true;
  networking.nftables.enable = true;   # the kernel has no xt_* matches for iptables-nft

  services.openssh = {
    enable = true;
    settings = {
      PasswordAuthentication = false;
      KbdInteractiveAuthentication = false;
      PermitRootLogin = "prohibit-password";
    };
  };
  # REPLACE with your own public key before you build install images.
  users.users.root.openssh.authorizedKeys.keys = [
    "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIReplaceThisWithYourOwnPublicKey000000000 replace-me"
  ];

  # 2.8 GB usable RAM: compressed swap in RAM as a buffer.
  zramSwap = { enable = true; memoryPercent = 25; };
  services.journald.extraConfig = "SystemMaxUse=200M";

  documentation.enable = false;
  environment.defaultPackages = lib.mkForce [ ];
  environment.systemPackages = with pkgs; [ htop lm_sensors usbutils iproute2 ethtool ];

  nix.settings.experimental-features = [ "nix-command" "flakes" ];
  system.stateVersion = "26.05";
}
