//! Wayland screen capture, `niri` IPC, virtual pointer/keyboard, `v4l2loopback`
//! virtual camera, and AppArmor-safe AT-SPI accessibility controls.

pub mod atspi_ctrl;
pub mod capture;
pub mod input;
pub mod niri;
pub mod slate;
pub mod vcam;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use ncu_core::{
    AtspiActionRequest, AtspiActionResponse, AtspiTreeRequest, AtspiTreeResponse, CaptureRequest,
    CaptureResponse, CoordSpace, KeyboardActionRequest, MouseActionKind, MouseActionRequest,
    NiriActionSpec, NiriStateSnapshot, OutputInfo, PermissionError, Rect, VirtualCameraRequest,
    VirtualCameraStatus, WindowInfo,
};
use tokio::sync::{Mutex, RwLock};

pub use vcam::VirtualCameraController;

/// Unified desktop backend managing `niri` IPC, Wayland capture/input, virtual
/// camera streaming, AT-SPI inspection, window pinning, and self-click exclusion.
#[derive(Clone)]
pub struct DesktopBackend {
    self_pid: i32,
    input: Arc<input::WaylandInputHandle>,
    vcam: VirtualCameraController,
    last_capture_dims: Arc<RwLock<HashMap<String, (u32, u32)>>>,
    overlay_fallback_rect: Arc<Mutex<Option<(String, Rect)>>>,
}

impl DesktopBackend {
    pub fn new(self_pid: i32) -> Self {
        Self {
            self_pid,
            input: Arc::new(input::WaylandInputHandle::new()),
            vcam: VirtualCameraController::new(),
            last_capture_dims: Arc::new(RwLock::new(HashMap::new())),
            overlay_fallback_rect: Arc::new(Mutex::new(None)),
        }
    }

    pub fn vcam(&self) -> &VirtualCameraController {
        &self.vcam
    }

    /// Updates the fallback logical exclusion rect for the floating overlay bar.
    pub async fn set_overlay_fallback_rect(&self, rect: Option<(String, Rect)>) {
        *self.overlay_fallback_rect.lock().await = rect;
    }

    /// Releases any held virtual mouse buttons or keyboard modifiers immediately.
    pub async fn reset_input_devices(&self) {
        self.input.reset().await;
    }

    pub async fn list_outputs_and_windows(
        &self,
    ) -> (Vec<OutputInfo>, Vec<WindowInfo>, Option<String>) {
        match niri::query_state(self.self_pid).await {
            Ok(state) => (state.outputs, state.windows, state.focused_output),
            Err(_) => (Vec::new(), Vec::new(), None),
        }
    }

    pub async fn niri_state(&self) -> anyhow::Result<NiriStateSnapshot> {
        niri::query_state(self.self_pid).await
    }

    pub async fn niri_action(
        &self,
        action: &NiriActionSpec,
        pinned_window_id: Option<u64>,
    ) -> Result<(), PermissionError> {
        niri::execute_action(action, self.self_pid, pinned_window_id).await
    }

    pub async fn position_overlay_window(&self, width: u32, height: u32) {
        if let Ok(placed) = niri::float_and_position_overlay(self.self_pid, width, height).await {
            *self.overlay_fallback_rect.lock().await = placed;
        }
    }

    pub async fn capture_screen(&self, req: &CaptureRequest) -> anyhow::Result<CaptureResponse> {
        let (outputs, _, focused) = self.list_outputs_and_windows().await;
        let target_output = req
            .output
            .clone()
            .or(focused)
            .or_else(|| outputs.first().map(|o| o.name.clone()));

        let output_meta = outputs
            .iter()
            .find(|o| target_output.as_deref() == Some(o.name.as_str()))
            .cloned();

        let req_clone = req.clone();
        let join_res = tokio::time::timeout(
            Duration::from_secs(5),
            tokio::task::spawn_blocking(move || {
                capture::capture_screen_png(
                    &req_clone,
                    target_output.as_deref(),
                    output_meta.as_ref(),
                )
            }),
        )
        .await
        .map_err(|_| anyhow::anyhow!("Wayland screencopy timed out after 5 seconds"))?;
        let resp = join_res??;

        self.last_capture_dims
            .write()
            .await
            .insert(resp.output.clone(), (resp.image_width, resp.image_height));
        Ok(resp)
    }

    pub async fn mouse_action(
        &self,
        req: &MouseActionRequest,
        pinned_window_id: Option<u64>,
    ) -> Result<String, PermissionError> {
        let state = niri::query_state(self.self_pid).await.map_err(|err| {
            PermissionError::geometry(format!("cannot query niri geometry: {err}"))
        })?;

        let pinned_win = if let Some(pin_id) = pinned_window_id {
            let win = state
                .windows
                .iter()
                .find(|w| w.id == pin_id && !w.is_protected_window)
                .cloned()
                .ok_or_else(|| {
                    PermissionError::pinned_window(format!(
                        "pinned window id={pin_id} is no longer open"
                    ))
                })?;
            Some(win)
        } else {
            None
        };

        let output_name = req
            .output
            .clone()
            .or_else(|| pinned_win.as_ref().and_then(|w| w.output.clone()))
            .or_else(|| state.focused_output.clone())
            .or_else(|| state.outputs.first().map(|o| o.name.clone()))
            .ok_or_else(|| PermissionError::geometry("no active Wayland output found"))?;

        let output_info = state
            .outputs
            .iter()
            .find(|o| o.name == output_name)
            .cloned()
            .ok_or_else(|| PermissionError::geometry(format!("unknown output `{output_name}`")))?;

        let fallback = self.overlay_fallback_rect.lock().await.clone();
        let protected = niri::protected_rects_for_output(
            &state,
            &output_name,
            fallback
                .as_ref()
                .and_then(|(out, r)| (out == &output_name).then_some(*r)),
        );

        let last_img = self
            .last_capture_dims
            .read()
            .await
            .get(&output_name)
            .copied();

        let map_pt = |rx: f64, ry: f64| -> Result<(f64, f64), PermissionError> {
            map_to_logical(rx, ry, req.coord_space, &output_info, last_img)
        };

        let check_pin_pt = |lx: f64, ly: f64| -> Result<(), PermissionError> {
            if let Some(pin) = &pinned_win {
                if pin.output.as_deref() != Some(output_name.as_str()) {
                    return Err(PermissionError::pinned_window(format!(
                        "pointer output `{output_name}` does not match pinned window id={} output {:?}",
                        pin.id, pin.output
                    )));
                }
                let Some(rect) = pin.output_rect else {
                    return Err(PermissionError::pinned_window(format!(
                        "pinned window id={} is scrolled off-screen or on an inactive workspace",
                        pin.id
                    )));
                };
                if !rect.contains(lx, ly) {
                    return Err(PermissionError::pinned_window(format!(
                        "pointer ({lx:.1}, {ly:.1}) lies outside pinned window id={} bounds ({:.1}, {:.1}, {:.1}x{:.1})",
                        pin.id, rect.x, rect.y, rect.width, rect.height
                    )));
                }
            }
            Ok(())
        };

        let logical_start = match (req.x, req.y) {
            (Some(x), Some(y)) => {
                let (lx, ly) = map_pt(x, y)?;
                for rect in &protected {
                    if rect.contains(lx, ly) {
                        return Err(PermissionError::geometry(format!(
                            "pointer coordinate ({lx:.1}, {ly:.1}) on `{output_name}` falls inside a protected niri-computer-use window (+12px margin)"
                        )));
                    }
                }
                check_pin_pt(lx, ly)?;
                Some((lx, ly))
            }
            (None, None) => None,
            _ => {
                return Err(PermissionError::geometry(
                    "both `x` and `y` must be provided together",
                ));
            }
        };

        let logical_end = if req.action == MouseActionKind::Drag {
            let (tx, ty) = req.to_x.zip(req.to_y).ok_or_else(|| {
                PermissionError::geometry("`drag` requires both `to_x` and `to_y`")
            })?;
            let (ltx, lty) = map_pt(tx, ty)?;
            let (sx, sy) = logical_start
                .ok_or_else(|| PermissionError::geometry("`drag` requires starting `x` and `y`"))?;
            for rect in &protected {
                if rect.intersects_segment(sx, sy, ltx, lty) {
                    return Err(PermissionError::geometry(format!(
                        "drag path ({sx:.1}, {sy:.1}) -> ({ltx:.1}, {lty:.1}) crosses a protected niri-computer-use window (+12px margin)"
                    )));
                }
            }
            check_pin_pt(ltx, lty)?;
            Some((ltx, lty))
        } else {
            None
        };

        if logical_start.is_none() {
            if state
                .focused_window
                .as_ref()
                .is_some_and(|w| w.is_protected_window)
            {
                return Err(PermissionError::geometry(
                    "refusing coordinate-free pointer action while a niri-computer-use window is focused",
                ));
            }
            if let Some(pin) = &pinned_win
                && state.focused_window.as_ref().map(|w| w.id) != Some(pin.id)
            {
                return Err(PermissionError::pinned_window(format!(
                    "coordinate-free pointer action requires pinned window id={} to be focused",
                    pin.id
                )));
            }
        }

        self.input
            .mouse_action(req, &output_info, logical_start, logical_end)
            .await
            .map_err(|err| PermissionError::geometry(format!("virtual pointer failed: {err:#}")))
    }

    pub async fn keyboard_action(
        &self,
        req: &KeyboardActionRequest,
        pinned_window_id: Option<u64>,
    ) -> Result<String, PermissionError> {
        let state = niri::query_state(self.self_pid)
            .await
            .map_err(|err| PermissionError::geometry(format!("cannot query niri state: {err}")))?;

        if state
            .focused_window
            .as_ref()
            .is_some_and(|w| w.is_protected_window)
        {
            return Err(PermissionError::geometry(
                "refusing synthetic keyboard input while a niri-computer-use window is focused",
            ));
        }

        if let Some(pin_id) = pinned_window_id
            && state.focused_window.as_ref().map(|w| w.id) != Some(pin_id)
        {
            return Err(PermissionError::pinned_window(format!(
                "keyboard input is pinned to window id={pin_id}, which is not focused"
            )));
        }

        self.input
            .keyboard_action(req)
            .await
            .map_err(|err| PermissionError::geometry(format!("virtual keyboard failed: {err:#}")))
    }

    pub async fn virtual_camera(
        &self,
        req: &VirtualCameraRequest,
        is_paused: bool,
    ) -> anyhow::Result<VirtualCameraStatus> {
        let (_, _, focused_output) = self.list_outputs_and_windows().await;
        self.vcam
            .handle_request(req, focused_output, is_paused)
            .await
    }

    pub async fn atspi_tree(
        &self,
        req: &AtspiTreeRequest,
        pinned_window_id: Option<u64>,
    ) -> Result<AtspiTreeResponse, PermissionError> {
        let pin_filter = self.resolve_atspi_pin(pinned_window_id).await?;
        atspi_ctrl::inspect_tree(req, self.self_pid as u32, pin_filter.as_ref())
            .await
            .map_err(|err| PermissionError::geometry(format!("AT-SPI query failed: {err:#}")))
    }

    pub async fn atspi_action(
        &self,
        req: &AtspiActionRequest,
        pinned_window_id: Option<u64>,
    ) -> Result<AtspiActionResponse, PermissionError> {
        let pin_filter = self.resolve_atspi_pin(pinned_window_id).await?;
        atspi_ctrl::perform_action(req, self.self_pid as u32, pin_filter.as_ref()).await
    }

    async fn resolve_atspi_pin(
        &self,
        pinned_window_id: Option<u64>,
    ) -> Result<Option<atspi_ctrl::PinnedTarget>, PermissionError> {
        let Some(pin_id) = pinned_window_id else {
            return Ok(None);
        };
        let state = niri::query_state(self.self_pid)
            .await
            .map_err(|err| PermissionError::geometry(format!("cannot query niri state: {err}")))?;
        let win = state
            .windows
            .iter()
            .find(|w| w.id == pin_id && !w.is_protected_window)
            .ok_or_else(|| {
                PermissionError::pinned_window(format!(
                    "pinned window id={pin_id} is no longer open"
                ))
            })?;
        Ok(Some(atspi_ctrl::PinnedTarget {
            window_id: win.id,
            pid: win.pid.and_then(|p| u32::try_from(p).ok()),
            title: win.title.clone(),
        }))
    }
}

fn map_to_logical(
    x: f64,
    y: f64,
    space: CoordSpace,
    out: &OutputInfo,
    last_img: Option<(u32, u32)>,
) -> Result<(f64, f64), PermissionError> {
    let lw = f64::from(out.logical_width.max(1));
    let lh = f64::from(out.logical_height.max(1));
    let (lx, ly) = match space {
        CoordSpace::Logical => (x, y),
        CoordSpace::Image => {
            let (iw, ih) =
                last_img.unwrap_or((out.logical_width.max(1), out.logical_height.max(1)));
            (x * lw / f64::from(iw.max(1)), y * lh / f64::from(ih.max(1)))
        }
        CoordSpace::Physical => (
            x * lw / f64::from(out.physical_width.max(1)),
            y * lh / f64::from(out.physical_height.max(1)),
        ),
        CoordSpace::Normalized => (x * lw, y * lh),
    };
    if !lx.is_finite() || !ly.is_finite() {
        return Err(PermissionError::geometry("non-finite pointer coordinates"));
    }
    Ok((lx.clamp(0.0, lw - 0.001), ly.clamp(0.0, lh - 0.001)))
}
