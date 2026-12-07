//! Shared types, permission state machine, audit log, theme loader, and IPC
//! protocol for `niri-computer-use`.

pub mod approval;
pub mod audit;
pub mod env;
pub mod ipc;
pub mod lease;
pub mod theme;
pub mod types;

pub use approval::{ApprovalDecision, ApprovalManager, ApprovalRequest};
pub use audit::{AuditEntry, AuditLog, AuditOutcome};
pub use ipc::{IpcClient, IpcRequest, IpcResponse};
pub use lease::{
    CapabilityPatch, LeaseController, LeaseState, PermissionError, PermissionErrorCode,
    SessionCapabilities,
};
pub use theme::M3Theme;
pub use types::*;

/// Canonical MCP server registration name.
pub const SERVER_NAME: &str = "niri-computer-use";

/// GTK and Wayland application identifier for the main Control Center window.
pub const APP_ID: &str = "niri-computer-use";

/// Wayland `app_id` used by the floating screen-share control pill.
pub const OVERLAY_APP_ID: &str = "niri-computer-use-overlay";

/// Window title of the floating screen-share control bar.
pub const OVERLAY_WINDOW_TITLE: &str = "Niri Computer Use Overlay";

/// Window title of the main Control Center window.
pub const MAIN_WINDOW_TITLE: &str = "Niri Computer Use";

/// Safety padding in logical pixels around `niri-computer-use` windows for pointer exclusion.
pub const HIT_TEST_PADDING_PX: f64 = 12.0;

/// Current Unix epoch time in milliseconds.
pub fn now_ms() -> i64 {
    jiff::Timestamp::now().as_millisecond()
}

/// Current ISO-8601 timestamp string.
pub fn now_iso() -> String {
    jiff::Timestamp::now().to_string()
}
