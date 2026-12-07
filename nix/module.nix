# NixOS module for niri-computer-use. `self` is this flake.
self:
{
  config,
  lib,
  pkgs,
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

  mcpInstall = pkgs.writeShellScript "niri-computer-use-mcp-install" ''
    PATH="/run/wrappers/bin:/etc/profiles/per-user/$USER/bin:$HOME/.nix-profile/bin:/run/current-system/sw/bin:$PATH"
    shell=$(${pkgs.getent}/bin/getent passwd "$USER" | cut -d: -f7)
    if [ -n "$shell" ] && login_path=$("$shell" -l -c 'printf %s "$PATH"' 2>/dev/null); then
      PATH="$login_path:$PATH"
    fi
    exec ${lib.getExe cfg.package} mcp install --client ${cfg.mcp.client} \
      --command /run/current-system/sw/bin/niri-computer-use
  '';

  recommendedNiriKdl = ''
    // Hide the floating Niri Computer Use control bar from screencasts and
    // screencopy captures while keeping it visible to the local operator.
    window-rule {
        match app-id="^niri-computer-use-overlay$"
        match app-id="^(niri-computer-use|ncu)$" title="^Niri Computer Use Overlay$"
        open-floating true
        open-focused false
        block-out-from "screencast"
        default-floating-position x=0 y=12 relative-to="top"
        focus-ring { off; }
        border { off; }
        shadow { off; }
    }
  '';

  recommendedNiriFlakeRule = {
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
in
{
  options.services.niri-computer-use = {
    enable = mkEnableOption "niri-computer-use daemon, control center, voice queue, and computer-use guard";

    package = mkOption {
      type = types.package;
      default = flakePackages.default;
      defaultText = literalExpression "niri-computer-use.packages.\${system}.default";
      description = "Package providing `niri-computer-use` and `ncu`.";
    };

    autostart = mkOption {
      type = types.bool;
      default = true;
      description = "Start the `niri-computer-use` tray daemon automatically in graphical user sessions.";
    };

    atspi = {
      enable = mkOption {
        type = types.bool;
        default = true;
        description = "Enable `at-spi2-core` (`org.a11y.Bus`) and Qt/GTK accessibility bridges for `niri` sessions.";
      };

      apparmor = mkOption {
        type = types.bool;
        default = true;
        description = "Extend AppArmor accessibility rules to allow AT-SPI2 P2P stream sockets when AppArmor is active.";
      };
    };

    virtualCamera = {
      enable = mkEnableOption "the v4l2loopback virtual camera device for niri-computer-use";

      videoNr = mkOption {
        type = types.ints.unsigned;
        default = 10;
        description = "Kernel `/dev/videoN` index reserved for the virtual camera.";
      };

      cardLabel = mkOption {
        type = types.str;
        default = "Niri Computer Use Camera";
        description = "V4L2 card name shown to browsers and video apps.";
      };

      addMcpUsersToVideoGroup = mkOption {
        type = types.bool;
        default = true;
        description = "Add `services.niri-computer-use.mcp.users` to the `video` group.";
      };
    };

    mcp = {
      users = mkOption {
        type = types.listOf types.str;
        default = [ ];
        example = [ "alice" ];
        description = "Users for whom `niri-computer-use mcp install` runs at login.";
      };

      client = mkOption {
        type = types.enum [
          "claude"
          "codex"
          "antigravity"
          "all"
        ];
        default = "all";
        description = "Coding agents to register the `niri-computer-use` MCP server with.";
      };
    };

    niri = {
      windowRuleKdl = mkOption {
        type = types.str;
        default = recommendedNiriKdl;
        readOnly = true;
        description = "Recommended KDL window-rule snippet for `niri` with `block-out-from \"screencast\"`.";
      };

      windowRuleSetting = mkOption {
        type = types.attrs;
        default = recommendedNiriFlakeRule;
        readOnly = true;
        description = "Recommended `niri-flake` `programs.niri.settings.window-rules` entry.";
      };
    };
  };

  config = mkMerge [
    (mkIf (cfg.enable || cfg.mcp.users != [ ]) {
      environment.systemPackages = [ cfg.package ];
    })

    (mkIf (cfg.enable && cfg.atspi.enable) {
      services.gnome.at-spi2-core.enable = lib.mkDefault true;
      environment.sessionVariables = {
        QT_LINUX_ACCESSIBILITY_ALWAYS_ON = lib.mkDefault "1";
        ACCESSIBILITY_ENABLED = lib.mkDefault "1";
      };
    })

    (mkIf (cfg.enable && cfg.atspi.enable && cfg.atspi.apparmor && config.security.apparmor.enable) {
      security.apparmor.includes."abstractions/dbus-accessibility-strict.d/niri-computer-use" = ''
        dbus (send, receive) bus=accessibility path=/org/a11y/atspi/** interface=org.a11y.atspi.*,
        dbus (send, receive) bus=accessibility path=/org/a11y/atspi/** interface=org.freedesktop.DBus.Properties,
        dbus (send, receive) bus=accessibility path=/org/a11y/atspi/** interface=org.freedesktop.DBus.Introspectable,
        unix (connect, receive, send, accept) type=stream peer=(addr="@/tmp/dbus-*"),
        unix (connect, receive, send, accept) type=stream peer=(addr="@/run/user/*/at-spi/*"),
      '';
    })

    (mkIf (cfg.enable && cfg.autostart) {
      systemd.user.services.niri-computer-use = {
        description = "Niri Computer Use control daemon and floating bar";
        wantedBy = [ "graphical-session.target" ];
        partOf = [ "graphical-session.target" ];
        after = [
          "graphical-session.target"
          "pipewire.service"
        ];
        serviceConfig = {
          ExecStart = "${lib.getExe cfg.package} gui --minimized";
          Restart = "on-failure";
          RestartSec = 2;
        };
      };
    })

    (mkIf cfg.virtualCamera.enable {
      boot.extraModulePackages = [ config.boot.kernelPackages.v4l2loopback ];
      boot.kernelModules = [ "v4l2loopback" ];
      boot.extraModprobeConfig = ''
        options v4l2loopback devices=1 video_nr=${toString cfg.virtualCamera.videoNr} exclusive_caps=1 card_label="${cfg.virtualCamera.cardLabel}"
      '';
      users.groups.video.members = mkIf cfg.virtualCamera.addMcpUsersToVideoGroup cfg.mcp.users;
    })

    (mkIf (cfg.mcp.users != [ ]) {
      systemd.user.services.niri-computer-use-mcp-install = {
        description = "Register the niri-computer-use MCP server with coding agents";
        wantedBy = [ "default.target" ];
        unitConfig.ConditionUser = map (name: "|${name}") cfg.mcp.users;
        serviceConfig = {
          Type = "oneshot";
          ExecStart = mcpInstall;
        };
      };
    })
  ];
}
