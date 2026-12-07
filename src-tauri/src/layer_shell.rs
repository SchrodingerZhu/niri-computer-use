//! `gtk-layer-shell` (`zwlr_layer_shell_v1`) attachment for the Tauri GTK3 overlay window.

use std::ffi::{c_char, c_int};

use anyhow::bail;
use gtk::glib::translate::ToGlibPtr;
use gtk::prelude::*;
use ncu_core::OVERLAY_NAMESPACE;

const GTK_LAYER_SHELL_LAYER_OVERLAY: c_int = 3;

const GTK_LAYER_SHELL_EDGE_LEFT: c_int = 0;
const GTK_LAYER_SHELL_EDGE_RIGHT: c_int = 1;
const GTK_LAYER_SHELL_EDGE_TOP: c_int = 2;
const GTK_LAYER_SHELL_EDGE_BOTTOM: c_int = 3;

const GTK_LAYER_SHELL_KEYBOARD_MODE_NONE: c_int = 0;

unsafe extern "C" {
    fn gtk_layer_is_supported() -> c_int;
    fn gtk_layer_init_for_window(window: *mut gtk::ffi::GtkWindow);
    fn gtk_layer_set_namespace(window: *mut gtk::ffi::GtkWindow, name_space: *const c_char);
    fn gtk_layer_set_layer(window: *mut gtk::ffi::GtkWindow, layer: c_int);
    fn gtk_layer_set_anchor(window: *mut gtk::ffi::GtkWindow, edge: c_int, anchor_to_edge: c_int);
    fn gtk_layer_set_margin(window: *mut gtk::ffi::GtkWindow, edge: c_int, margin_size: c_int);
    fn gtk_layer_set_exclusive_zone(window: *mut gtk::ffi::GtkWindow, exclusive_zone: c_int);
    fn gtk_layer_set_keyboard_mode(window: *mut gtk::ffi::GtkWindow, mode: c_int);
}

/// Converts an unmapped Tauri `gtk::ApplicationWindow` into a `zwlr_layer_shell_v1`
/// top-centered overlay pill that respects top-bar exclusive zones and never steals focus.
pub fn configure_overlay_layer_shell(
    gtk_win: &gtk::ApplicationWindow,
    width: i32,
    height: i32,
) -> anyhow::Result<()> {
    let supported = unsafe { gtk_layer_is_supported() != 0 };
    if !supported {
        bail!("compositor or GDK backend does not support zwlr_layer_shell_v1");
    }

    let _ = OVERLAY_NAMESPACE;

    // `tao` realizes hidden GTK windows during `.build()`. Unrealizing while still
    // unmapped lets `gtk_layer_init_for_window` bind the Wayland surface role as
    // `zwlr_layer_surface_v1` rather than `xdg_toplevel`.
    if WidgetExt::is_realized(gtk_win) {
        WidgetExt::unrealize(gtk_win);
    }

    GtkWindowExt::set_decorated(gtk_win, false);
    GtkWindowExt::set_resizable(gtk_win, false);
    WidgetExt::set_app_paintable(gtk_win, true);
    StyleContextExt::add_class(&WidgetExt::style_context(gtk_win), "ncu-layer-overlay");

    if let Some(screen) = GtkWindowExt::screen(gtk_win) {
        if let Some(visual) = screen.rgba_visual() {
            WidgetExt::set_visual(gtk_win, Some(&visual));
        }
        let css = gtk::CssProvider::new();
        let _ = css.load_from_data(
            b".ncu-layer-overlay, .ncu-layer-overlay.background, \
              .ncu-layer-overlay decoration, .ncu-layer-overlay box { \
              background: transparent; \
              background-color: rgba(0, 0, 0, 0); \
              border: none; \
              box-shadow: none; \
              }",
        );
        gtk::StyleContext::add_provider_for_screen(
            &screen,
            &css,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }

    let window_ref: &gtk::Window = gtk_win.upcast_ref();
    let raw_win: *mut gtk::ffi::GtkWindow = window_ref.to_glib_none().0;

    unsafe {
        gtk_layer_init_for_window(raw_win);
        gtk_layer_set_namespace(raw_win, c"niri-computer-use-overlay".as_ptr());
        gtk_layer_set_layer(raw_win, GTK_LAYER_SHELL_LAYER_OVERLAY);
        gtk_layer_set_anchor(raw_win, GTK_LAYER_SHELL_EDGE_TOP, 1);
        gtk_layer_set_anchor(raw_win, GTK_LAYER_SHELL_EDGE_LEFT, 0);
        gtk_layer_set_anchor(raw_win, GTK_LAYER_SHELL_EDGE_RIGHT, 0);
        gtk_layer_set_anchor(raw_win, GTK_LAYER_SHELL_EDGE_BOTTOM, 0);
        // `exclusive_zone = 0` respects existing top bars (such as `dms:dankisland`)
        // without pushing tiled windows further down.
        gtk_layer_set_exclusive_zone(raw_win, 0);
        gtk_layer_set_margin(raw_win, GTK_LAYER_SHELL_EDGE_TOP, 8);
        gtk_layer_set_keyboard_mode(raw_win, GTK_LAYER_SHELL_KEYBOARD_MODE_NONE);
    }

    WidgetExt::set_size_request(gtk_win, width, height);
    GtkWindowExt::set_default_size(gtk_win, width, height);
    GtkWindowExt::resize(gtk_win, width, height);

    Ok(())
}
