//! Entrypoint for `niri-computer-use-gui`: the Tauri v2 Material 3 Control
//! Center and `zwlr_layer_shell_v1` top control pill.

mod gui;
mod layer_shell;

use std::path::PathBuf;

use clap::Parser;
use ncu_core::{IpcClient, IpcRequest};

#[derive(Debug, Parser)]
#[command(
    name = "niri-computer-use-gui",
    version,
    about = "Tauri v2 Material 3 Control Center and layer-shell overlay for niri-computer-use"
)]
struct GuiArgs {
    /// Override the daemon Unix socket path.
    #[arg(long, env = "NCU_SOCKET")]
    socket: Option<PathBuf>,

    /// Start hidden in the system tray until opened or an approval arrives.
    #[arg(long)]
    minimized: bool,
}

fn main() -> anyhow::Result<()> {
    let _ = tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_target(false)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .try_init();

    let args = GuiArgs::parse();
    let socket_path = args
        .socket
        .unwrap_or_else(ncu_core::env::default_socket_path);

    let already_running = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let client = IpcClient::new(socket_path.clone());
            if client.is_alive().await {
                if !args.minimized {
                    let _ = client.send(&IpcRequest::OpenDashboard).await;
                }
                true
            } else {
                false
            }
        });
    if already_running {
        return Ok(());
    }

    gui::run_gui(socket_path, args.minimized)
}
