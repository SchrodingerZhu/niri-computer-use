# Packages and workspace checks built with nixpkgs' rustPlatform.
{
  lib,
  rustPlatform,
  pkg-config,
  makeWrapper,
  installShellFiles,
  clippy,
  cacert,
  libxkbcommon,
  wayland,
  vulkan-loader,
  libGL,
  hwdata,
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
    ];
  };

  runtimeTools = [
    python3Packages.edge-tts
    ffmpeg-headless
    pipewire
  ];

  # Loaded with dlopen by winit / wgpu at run time.
  runtimeLibs = [
    wayland
    libxkbcommon
    vulkan-loader
    libGL
  ];

  common = {
    inherit src;
    inherit (workspace.workspace.package) version;
    cargoLock.lockFile = ../Cargo.lock;
    nativeBuildInputs = [
      pkg-config
    ];
    buildInputs = [
      libxkbcommon
      wayland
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
        "ncu-cli"
        "-p"
        "ncu-panel"
      ];
      nativeBuildInputs = common.nativeBuildInputs ++ [
        makeWrapper
        installShellFiles
      ];

      env = {
        NCU_COMPILED_EDGE_TTS = "${python3Packages.edge-tts}/bin/edge-tts";
        NCU_COMPILED_FFMPEG = "${ffmpeg-headless}/bin/ffmpeg";
        NCU_COMPILED_PW_PLAY = "${pipewire}/bin/pw-play";
        NCU_PCI_IDS = "${hwdata}/share/hwdata/pci.ids";
      };

      postInstall = ''
        installShellCompletion --cmd ncu \
          --bash <($out/bin/ncu completions bash) \
          --fish <($out/bin/ncu completions fish) \
          --zsh <($out/bin/ncu completions zsh)

        ln -s $out/bin/ncu $out/bin/niri-computer-use

        install -Dm644 ${../crates/ncu-panel/assets/niri-computer-use.svg} \
          $out/share/icons/hicolor/scalable/apps/niri-computer-use.svg

        mkdir -p $out/share/applications
        cat > $out/share/applications/niri-computer-use.desktop <<EOF
        [Desktop Entry]
        Type=Application
        Name=Niri Computer Use
        Comment=Permission-gated computer use, AT-SPI inspection, virtual camera, and neural voice over MCP
        Exec=niri-computer-use-gui
        Icon=niri-computer-use
        Terminal=false
        Categories=Utility;AudioVideo;Development;
        StartupWMClass=niri-computer-use
        EOF
      '';

      postFixup = ''
        wrapProgram "$out/bin/niri-computer-use-gui" \
          --prefix PATH : "${lib.makeBinPath runtimeTools}" \
          --prefix LD_LIBRARY_PATH : "${lib.makeLibraryPath runtimeLibs}"
      '';

      meta = common.meta // {
        description = "Permission-gated Wayland computer use, AT-SPI inspection, virtual camera, and neural voice for niri over MCP";
        mainProgram = "ncu";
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
