//! `rmcp` server handler bridging stdio MCP clients to the local daemon socket.

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use ncu_core::{
    ApprovalDecision, AtspiActionRequest, AtspiActionResponse, AtspiTreeRequest, AtspiTreeResponse,
    CaptureRequest, CaptureResponse, ComputerUseStatus, IpcClient, IpcRequest,
    KeyboardActionRequest, MouseActionRequest, SERVER_NAME, SessionCapabilities,
    VirtualCameraAction, VirtualCameraRequest, VirtualCameraStatus, VoiceStatus,
};
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation,
    ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool,
};
use rmcp::service::{RequestContext, RoleServer};
use rmcp::{ErrorData as McpError, ServerHandler};
use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::process::Command;
use tracing::Instrument;

use crate::tools::{self, *};

/// MCP server forwarding tool invocations to the `niri-computer-use` daemon.
pub struct NcuMcp {
    client: IpcClient,
    tools: Vec<Tool>,
}

impl NcuMcp {
    pub fn new(client: IpcClient) -> Self {
        Self {
            client,
            tools: tools::definitions(),
        }
    }

    pub fn local(socket: Option<&Path>) -> Self {
        let client = match socket {
            Some(path) => IpcClient::new(path.to_owned()),
            None => IpcClient::from_env(),
        };
        Self::new(client)
    }

    async fn ensure_daemon(&self) -> Result<(), CallToolResult> {
        if self.client.is_alive().await {
            return Ok(());
        }
        if let Some(gui_exe) = ncu_core::env::find_gui_binary() {
            let env = ncu_core::env::discover_desktop_env();
            let mut cmd = Command::new(gui_exe);
            cmd.arg("--minimized")
                .env("XDG_RUNTIME_DIR", &env.runtime_dir)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            if let Some(wl) = env.wayland_display {
                cmd.env("WAYLAND_DISPLAY", wl);
            }
            if let Some(niri) = env.niri_socket {
                cmd.env("NIRI_SOCKET", niri);
            }
            let _ = cmd.spawn();

            for _ in 0..35 {
                tokio::time::sleep(Duration::from_millis(120)).await;
                if self.client.is_alive().await {
                    return Ok(());
                }
            }
        }
        Err(tool_error(format!(
            "cannot reach `niri-computer-use` daemon at {}; start `ncu gui --minimized` in your Wayland session",
            self.client.socket_path().display()
        )))
    }

    async fn call_daemon<T: DeserializeOwned>(
        &self,
        req: &IpcRequest,
    ) -> Result<T, CallToolResult> {
        self.ensure_daemon().await?;
        self.client
            .call(req)
            .await
            .map_err(|err| tool_error(err.message))
    }

    async fn dispatch(&self, request: CallToolRequestParams) -> CallToolResult {
        let args = serde_json::Value::Object(request.arguments.unwrap_or_default());
        let res: Result<CallToolResult, CallToolResult> = async {
            match request.name.as_ref() {
                SPEAK => {
                    let p: SpeakParams = parse_args(args)?;
                    let status: VoiceStatus = self
                        .call_daemon(&IpcRequest::Speak {
                            text: p.text,
                            interrupt: p.interrupt,
                        })
                        .await?;
                    let msg = if status.muted {
                        "Voice is muted by the operator; utterance recorded without audio.".into()
                    } else {
                        format!(
                            "Queued speech (voice={}, rate={}, queue_depth={}).",
                            status.config.voice, status.config.rate, status.queue_depth
                        )
                    };
                    Ok(json_success(msg, &status))
                }
                VOICE_STATUS => {
                    let _: EmptyParams = parse_args(args)?;
                    let status: VoiceStatus = self.call_daemon(&IpcRequest::VoiceStatus).await?;
                    let msg = format!(
                        "Voice muted={}, speaking={}, queue_depth={}.",
                        status.muted, status.speaking, status.queue_depth
                    );
                    Ok(json_success(msg, &status))
                }
                COMPUTER_USE_STATUS => {
                    let _: EmptyParams = parse_args(args)?;
                    let status: ComputerUseStatus =
                        self.call_daemon(&IpcRequest::ComputerUseStatus).await?;
                    let msg = format!(
                        "Session state: `{}` (remaining_seconds={:?}, virtual_camera_running={}).",
                        status.lease.status_name(),
                        status.remaining_seconds,
                        status.virtual_camera.running
                    );
                    Ok(json_success(msg, &status))
                }
                REQUEST_COMPUTER_USE => {
                    let p: RequestComputerUseParams = parse_args(args)?;
                    let duration_secs = match p.duration_minutes {
                        Some(0) => None,
                        Some(mins) => Some(u64::from(mins) * 60),
                        None => Some(15 * 60),
                    };
                    let capabilities = SessionCapabilities {
                        allow_capture: p.allow_capture.unwrap_or(true),
                        allow_atspi: p.allow_atspi.unwrap_or(true),
                        allow_input: p.allow_input.unwrap_or(true),
                        allow_virtual_camera: p.enable_virtual_camera,
                        pinned_window_id: p.pinned_window_id,
                    };
                    let decision: ApprovalDecision = self
                        .call_daemon(&IpcRequest::RequestComputerUse {
                            reason: p.reason,
                            duration_secs,
                            capabilities,
                        })
                        .await?;
                    match &decision {
                        ApprovalDecision::Approved {
                            duration_secs,
                            capabilities,
                        } => Ok(json_success(
                            format!(
                                "Operator approved computer-use session (duration_secs={duration_secs:?}, pinned_window={:?}).",
                                capabilities.pinned_window_id
                            ),
                            &decision,
                        )),
                        ApprovalDecision::Denied { note } => Err(tool_error(format!(
                            "Operator denied computer-use request{}",
                            note.as_deref()
                                .map(|n| format!(": {n}"))
                                .unwrap_or_default()
                        ))),
                        ApprovalDecision::TimedOut => {
                            Err(tool_error("Approval prompt timed out without an operator response."))
                        }
                    }
                }
                CAPTURE_SCREEN => {
                    let req: CaptureRequest = parse_args(args)?;
                    let cap: CaptureResponse =
                        self.call_daemon(&IpcRequest::CaptureScreen(req)).await?;
                    let meta_json = serde_json::json!({
                        "output": cap.output,
                        "image_width": cap.image_width,
                        "image_height": cap.image_height,
                        "logical_width": cap.logical_width,
                        "logical_height": cap.logical_height,
                        "physical_width": cap.physical_width,
                        "physical_height": cap.physical_height,
                        "scale": cap.scale,
                        "coord_space_hint": "Pass PNG pixel [x, y] directly with coord_space='image' (or 'logical' when max_width is unset)."
                    });
                    Ok(CallToolResult::success(vec![
                        ContentBlock::image(cap.png_base64, cap.mime_type),
                        ContentBlock::text(serde_json::to_string_pretty(&meta_json).unwrap_or_default()),
                    ]))
                }
                NIRI_STATE => {
                    let _: EmptyParams = parse_args(args)?;
                    let state: ncu_core::NiriStateSnapshot =
                        self.call_daemon(&IpcRequest::NiriState).await?;
                    let summary = format!(
                        "niri {}: {} output(s), {} window(s), focused_output={:?}",
                        state.version,
                        state.outputs.len(),
                        state.windows.len(),
                        state.focused_output
                    );
                    Ok(json_success(summary, &state))
                }
                NIRI_ACTION => {
                    let p: NiriActionParams = parse_args(args)?;
                    let ack: serde_json::Value = self
                        .call_daemon(&IpcRequest::NiriAction { action: p.action })
                        .await?;
                    Ok(json_success("Executed niri action.".into(), &ack))
                }
                ATSPI_TREE => {
                    let req: AtspiTreeRequest = parse_args(args)?;
                    let tree: AtspiTreeResponse =
                        self.call_daemon(&IpcRequest::AtspiTree(req)).await?;
                    let summary = format!(
                        "AT-SPI scanned {} application(s), returned {} node(s) (truncated={}).",
                        tree.applications_scanned, tree.nodes_returned, tree.truncated
                    );
                    Ok(json_success(summary, &tree))
                }
                ATSPI_ACTION => {
                    let req: AtspiActionRequest = parse_args(args)?;
                    let out: AtspiActionResponse =
                        self.call_daemon(&IpcRequest::AtspiAction(req)).await?;
                    let summary = format!(
                        "AT-SPI action `{}` on `{}` succeeded={}.",
                        out.executed_action, out.node_id, out.succeeded
                    );
                    Ok(json_success(summary, &out))
                }
                MOUSE_ACTION => {
                    let req: MouseActionRequest = parse_args(args)?;
                    let msg: String = self.call_daemon(&IpcRequest::MouseAction(req)).await?;
                    Ok(CallToolResult::success(vec![ContentBlock::text(msg)]))
                }
                KEYBOARD_ACTION => {
                    let req: KeyboardActionRequest = parse_args(args)?;
                    let msg: String = self.call_daemon(&IpcRequest::KeyboardAction(req)).await?;
                    Ok(CallToolResult::success(vec![ContentBlock::text(msg)]))
                }
                VIRTUAL_CAMERA => {
                    let req: VirtualCameraRequest = parse_args(args)?;
                    let action = req.action;
                    let st: VirtualCameraStatus =
                        self.call_daemon(&IpcRequest::VirtualCamera(req)).await?;
                    let summary = format!(
                        "Virtual camera ({action:?}): running={}, paused_slate={}, device={:?}.",
                        st.running, st.paused_slate, st.device
                    );
                    Ok(json_success(summary, &st))
                }
                other => Err(tool_error(format!("unknown tool `{other}`"))),
            }
        }
        .await;

        match res {
            Ok(ok) => ok,
            Err(err) => err,
        }
    }
}

pub fn instructions() -> String {
    "niri-computer-use provides tuned neural voice playback (`speak`, `voice_status`) and \
     operator-gated Wayland desktop tools (`computer_use_status`, `request_computer_use`, \
     `capture_screen`, `niri_state`, `niri_action`, `atspi_tree`, `atspi_action`, `mouse_action`, \
     `keyboard_action`, `virtual_camera`).\n\
     All desktop inspection and input tools default to Stopped (denied). Check \
     `computer_use_status` first; when stopped, call `request_computer_use` with a concise \
     `reason` so the operator can approve a timed session in the Tauri control bar. Prefer \
     semantic `atspi_tree` + `atspi_action` when interacting with accessible widgets, and \
     `capture_screen` + `mouse_action` / `keyboard_action` for visual workflows. Synthetic clicks \
     inside `niri-computer-use` windows or outside a pinned window are always rejected."
        .into()
}

impl ServerHandler for NcuMcp {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new(SERVER_NAME, env!("CARGO_PKG_VERSION")))
            .with_instructions(instructions())
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, McpError> {
        Ok(ListToolsResult::with_all_items(self.tools.clone()))
    }

    fn get_tool(&self, name: &str) -> Option<Tool> {
        self.tools.iter().find(|t| t.name == name).cloned()
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, McpError> {
        let span = tracing::info_span!("mcp_tool", name = %request.name);
        Ok(self.dispatch(request).instrument(span).await.into())
    }
}

fn parse_args<T: DeserializeOwned>(args: serde_json::Value) -> Result<T, CallToolResult> {
    serde_json::from_value(args).map_err(|err| tool_error(format!("invalid tool arguments: {err}")))
}

fn json_success<T: Serialize>(summary: String, data: &T) -> CallToolResult {
    let pretty = serde_json::to_string_pretty(data).unwrap_or_default();
    CallToolResult::success(vec![
        ContentBlock::text(summary),
        ContentBlock::text(pretty),
    ])
}

fn tool_error(message: impl Into<String>) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(message.into())])
}

#[allow(dead_code)]
const _: VirtualCameraAction = VirtualCameraAction::Status;
