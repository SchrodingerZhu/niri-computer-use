//! Unified binary entrypoint for `niri-computer-use` (`ncu`).

mod cli;
mod daemon;
mod gui;

use clap::Parser;
use cli::{Cli, Commands, resolve_socket, run_cli_command};
use ncu_core::{IpcClient, IpcRequest};

fn init_tracing() {
    // Always write logs to stderr so `niri-computer-use mcp` keeps stdout clean for JSON-RPC.
    let _ = tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_target(false)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .try_init();
}

fn main() -> anyhow::Result<()> {
    init_tracing();
    let parsed = Cli::parse();
    let socket_path = resolve_socket(parsed.socket);
    let command = parsed.command.unwrap_or(Commands::Gui { minimized: false });

    match command {
        Commands::Gui { minimized } => {
            // Single-instance check: focus existing GUI if the daemon socket is already live.
            let already_running = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    let client = IpcClient::new(socket_path.clone());
                    if client.is_alive().await {
                        if !minimized {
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
            gui::run_gui(socket_path, minimized)
        }
        non_gui => tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()?
            .block_on(run_cli_command(non_gui, socket_path)),
    }
}
