{
  description = "Permission-gated Wayland screen capture, AT-SPI accessibility, input synthesis, virtual camera, and tuned neural voice for niri over MCP";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
  };

  outputs =
    { self, nixpkgs }:
    let
      systems = [
        "x86_64-linux"
        "aarch64-linux"
      ];
      forAllSystems = f: nixpkgs.lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});
    in
    {
      packages = forAllSystems (
        pkgs:
        let
          built = pkgs.callPackage ./nix/package.nix { };
        in
        {
          inherit (built) niri-computer-use;
          ncu = built.niri-computer-use;
          default = built.niri-computer-use;
        }
      );

      apps = forAllSystems (
        pkgs:
        let
          pkg = self.packages.${pkgs.stdenv.hostPlatform.system}.default;
        in
        {
          default = {
            type = "app";
            program = "${pkg}/bin/ncu";
            meta.description = "Pure-Rust ncu CLI and stdio MCP server for niri-computer-use";
          };
          gui = {
            type = "app";
            program = "${pkg}/bin/niri-computer-use-gui";
            meta.description = "Tauri v2 Material 3 Control Center and layer-shell overlay pill";
          };
        }
      );

      checks = forAllSystems (
        pkgs:
        let
          built = pkgs.callPackage ./nix/package.nix { };
        in
        built.checks
        // {
          package = built.niri-computer-use;
          fmt =
            pkgs.runCommand "ncu-fmt"
              {
                nativeBuildInputs = [ pkgs.rustfmt ];
              }
              ''
                cd ${./.}
                find crates src-tauri -name '*.rs' -print0 | xargs -0 rustfmt --check --edition 2024
                touch $out
              '';
        }
      );

      devShells = forAllSystems (
        pkgs:
        let
          built = pkgs.callPackage ./nix/package.nix { };
        in
        {
          default = pkgs.mkShell {
            inputsFrom = [ built.niri-computer-use ];
            packages = with pkgs; [
              rustc
              cargo
              clippy
              rustfmt
              rust-analyzer
              pkg-config
              python3Packages.edge-tts
              ffmpeg-headless
              pipewire
              wayland-utils
              libxkbcommon
              gtk-layer-shell
            ];
            LD_LIBRARY_PATH = pkgs.lib.makeLibraryPath [
              pkgs.gtk-layer-shell
              pkgs.libayatana-appindicator
              pkgs.wayland
              pkgs.libxkbcommon
              pkgs.gtk3
              pkgs.webkitgtk_4_1
            ];
          };
        }
      );

      nixosModules = {
        niri-computer-use = import ./nix/module.nix self;
        default = self.nixosModules.niri-computer-use;
      };

      homeManagerModules = {
        niri-computer-use = import ./nix/hm-module.nix self;
        default = self.homeManagerModules.niri-computer-use;
      };
    };
}
