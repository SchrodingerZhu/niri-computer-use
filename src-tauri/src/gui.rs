//! Tauri v2 GUI host for the Material 3 Expressive Control Center,
//! `zwlr_layer_shell_v1` top control pill, and system tray.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gtk::prelude::WidgetExt;
use ncu_core::{
    APP_ID, CapabilityPatch, DaemonSnapshot, MAIN_WINDOW_TITLE, OVERLAY_PILL_HEIGHT,
    OVERLAY_PILL_WIDTH, OVERLAY_WINDOW_TITLE, ResolveApprovalParams, SessionCapabilities,
    VirtualCameraAction, VoiceConfigPatch,
};
use ncu_daemon::{DaemonCore, UiSignal, bind_ipc_listener, cleanup_socket_file, serve_ipc_loop};
use tauri::{Emitter, Manager};
use tokio::sync::mpsc;

use crate::layer_shell::configure_overlay_layer_shell;

const OVERLAY_WIDTH: i32 = OVERLAY_PILL_WIDTH as i32;
const OVERLAY_HEIGHT: i32 = (OVERLAY_PILL_HEIGHT as i32) + 6;

struct TauriState {
    core: Arc<DaemonCore>,
    socket_path: PathBuf,
    exiting: AtomicBool,
}

#[tauri::command]
async fn cmd_get_snapshot(state: tauri::State<'_, TauriState>) -> Result<DaemonSnapshot, String> {
    Ok(state.core.publish_snapshot().await)
}

#[tauri::command]
async fn cmd_start_session(
    state: tauri::State<'_, TauriState>,
    duration_secs: Option<u64>,
    capabilities: SessionCapabilities,
    reason: Option<String>,
) -> Result<DaemonSnapshot, String> {
    Ok(state
        .core
        .start_session(duration_secs, capabilities, reason)
        .await)
}

#[tauri::command]
async fn cmd_pause_session(state: tauri::State<'_, TauriState>) -> Result<DaemonSnapshot, String> {
    Ok(state.core.pause_session().await)
}

#[tauri::command]
async fn cmd_resume_session(state: tauri::State<'_, TauriState>) -> Result<DaemonSnapshot, String> {
    Ok(state.core.resume_session().await)
}

#[tauri::command]
async fn cmd_stop_session(state: tauri::State<'_, TauriState>) -> Result<DaemonSnapshot, String> {
    Ok(state.core.stop_session().await)
}

#[tauri::command]
async fn cmd_update_capabilities(
    state: tauri::State<'_, TauriState>,
    patch: CapabilityPatch,
) -> Result<DaemonSnapshot, String> {
    Ok(state.core.update_capabilities(patch).await)
}

#[tauri::command]
async fn cmd_resolve_approval(
    state: tauri::State<'_, TauriState>,
    params: ResolveApprovalParams,
) -> Result<DaemonSnapshot, String> {
    Ok(state.core.resolve_approval(params).await)
}

#[tauri::command]
async fn cmd_update_voice(
    state: tauri::State<'_, TauriState>,
    patch: VoiceConfigPatch,
) -> Result<DaemonSnapshot, String> {
    Ok(state.core.update_voice_from_ui(patch).await)
}

#[tauri::command]
async fn cmd_speak(
    state: tauri::State<'_, TauriState>,
    text: String,
    interrupt: bool,
) -> Result<DaemonSnapshot, String> {
    Ok(state.core.speak_from_ui(text, interrupt).await)
}

#[tauri::command]
async fn cmd_stop_speaking(state: tauri::State<'_, TauriState>) -> Result<DaemonSnapshot, String> {
    Ok(state.core.stop_speaking_from_ui().await)
}

#[tauri::command]
async fn cmd_virtual_camera(
    state: tauri::State<'_, TauriState>,
    action: VirtualCameraAction,
    device: Option<String>,
    fps: Option<u32>,
) -> Result<DaemonSnapshot, String> {
    Ok(state
        .core
        .handle_ui_virtual_camera(action, device, fps)
        .await)
}

#[tauri::command]
async fn cmd_open_dashboard(app: tauri::AppHandle) -> Result<(), String> {
    show_and_focus_main(&app);
    Ok(())
}

fn show_and_focus_main(app: &tauri::AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
    }
}

fn set_overlay_mapped(app: &tauri::AppHandle, show: bool) {
    let app_clone = app.clone();
    let _ = app.run_on_main_thread(move || {
        let Some(ov) = app_clone.get_webview_window("overlay") else {
            return;
        };
        if show {
            let _ = ov.set_background_color(Some(tauri::window::Color(0, 0, 0, 0)));
            if let Ok(gtk_win) = ov.gtk_window() {
                WidgetExt::show_all(&gtk_win);
            } else {
                let _ = ov.show();
            }
        } else if let Ok(gtk_win) = ov.gtk_window() {
            WidgetExt::hide(&gtk_win);
        } else {
            let _ = ov.hide();
        }
    });
}

async fn graceful_exit(app: tauri::AppHandle) {
    let st = app.state::<TauriState>();
    if st.exiting.swap(true, Ordering::SeqCst) {
        return;
    }
    st.core.shutdown().await;
    cleanup_socket_file(&st.socket_path);
    app.exit(0);
}

/// Starts the Tauri v2 GUI + IPC daemon.
pub fn run_gui(socket_path: PathBuf, minimized: bool) -> anyhow::Result<()> {
    let desktop_env = ncu_core::env::discover_desktop_env();
    if std::env::var_os("WAYLAND_DISPLAY").is_none()
        && let Some(ref wl) = desktop_env.wayland_display
    {
        unsafe {
            std::env::set_var("WAYLAND_DISPLAY", wl);
        }
    }

    let app = tauri::Builder::default()
        .setup(move |app| {
            let sock = socket_path.clone();
            let (ui_tx, mut ui_rx) = mpsc::unbounded_channel::<UiSignal>();

            let (core, listener) = tauri::async_runtime::block_on(async {
                let listener = bind_ipc_listener(&sock).await?;
                let core = DaemonCore::new(Some(ui_tx));
                Ok::<_, anyhow::Error>((core, listener))
            })?;

            let ipc_core = Arc::clone(&core);
            tauri::async_runtime::spawn(async move {
                serve_ipc_loop(listener, ipc_core).await;
            });

            app.manage(TauriState {
                core: Arc::clone(&core),
                socket_path: sock,
                exiting: AtomicBool::new(false),
            });

            // 1. Sync GTK dark-theme preference with host M3 theme before creating windows.
            let initial_dark = ncu_core::M3Theme::load_from_host().mode != "light";
            if let Some(settings) = gtk::Settings::default() {
                use gtk::glib::object::ObjectExt;
                settings.set_property("gtk-application-prefer-dark-theme", initial_dark);
            }

            // 2. Build Main Control Center Window (`app_id = "niri-computer-use"`).
            gtk::glib::set_prgname(Some(APP_ID));
            let main_win = tauri::WebviewWindowBuilder::new(
                app,
                "main",
                tauri::WebviewUrl::App("index.html".into()),
            )
            .title(MAIN_WINDOW_TITLE)
            .inner_size(1080.0, 780.0)
            .min_inner_size(820.0, 580.0)
            .decorations(true)
            .visible(!minimized)
            .build()?;
            let _ =
                main_win.set_background_color(Some(tauri::window::Color(0x14, 0x12, 0x18, 0xFF)));

            // 2. Build Zoom-Style Top Control Pill as a `zwlr_layer_shell_v1` Overlay Surface.
            let overlay_win = tauri::WebviewWindowBuilder::new(
                app,
                "overlay",
                tauri::WebviewUrl::App("overlay.html".into()),
            )
            .title(OVERLAY_WINDOW_TITLE)
            .inner_size(f64::from(OVERLAY_WIDTH), f64::from(OVERLAY_HEIGHT))
            .resizable(false)
            .decorations(false)
            .transparent(true)
            .shadow(false)
            .skip_taskbar(true)
            .visible(false)
            .build()?;
            let _ = overlay_win.set_background_color(Some(tauri::window::Color(0, 0, 0, 0)));

            let gtk_overlay = overlay_win.gtk_window()?;
            configure_overlay_layer_shell(&gtk_overlay, OVERLAY_WIDTH, OVERLAY_HEIGHT)?;

            // 3. Build System Tray Menu.
            build_tray(app)?;

            // 4. Bridge daemon snapshots to Webview events and layer-shell map/unmap.
            let handle_snap = app.handle().clone();
            let mut snap_rx = core.subscribe();
            tauri::async_runtime::spawn(async move {
                let mut overlay_shown = false;
                loop {
                    let snap = snap_rx.borrow_and_update().clone();
                    let _ = handle_snap.emit("ncu://snapshot", &snap);

                    let should_show_overlay = !matches!(snap.lease, ncu_core::LeaseState::Stopped)
                        || !snap.pending_approvals.is_empty();

                    if should_show_overlay != overlay_shown {
                        set_overlay_mapped(&handle_snap, should_show_overlay);
                        overlay_shown = should_show_overlay;
                    }

                    if snap_rx.changed().await.is_err() {
                        break;
                    }
                }
            });

            // 5. Handle UI focus signals (approval arrivals and `OpenDashboard` IPC).
            let handle_ui = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                while let Some(sig) = ui_rx.recv().await {
                    match sig {
                        UiSignal::OpenDashboard | UiSignal::ApprovalArrived => {
                            show_and_focus_main(&handle_ui);
                        }
                    }
                }
            });

            // 6. Graceful Ctrl+C handler.
            let handle_sig = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                if tokio::signal::ctrl_c().await.is_ok() {
                    graceful_exit(handle_sig).await;
                }
            });

            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                let st = window.app_handle().state::<TauriState>();
                if st.exiting.load(Ordering::SeqCst) {
                    return;
                }
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .invoke_handler(tauri::generate_handler![
            cmd_get_snapshot,
            cmd_start_session,
            cmd_pause_session,
            cmd_resume_session,
            cmd_stop_session,
            cmd_update_capabilities,
            cmd_resolve_approval,
            cmd_update_voice,
            cmd_speak,
            cmd_stop_speaking,
            cmd_virtual_camera,
            cmd_open_dashboard,
        ])
        .build(tauri::generate_context!())?;

    app.run(|app_handle, event| {
        if let tauri::RunEvent::ExitRequested { api, .. } = event {
            let st = app_handle.state::<TauriState>();
            if !st.exiting.load(Ordering::SeqCst) {
                api.prevent_exit();
                let h = app_handle.clone();
                tauri::async_runtime::spawn(async move {
                    graceful_exit(h).await;
                });
            }
        }
    });

    Ok(())
}

fn build_tray(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    let open_i =
        tauri::menu::MenuItem::with_id(app, "open", "Open Control Center", true, None::<&str>)?;
    let pause_i =
        tauri::menu::MenuItem::with_id(app, "pause", "Pause Session", true, None::<&str>)?;
    let resume_i =
        tauri::menu::MenuItem::with_id(app, "resume", "Resume Session", true, None::<&str>)?;
    let stop_i = tauri::menu::MenuItem::with_id(app, "stop", "Stop Session", true, None::<&str>)?;
    let mute_i = tauri::menu::MenuItem::with_id(
        app,
        "toggle_mute",
        "Mute / Unmute Voice",
        true,
        None::<&str>,
    )?;
    let sep = tauri::menu::PredefinedMenuItem::separator(app)?;
    let quit_i = tauri::menu::MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;

    let menu = tauri::menu::Menu::with_items(
        app,
        &[
            &open_i, &pause_i, &resume_i, &stop_i, &mute_i, &sep, &quit_i,
        ],
    )?;

    let icon = app
        .default_window_icon()
        .cloned()
        .ok_or("missing default Tauri window icon")?;

    tauri::tray::TrayIconBuilder::with_id("ncu-tray")
        .icon(icon)
        .tooltip("Niri Computer Use")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| {
            let h = app.clone();
            match event.id.as_ref() {
                "open" => show_and_focus_main(&h),
                "pause" => {
                    tauri::async_runtime::spawn(async move {
                        let _ = h.state::<TauriState>().core.pause_session().await;
                    });
                }
                "resume" => {
                    tauri::async_runtime::spawn(async move {
                        let _ = h.state::<TauriState>().core.resume_session().await;
                    });
                }
                "stop" => {
                    tauri::async_runtime::spawn(async move {
                        let _ = h.state::<TauriState>().core.stop_session().await;
                    });
                }
                "toggle_mute" => {
                    tauri::async_runtime::spawn(async move {
                        let core = &h.state::<TauriState>().core;
                        let cur = core.publish_snapshot().await.voice.muted;
                        let _ = core
                            .update_voice_from_ui(VoiceConfigPatch {
                                muted: Some(!cur),
                                ..Default::default()
                            })
                            .await;
                    });
                }
                "quit" => {
                    tauri::async_runtime::spawn(async move {
                        graceful_exit(h).await;
                    });
                }
                _ => {}
            }
        })
        .on_tray_icon_event(|tray, event| {
            use tauri::tray::{MouseButton, MouseButtonState, TrayIconEvent};
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_and_focus_main(tray.app_handle());
            }
        })
        .build(app)?;

    Ok(())
}
