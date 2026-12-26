self:
{ config, lib, pkgs, ... }:
let
  package = self.packages.${pkgs.stdenv.hostPlatform.system}.default;
in {
  options.programs.disktree.enable =
    lib.mkEnableOption "disktree and its read-only disk scanner for members of wheel";

  config = lib.mkIf config.programs.disktree.enable {
    environment.systemPackages = [ package ];
    security.wrappers.disktree-scan = {
      source = "${package}/bin/disktree-scan";
      owner = "root";
      group = "wheel";
      permissions = "u+rx,g+x";
      capabilities = "cap_dac_read_search+ep";
    };
  };
}
