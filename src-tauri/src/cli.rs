//! Command-line parser and non-GUI subcommand handlers (`mcp`, `status`,
//! `start`, `pause`, `resume`, `stop`, `approve`, `deny`, `pin`, `speak`, `mute`).

use std::path::PathBuf;

use anyhow::bail;
use clap::{Parser, Subcommand, ValueEnum};
use ncu_core::{
    CapabilityPatch, DaemonSnapshot, IpcClient, IpcRequest, ResolveApprovalParams,
    SessionCapabilities, VoiceConfigPatch, VoiceStatus,
};
use ncu_mcp::{Clients, InstallOptions};
use uuid::Uuid;

use crate::daemon::{DaemonCore, bind_ipc_listener, cleanup_socket_file, serve_ipc_loop};

#[derive(Debug, Parser)]
#[command(
    name = "niri-computer-use",
    version,
    about = "Permission-gated Wayland computer use, AT-SPI inspection, virtual camera, and neural voice over MCP"
)]
pub struct Cli {
    /// Override the daemon Unix socket path.
    #[arg(long, global = true, env = "NCU_SOCKET")]
    pub socket: Option<PathBuf>,

    #[command(subcommand)]
    pub command: Option<Commands>,
}

#[derive(Debug, Subcommand)]
pub enum Commands {
    /// Start the Tauri v2 Material 3 Control Center, floating bar, and IPC daemon.
    Gui {
        /// Start hidden in the system tray until opened or an approval arrives.
        #[arg(long)]
        minimized: bool,
    },
    /// Start the IPC daemon without GTK windows.
    Headless,
    /// Run the stdio MCP server (or install MCP registrations for coding agents).
    Mcp {
        #[command(subcommand)]
        sub: Option<McpSubcommand>,
    },
    /// Print current session lease, capability switches, voice, and camera status.
    Status {
        #[arg(long)]
        json: bool,
    },
    /// Manually start an active computer-use session from the terminal.
    Start {
        /// Lease duration in minutes (0 = unlimited).
        #[arg(long, default_value_t = 15)]
        minutes: u64,
        #[arg(long)]
        no_capture: bool,
        #[arg(long)]
        no_atspi: bool,
        #[arg(long)]
        no_input: bool,
        #[arg(long)]
        virtual_cam: bool,
        #[arg(long)]
        pin_window: Option<u64>,
    },
    /// Pause the active session (freezes input/capture and activates the paused camera slate).
    Pause,
    /// Resume a paused session.
    Resume,
    /// Immediately revoke the active or paused session.
    Stop,
    /// Approve a pending `request_computer_use` prompt.
    Approve {
        #[arg(long)]
        id: Option<Uuid>,
        #[arg(long)]
        minutes: Option<u64>,
    },
    /// Deny a pending `request_computer_use` prompt.
    Deny {
        #[arg(long)]
        id: Option<Uuid>,
        #[arg(long)]
        note: Option<String>,
    },
    /// Pin (or `--clear` unpin) the active session to a single `niri` window ID.
    Pin {
        window_id: Option<u64>,
        #[arg(long)]
        clear: bool,
    },
    /// Synthesize and play speech through the tuned neural voice queue.
    Speak {
        text: String,
        #[arg(long)]
        interrupt: bool,
    },
    /// Mute, unmute, or toggle neural voice playback.
    Mute {
        #[arg(default_value = "toggle")]
        mode: MuteMode,
    },
}

#[derive(Debug, Subcommand)]
pub enum McpSubcommand {
    /// Serve MCP over stdio (default when `mcp` has no subcommand).
    Serve,
    /// Register `niri-computer-use` with Claude Code, Codex, and/or Antigravity.
    Install {
        #[arg(long, value_enum, default_value_t = Clients::All)]
        client: Clients,
        /// Explicit path to `niri-computer-use` recorded in agent configs.
        #[arg(long)]
        command: Option<PathBuf>,
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum MuteMode {
    On,
    Off,
    Toggle,
}

pub fn resolve_socket(cli_sock: Option<PathBuf>) -> PathBuf {
    cli_sock.unwrap_or_else(ncu_core::env::default_socket_path)
}

pub async fn run_cli_command(cmd: Commands, socket_path: PathBuf) -> anyhow::Result<()> {
    match cmd {
        Commands::Gui { .. } => bail!("`gui` must be launched from the main thread"),
        Commands::Headless => {
            let listener = bind_ipc_listener(&socket_path).await?;
            let core = DaemonCore::new(None);
            tracing::info!(socket = %socket_path.display(), "headless daemon listening");
            tokio::select! {
                () = serve_ipc_loop(listener, std::sync::Arc::clone(&core)) => {}
                _ = tokio::signal::ctrl_c() => {
                    tracing::info!("shutting down headless daemon");
                }
            }
            core.shutdown().await;
            cleanup_socket_file(&socket_path);
            Ok(())
        }
        Commands::Mcp { sub } => match sub.unwrap_or(McpSubcommand::Serve) {
            McpSubcommand::Serve => ncu_mcp::serve_stdio(Some(&socket_path)).await,
            McpSubcommand::Install {
                client,
                command,
                dry_run,
            } => {
                let cmd_path = match command {
                    Some(p) => p,
                    None => ncu_mcp::default_command()?,
                };
                let report = ncu_mcp::install(&InstallOptions {
                    command: cmd_path,
                    clients: client,
                    dry_run,
                })
                .await?;
                for c in &report.changes {
                    println!("{c}");
                }
                for n in &report.notes {
                    println!("{n}");
                }
                Ok(())
            }
        },
        other => {
            let client = IpcClient::new(socket_path);
            run_admin_rpc(&client, other).await
        }
    }
}

async fn run_admin_rpc(client: &IpcClient, cmd: Commands) -> anyhow::Result<()> {
    let call_snap = |req: IpcRequest| async move {
        client
            .call::<DaemonSnapshot>(&req)
            .await
            .map_err(|e| anyhow::anyhow!(e.message))
    };

    match cmd {
        Commands::Status { json } => {
            let snap = call_snap(IpcRequest::GetSnapshot).await?;
            if json {
                println!("{}", serde_json::to_string_pretty(&snap)?);
            } else {
                println!(
                    "Lease: {} (remaining_seconds={:?})",
                    snap.lease.status_name(),
                    snap.remaining_seconds
                );
                if let Some(caps) = snap.lease.capabilities() {
                    println!(
                        "Capabilities: capture={}, atspi={}, input={}, vcam={}, pinned_window={:?}",
                        caps.allow_capture,
                        caps.allow_atspi,
                        caps.allow_input,
                        caps.allow_virtual_camera,
                        caps.pinned_window_id
                    );
                }
                println!(
                    "Voice: muted={}, speaking={}, queue={}",
                    snap.voice.muted, snap.voice.speaking, snap.voice.queue_depth
                );
                println!(
                    "Virtual camera: running={}, paused_slate={}, device={:?}",
                    snap.virtual_camera.running,
                    snap.virtual_camera.paused_slate,
                    snap.virtual_camera.device
                );
                println!("Pending approvals: {}", snap.pending_approvals.len());
            }
        }
        Commands::Start {
            minutes,
            no_capture,
            no_atspi,
            no_input,
            virtual_cam,
            pin_window,
        } => {
            let dur = (minutes > 0).then_some(minutes * 60);
            let snap = call_snap(IpcRequest::StartSession {
                duration_secs: dur,
                capabilities: SessionCapabilities {
                    allow_capture: !no_capture,
                    allow_atspi: !no_atspi,
                    allow_input: !no_input,
                    allow_virtual_camera: virtual_cam,
                    pinned_window_id: pin_window,
                },
                reason: Some("CLI start".into()),
            })
            .await?;
            println!("Started session: state={}", snap.lease.status_name());
        }
        Commands::Pause => {
            let snap = call_snap(IpcRequest::PauseSession).await?;
            println!("Session state={}", snap.lease.status_name());
        }
        Commands::Resume => {
            let snap = call_snap(IpcRequest::ResumeSession).await?;
            println!("Session state={}", snap.lease.status_name());
        }
        Commands::Stop => {
            let snap = call_snap(IpcRequest::StopSession).await?;
            println!("Session state={}", snap.lease.status_name());
        }
        Commands::Approve { id, minutes } => {
            let snap = call_snap(IpcRequest::ResolveApproval(ResolveApprovalParams {
                id,
                approved: true,
                duration_secs: minutes.map(|m| m * 60),
                capabilities: None,
                note: None,
            }))
            .await?;
            println!("Approved: session state={}", snap.lease.status_name());
        }
        Commands::Deny { id, note } => {
            let _ = call_snap(IpcRequest::ResolveApproval(ResolveApprovalParams {
                id,
                approved: false,
                duration_secs: None,
                capabilities: None,
                note,
            }))
            .await?;
            println!("Denied pending request.");
        }
        Commands::Pin { window_id, clear } => {
            let target = if clear {
                None
            } else if let Some(id) = window_id {
                Some(id)
            } else {
                bail!("pass a `<WINDOW_ID>` or `--clear`");
            };
            let _ = call_snap(IpcRequest::UpdateCapabilities {
                patch: CapabilityPatch {
                    update_pinned_window: true,
                    pinned_window_id: target,
                    ..Default::default()
                },
            })
            .await?;
            println!("Updated pinned_window_id={target:?}");
        }
        Commands::Speak { text, interrupt } => {
            let st: VoiceStatus = client
                .call(&IpcRequest::Speak { text, interrupt })
                .await
                .map_err(|e| anyhow::anyhow!(e.message))?;
            println!(
                "Queued speech (muted={}, queue={})",
                st.muted, st.queue_depth
            );
        }
        Commands::Mute { mode } => {
            let cur: VoiceStatus = client
                .call(&IpcRequest::VoiceStatus)
                .await
                .map_err(|e| anyhow::anyhow!(e.message))?;
            let next = match mode {
                MuteMode::On => true,
                MuteMode::Off => false,
                MuteMode::Toggle => !cur.muted,
            };
            let st: VoiceStatus = client
                .call(&IpcRequest::UpdateVoiceConfig {
                    patch: VoiceConfigPatch {
                        muted: Some(next),
                        ..Default::default()
                    },
                })
                .await
                .map_err(|e| anyhow::anyhow!(e.message))?;
            println!("Voice muted={}", st.muted);
        }
        Commands::Gui { .. } | Commands::Headless | Commands::Mcp { .. } => {
            bail!("unexpected subcommand in admin RPC dispatcher")
        }
    }
    Ok(())
}
