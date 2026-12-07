//! Runtime directory and Wayland/`niri` socket discovery.

use std::fs;
use std::os::unix::fs::FileTypeExt;
use std::path::{Path, PathBuf};

/// Discovered desktop session environment variables.
#[derive(Debug, Clone)]
pub struct DesktopEnv {
    pub runtime_dir: PathBuf,
    pub wayland_display: Option<String>,
    pub niri_socket: Option<PathBuf>,
}

/// Resolves `$XDG_RUNTIME_DIR`, falling back to `/run/user/<uid>`.
pub fn runtime_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR").filter(|v| !v.is_empty()) {
        return PathBuf::from(dir);
    }
    let uid = nix::unistd::Uid::current().as_raw();
    PathBuf::from(format!("/run/user/{uid}"))
}

/// Default Unix socket path for the `niri-computer-use` daemon.
pub fn default_socket_path() -> PathBuf {
    if let Some(sock) = std::env::var_os("NCU_SOCKET").filter(|v| !v.is_empty()) {
        return PathBuf::from(sock);
    }
    runtime_dir().join("niri-computer-use").join("daemon.sock")
}

/// Discovers `WAYLAND_DISPLAY` and `NIRI_SOCKET` even when spawned with a sanitized environment.
pub fn discover_desktop_env() -> DesktopEnv {
    let run_dir = runtime_dir();

    let wayland_display = std::env::var("WAYLAND_DISPLAY")
        .ok()
        .filter(|s| !s.is_empty())
        .or_else(|| find_wayland_display(&run_dir));

    let niri_socket = std::env::var_os("NIRI_SOCKET")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .filter(|p| is_socket(p))
        .or_else(|| find_niri_socket(&run_dir, wayland_display.as_deref()));

    DesktopEnv {
        runtime_dir: run_dir,
        wayland_display,
        niri_socket,
    }
}

fn is_socket(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .map(|m| m.file_type().is_socket())
        .unwrap_or(false)
}

fn find_wayland_display(run_dir: &Path) -> Option<String> {
    let mut candidates: Vec<String> = fs::read_dir(run_dir)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            if name.starts_with("wayland-") && !name.ends_with(".lock") && is_socket(&entry.path())
            {
                Some(name)
            } else {
                None
            }
        })
        .collect();
    candidates.sort();
    candidates.into_iter().next()
}

fn find_niri_socket(run_dir: &Path, wayland_display: Option<&str>) -> Option<PathBuf> {
    let mut sockets: Vec<PathBuf> = fs::read_dir(run_dir)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            if name.starts_with("niri.") && name.ends_with(".sock") && is_socket(&entry.path()) {
                Some(entry.path())
            } else {
                None
            }
        })
        .collect();
    sockets.sort();
    if let Some(wl) = wayland_display {
        let needle = format!("niri.{wl}.");
        if let Some(matched) = sockets.iter().find(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with(&needle))
        }) {
            return Some(matched.clone());
        }
    }
    sockets.pop()
}
