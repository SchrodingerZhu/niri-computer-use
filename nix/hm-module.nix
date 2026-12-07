# Home Manager module for niri-computer-use. `self` is this flake.
self:
{
  config,
  lib,
  pkgs,
  options,
  ...
}:

let
  inherit (lib)
    literalExpression
    mkEnableOption
    mkIf
    mkMerge
    mkOption
    types
    ;

  cfg = config.services.niri-computer-use;
  flakePackages = self.packages.${pkgs.stdenv.hostPlatform.system};

  niriLayerRule = {
    matches = [ { namespace = "^niri-computer-use-overlay$"; } ];
    block-out-from = "screencast";
  };

  hasNiriFlakeSettings =
    options ? programs && options.programs ? niri && options.programs.niri ? settings;
in
{
  options.services.niri-computer-use = {
    enable = mkEnableOption "Niri Computer Use desktop daemon and layer-shell pill";

    package = mkOption {
      type = types.package;
      default = flakePackages.default;
      defaultText = literalExpression "niri-computer-use.packages.\${system}.default";
      description = "Package providing `ncu`, `niri-computer-use`, and `niri-computer-use-gui`.";
    };

    autostart = mkOption {
      type = types.bool;
      default = true;
      description = "Start `niri-computer-use-gui --minimized` in the graphical session.";
    };

    configureNiriLayerRules = mkOption {
      type = types.bool;
      default = true;
      description = "Append screencast-exclusion `layer-rules` for `niri-computer-use-overlay` when `niri-flake` is active.";
    };

    mcp = {
      enable = mkEnableOption "automatic registration of `niri-computer-use` with coding agents at login";

      client = mkOption {
        type = types.enum [
          "claude"
          "codex"
          "antigravity"
          "all"
        ];
        default = "all";
        description = "Coding agents to register the MCP server with.";
      };
    };

    niriLayerRule = mkOption {
      type = types.attrs;
      default = niriLayerRule;
      readOnly = true;
      description = "Exported `niri-flake` `layer-rules` entry for `niri-computer-use-overlay`.";
    };
  };

  config = mkMerge (
    [
      (mkIf cfg.enable {
        home.packages = [ cfg.package ];
      })

      (mkIf (cfg.enable && cfg.autostart) {
        systemd.user.services.niri-computer-use = {
          Unit = {
            Description = "Niri Computer Use control daemon and layer-shell pill";
            PartOf = [ "graphical-session.target" ];
            After = [
              "graphical-session.target"
              "pipewire.service"
            ];
          };
          Service = {
            ExecStart = "${cfg.package}/bin/niri-computer-use-gui --minimized";
            Restart = "on-failure";
            RestartSec = 2;
          };
          Install = {
            WantedBy = [ "graphical-session.target" ];
          };
        };
      })

      (mkIf (cfg.enable && cfg.mcp.enable) {
        systemd.user.services.niri-computer-use-mcp-install = {
          Unit = {
            Description = "Register niri-computer-use MCP server with coding agents";
          };
          Service = {
            Type = "oneshot";
            ExecStart = "${cfg.package}/bin/ncu mcp install --client ${cfg.mcp.client} --command ${cfg.package}/bin/ncu";
          };
          Install = {
            WantedBy = [ "default.target" ];
          };
        };
      })
    ]
    ++ lib.optional hasNiriFlakeSettings (
      mkIf (cfg.enable && cfg.configureNiriLayerRules) {
        programs.niri.settings.layer-rules = [ niriLayerRule ];
      }
    )
  );
}
