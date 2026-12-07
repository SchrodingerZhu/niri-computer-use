# niri-computer-use

`niri-computer-use` (`ncu`) is a permission-gated Model Context Protocol (MCP) server, Tauri v2 Material Design 3 Expressive control bar, and tuned neural voice engine for Wayland desktops running `niri`.

## Capabilities

- **Permission-Gated Computer Use**: Every screen, AT-SPI, input, and virtual camera tool defaults to `Stopped` (denied). Coding agents call `request_computer_use` and wait for the local operator to click **Allow** or **Deny**.
- **Zoom-Style Floating Top Control Pill**: An undecorated transparent Wayland overlay (`app_id = "niri-computer-use-overlay"`) displays a live countdown timer, granular capability toggles, and one-click **Pause**, **Resume**, and **Stop** controls.
- **Granular Capability Switches & Window Pinning**:
  - **Screen Capture** (`zwlr_screencopy_manager_v1` 1:1 logical PNG screenshots)
  - **AT-SPI Accessibility** (`odilia-app/atspi` with P2P direct peer sockets enabled, automatic D-Bus broker fallback, NixOS AppArmor accessibility rules, bounded node budget, per-call timeouts, and `ActionProxy`-first invocation)
  - **Input Synthesis** (`zwlr_virtual_pointer_manager_v1`, `zwp_virtual_keyboard_manager_v1` with dynamic Unicode XKB slots, and `$NIRI_SOCKET` window actions, rejecting coordinates inside `niri-computer-use` windows plus a 12px margin)
  - **Virtual Camera** (`v4l2loopback` video feed that switches immediately to a Material 3 "SESSION PAUSED" slate when paused)
  - **Window Pinning** (optional `niri` `window_id` filter restricting input, AT-SPI, and window actions to one target window)
- **Tuned Neural Voice Queue**: Synthesizes speech with `en-US-AriaNeural` at `-5%` rate, normalizes loudness with FFmpeg EBU R128 (`I=-13 LUFS`, `TP=-0.5 dBTP`, `LRA=7`), and plays sequentially over PipeWire (`pw-play`).

## Workspace Layout

- `crates/ncu-core`: Lease state machine, approval queue, audit ring buffer, DankMaterialShell Material You token loader, and Unix socket IPC (`$XDG_RUNTIME_DIR/niri-computer-use/daemon.sock`).
- `crates/ncu-voice`: Sequential neural TTS synthesis, loudness normalization, and PipeWire playback queue.
- `crates/ncu-wayland`: `$NIRI_SOCKET` IPC, `zwlr_screencopy_manager_v1` capture, virtual pointer/keyboard synthesis, `v4l2loopback` controller, and AppArmor-safe AT-SPI2 client.
- `crates/ncu-mcp`: `rmcp` stdio server and idempotent installer for Claude Code, Codex, and Antigravity.
- `src-tauri` & `ui`: Tauri v2 Material Design 3 Expressive Control Center, floating overlay bar, system tray, and CLI (`niri-computer-use` / `ncu`).

## Standalone Nix Flake

Build and run directly:

```sh
nix build .#niri-computer-use
./result/bin/niri-computer-use gui
```

Register with coding agents (`~/.claude.json`, `~/.codex/config.toml`, and `~/.gemini/config/mcp_config.json`):

```sh
niri-computer-use mcp install --client all
```

### NixOS Module (`nixosModules.default`)

```nix
{
  imports = [ inputs.niri-computer-use.nixosModules.default ];

  services.niri-computer-use = {
    enable = true;
    virtualCamera.enable = true;
    mcp = {
      users = [ "alice" ];
      client = "all";
    };
  };
}
```

### Home Manager Module (`homeManagerModules.default`)

```nix
{
  imports = [ inputs.niri-computer-use.homeManagerModules.default ];

  services.niri-computer-use = {
    enable = true;
    configureNiriWindowRules = true;
  };
}
```

## License

Dual-licensed under Apache-2.0 or MIT (`LICENSE-APACHE` and `LICENSE-MIT`).
