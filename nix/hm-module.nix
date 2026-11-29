# Home-manager module for Grain speech-to-text
#
# Provides a systemd user service for autostart.
# Usage: imports = [ grain.homeManagerModules.default ];
#        services.grain.enable = true;
{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.services.grain;
in
{
  options.services.grain = {
    enable = lib.mkEnableOption "Grain speech-to-text user service";

    package = lib.mkOption {
      type = lib.types.package;
      defaultText = lib.literalExpression "grain.packages.\${system}.grain";
      description = "The Grain package to use.";
    };
  };

  config = lib.mkIf cfg.enable {
    systemd.user.services.grain = {
      Unit = {
        Description = "Grain speech-to-text";
        After = [ "graphical-session.target" ];
        PartOf = [ "graphical-session.target" ];
      };
      Service = {
        ExecStart = "${cfg.package}/bin/grain";
        Restart = "on-failure";
        RestartSec = 5;
      };
      Install.WantedBy = [ "graphical-session.target" ];
    };
  };
}
