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

  niriRule = {
    matches = [
      { app-id = "^niri-computer-use-overlay$"; }
      {
        app-id = "^(niri-computer-use|ncu)$";
        title = "^Niri Computer Use Overlay$";
      }
    ];
    open-floating = true;
    open-focused = false;
    block-out-from = "screencast";
    default-floating-position = {
      x = 0;
      y = 12;
      relative-to = "top";
    };
    focus-ring.enable = false;
    border.enable = false;
    shadow.enable = false;
  };

  hasNiriFlakeSettings =
    options ? programs && options.programs ? niri && options.programs.niri ? settings;
in
{
  options.services.niri-computer-use = {
    enable = mkEnableOption "Niri Computer Use desktop daemon and floating bar";

    package = mkOption {
      type = types.package;
      default = flakePackages.default;
      defaultText = literalExpression "niri-computer-use.packages.\${system}.default";
      description = "Package providing `niri-computer-use` and `ncu`.";
    };

    autostart = mkOption {
      type = types.bool;
      default = true;
      description = "Start `niri-computer-use gui --minimized` in the graphical session.";
    };

    configureNiriWindowRules = mkOption {
      type = types.bool;
      default = true;
      description = "Append floating and screencast-exclusion window rules when `niri-flake` is active.";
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

    niriWindowRule = mkOption {
      type = types.attrs;
      default = niriRule;
      readOnly = true;
      description = "Exported `niri-flake` window-rule entry for `niri-computer-use-overlay`.";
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
            Description = "Niri Computer Use control daemon and floating bar";
            PartOf = [ "graphical-session.target" ];
            After = [
              "graphical-session.target"
              "pipewire.service"
            ];
          };
          Service = {
            ExecStart = "${lib.getExe cfg.package} gui --minimized";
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
            ExecStart = "${lib.getExe cfg.package} mcp install --client ${cfg.mcp.client} --command ${lib.getExe cfg.package}";
          };
          Install = {
            WantedBy = [ "default.target" ];
          };
        };
      })
    ]
    ++ lib.optional hasNiriFlakeSettings (
      mkIf (cfg.enable && cfg.configureNiriWindowRules) {
        programs.niri.settings.window-rules = [ niriRule ];
      }
    )
  );
}
