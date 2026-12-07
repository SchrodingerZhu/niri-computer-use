# Packages and workspace checks built with nixpkgs' rustPlatform.
{
  lib,
  rustPlatform,
  pkg-config,
  wrapGAppsHook3,
  clippy,
  cacert,
  glib-networking,
  gtk3,
  libayatana-appindicator,
  librsvg,
  libxkbcommon,
  openssl,
  webkitgtk_4_1,
  wayland,
  python3Packages,
  ffmpeg-headless,
  pipewire,
}:

let
  workspace = lib.importTOML ../Cargo.toml;

  src = lib.fileset.toSource {
    root = ../.;
    fileset = lib.fileset.unions [
      ../Cargo.toml
      ../Cargo.lock
      ../crates
      ../src-tauri
      ../ui
    ];
  };

  runtimeTools = [
    python3Packages.edge-tts
    ffmpeg-headless
    pipewire
  ];

  runtimeLibs = [
    libayatana-appindicator
    wayland
    libxkbcommon
  ];

  common = {
    inherit src;
    inherit (workspace.workspace.package) version;
    cargoLock.lockFile = ../Cargo.lock;
    nativeBuildInputs = [
      pkg-config
    ];
    buildInputs = [
      glib-networking
      gtk3
      libayatana-appindicator
      librsvg
      libxkbcommon
      openssl
      wayland
      webkitgtk_4_1
    ];
    doCheck = false;
    meta = {
      homepage = workspace.workspace.package.repository;
      license = with lib.licenses; [
        asl20
        mit
      ];
      platforms = lib.platforms.linux;
    };
  };

  niri-computer-use = rustPlatform.buildRustPackage (
    common
    // {
      pname = "niri-computer-use";
      cargoBuildFlags = [
        "-p"
        "niri-computer-use"
      ];
      nativeBuildInputs = common.nativeBuildInputs ++ [ wrapGAppsHook3 ];

      preFixup = ''
        gappsWrapperArgs+=(
          --prefix PATH : "${lib.makeBinPath runtimeTools}"
          --prefix LD_LIBRARY_PATH : "${lib.makeLibraryPath runtimeLibs}"
          --set-default GDK_BACKEND wayland
        )
      '';

      postInstall = ''
        ln -s $out/bin/niri-computer-use $out/bin/ncu

        install -Dm644 ${../src-tauri/icons/128x128.png} \
          $out/share/icons/hicolor/128x128/apps/niri-computer-use.png
        install -Dm644 ${../src-tauri/icons/32x32.png} \
          $out/share/icons/hicolor/32x32/apps/niri-computer-use.png

        mkdir -p $out/share/applications
        cat > $out/share/applications/niri-computer-use.desktop <<EOF
        [Desktop Entry]
        Type=Application
        Name=Niri Computer Use
        Comment=Permission-gated computer use, AT-SPI inspection, virtual camera, and neural voice over MCP
        Exec=niri-computer-use gui
        Icon=niri-computer-use
        Terminal=false
        Categories=Utility;AudioVideo;Development;
        StartupWMClass=niri-computer-use
        EOF
      '';

      meta = common.meta // {
        description = "Permission-gated Wayland computer use, AT-SPI inspection, virtual camera, and neural voice for niri over MCP";
        mainProgram = "niri-computer-use";
      };
    }
  );

  cargoCheck =
    name: tools: command:
    rustPlatform.buildRustPackage (
      common
      // {
        pname = "niri-computer-use-${name}";
        nativeBuildInputs = common.nativeBuildInputs ++ tools;
        auditable = false;
        buildPhase = ''
          runHook preBuild
          ${command}
          runHook postBuild
        '';
        installPhase = "touch $out";
      }
    );
in
{
  inherit niri-computer-use;
  checks = {
    clippy = cargoCheck "clippy" [ clippy ] ''
      cargo clippy --offline --workspace --all-targets -- -D warnings
    '';
    tests = cargoCheck "tests" [ cacert ] ''
      cargo test --offline --workspace
    '';
  };
}
