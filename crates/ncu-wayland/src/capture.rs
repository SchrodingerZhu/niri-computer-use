//! Wayland screen capture via `zwlr_screencopy_manager_v1`.

use std::io::Cursor;
use std::os::fd::{AsFd, OwnedFd};
use std::path::PathBuf;

use anyhow::{Context, bail};
use base64::Engine;
use image::codecs::png::PngEncoder;
use image::imageops::FilterType;
use image::{ColorType, DynamicImage, ImageEncoder, RgbaImage};
use ncu_core::{CaptureRequest, CaptureResponse, OutputInfo};
use nix::sys::memfd::{MFdFlags, memfd_create};
use nix::sys::mman::{MapFlags, ProtFlags, mmap, munmap};
use nix::unistd::ftruncate;
use wayland_client::protocol::{wl_buffer, wl_output, wl_registry, wl_shm, wl_shm_pool};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum};
use wayland_protocols_wlr::screencopy::v1::client::{
    zwlr_screencopy_frame_v1, zwlr_screencopy_manager_v1,
};

/// Raw RGBA8 frame captured from a Wayland output.
pub struct CapturedFrame {
    pub output_name: String,
    pub width: u32,
    pub height: u32,
    pub scale: i32,
    pub rgba: Vec<u8>,
}

#[derive(Debug, Clone)]
struct BoundOutput {
    wl_output: wl_output::WlOutput,
    name: Option<String>,
    mode_width: u32,
    mode_height: u32,
    scale: i32,
}

#[derive(Debug, Clone, Copy)]
struct ShmCandidate {
    format: wl_shm::Format,
    width: u32,
    height: u32,
    stride: u32,
}

#[derive(Debug, Default)]
struct FrameCaptureState {
    candidates: Vec<ShmCandidate>,
    buffer_done: bool,
    y_invert: bool,
    ready: bool,
    failed: bool,
}

struct ScreencopyApp {
    outputs: Vec<BoundOutput>,
    shm: Option<wl_shm::WlShm>,
    manager: Option<zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1>,
    manager_version: u32,
    frame: FrameCaptureState,
}

impl ScreencopyApp {
    fn new() -> Self {
        Self {
            outputs: Vec::new(),
            shm: None,
            manager: None,
            manager_version: 0,
            frame: FrameCaptureState::default(),
        }
    }
}

/// Persistent Wayland screencopy client reusable across frames (such as the virtual camera loop).
pub struct ScreencopySession {
    _conn: Connection,
    event_queue: EventQueue<ScreencopyApp>,
    qh: QueueHandle<ScreencopyApp>,
    app: ScreencopyApp,
}

pub fn connect_wayland() -> anyhow::Result<Connection> {
    if std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty()) {
        return Connection::connect_to_env().context("cannot connect to WAYLAND_DISPLAY");
    }
    let env = ncu_core::env::discover_desktop_env();
    let Some(display) = env.wayland_display else {
        bail!("WAYLAND_DISPLAY is not set and no wayland-* socket was found");
    };
    let sock_path: PathBuf = env.runtime_dir.join(display);
    let stream = std::os::unix::net::UnixStream::connect(&sock_path)
        .with_context(|| format!("cannot connect to Wayland socket {}", sock_path.display()))?;
    Connection::from_socket(stream).context("cannot initialize Wayland client connection")
}

impl ScreencopySession {
    pub fn connect() -> anyhow::Result<Self> {
        let conn = connect_wayland()?;
        let mut event_queue = conn.new_event_queue();
        let qh = event_queue.handle();
        let mut app = ScreencopyApp::new();
        let _registry = conn.display().get_registry(&qh, ());
        // Roundtrip 1 discovers globals; roundtrip 2 receives initial wl_output events.
        event_queue
            .roundtrip(&mut app)
            .context("Wayland registry roundtrip failed")?;
        event_queue
            .roundtrip(&mut app)
            .context("Wayland output metadata roundtrip failed")?;

        if app.shm.is_none() {
            bail!("Wayland compositor does not advertise `wl_shm`");
        }
        if app.manager.is_none() {
            bail!("Wayland compositor does not advertise `zwlr_screencopy_manager_v1`");
        }

        Ok(Self {
            _conn: conn,
            event_queue,
            qh,
            app,
        })
    }

    pub fn capture_rgba(
        &mut self,
        requested_output: Option<&str>,
        overlay_cursor: bool,
    ) -> anyhow::Result<CapturedFrame> {
        let target_idx = match requested_output {
            Some(name) => self
                .app
                .outputs
                .iter()
                .position(|o| o.name.as_deref() == Some(name))
                .with_context(|| format!("Wayland output `{name}` not found"))?,
            None => {
                if self.app.outputs.is_empty() {
                    bail!("Wayland compositor reported no `wl_output`");
                }
                0
            }
        };

        let wl_out = self.app.outputs[target_idx].wl_output.clone();
        let out_name = self.app.outputs[target_idx]
            .name
            .clone()
            .unwrap_or_else(|| format!("output-{target_idx}"));
        let out_scale = self.app.outputs[target_idx].scale.max(1);

        let manager = self
            .app
            .manager
            .as_ref()
            .context("screencopy manager not initialized")?
            .clone();
        let shm = self
            .app
            .shm
            .as_ref()
            .context("wl_shm not initialized")?
            .clone();
        let mgr_ver = self.app.manager_version;

        self.app.frame = FrameCaptureState::default();
        let cursor_flag = i32::from(overlay_cursor);
        let frame_obj = manager.capture_output(cursor_flag, &wl_out, &self.qh, ());

        while !self.app.frame.failed {
            if mgr_ver >= 3 {
                if self.app.frame.buffer_done {
                    break;
                }
            } else if !self.app.frame.candidates.is_empty() {
                break;
            }
            self.event_queue
                .blocking_dispatch(&mut self.app)
                .context("Wayland dispatch failed while awaiting screencopy buffer info")?;
        }

        if self.app.frame.failed {
            frame_obj.destroy();
            bail!("compositor failed screencopy before buffer allocation");
        }

        let chosen = pick_shm_candidate(&self.app.frame.candidates)
            .context("compositor offered no supported 32-bit SHM pixel format")?;

        let byte_len = (chosen.stride as usize)
            .checked_mul(chosen.height as usize)
            .context("screencopy frame size overflow")?;
        if byte_len == 0 {
            frame_obj.destroy();
            bail!("compositor reported zero-sized screencopy buffer");
        }

        let fd = create_shm_fd(byte_len)?;
        let pool = shm.create_pool(fd.as_fd(), i32::try_from(byte_len)?, &self.qh, ());
        let buffer = pool.create_buffer(
            0,
            i32::try_from(chosen.width)?,
            i32::try_from(chosen.height)?,
            i32::try_from(chosen.stride)?,
            chosen.format,
            &self.qh,
            (),
        );

        frame_obj.copy(&buffer);

        while !self.app.frame.ready && !self.app.frame.failed {
            self.event_queue
                .blocking_dispatch(&mut self.app)
                .context("Wayland dispatch failed while awaiting screencopy frame")?;
        }

        let failed = self.app.frame.failed;
        let y_invert = self.app.frame.y_invert;

        buffer.destroy();
        pool.destroy();
        frame_obj.destroy();
        let _ = self.event_queue.roundtrip(&mut self.app);

        if failed {
            bail!("compositor reported screencopy failure for `{out_name}`");
        }

        let rgba = read_shm_to_rgba(
            &fd,
            byte_len,
            chosen.format,
            chosen.width,
            chosen.height,
            chosen.stride,
            y_invert,
        )?;

        Ok(CapturedFrame {
            output_name: out_name,
            width: chosen.width,
            height: chosen.height,
            scale: out_scale,
            rgba,
        })
    }
}

/// Captures a single PNG screenshot and returns base64-encoded bytes with output geometry.
pub fn capture_screen_png(
    req: &CaptureRequest,
    target_output: Option<&str>,
    niri_meta: Option<&OutputInfo>,
) -> anyhow::Result<CaptureResponse> {
    let mut session = ScreencopySession::connect()?;
    let frame = session.capture_rgba(target_output, true)?;

    let physical_width = frame.width;
    let physical_height = frame.height;
    let (logical_width, logical_height, scale) = match niri_meta {
        Some(meta) => (meta.logical_width, meta.logical_height, meta.scale),
        None => {
            let s = f64::from(frame.scale.max(1));
            (
                (f64::from(physical_width) / s).round().max(1.0) as u32,
                (f64::from(physical_height) / s).round().max(1.0) as u32,
                s,
            )
        }
    };

    let desired_w = match req.max_width {
        Some(max_w) if max_w > 0 => max_w.min(physical_width),
        _ => logical_width.min(physical_width),
    }
    .max(1);

    let img = RgbaImage::from_raw(physical_width, physical_height, frame.rgba)
        .context("captured RGBA buffer size mismatch")?;

    let final_img = if desired_w != physical_width {
        let desired_h = ((u64::from(physical_height) * u64::from(desired_w))
            / u64::from(physical_width.max(1)))
        .max(1) as u32;
        DynamicImage::ImageRgba8(img)
            .resize_exact(desired_w, desired_h, FilterType::Triangle)
            .into_rgba8()
    } else {
        img
    };

    let image_width = final_img.width();
    let image_height = final_img.height();

    let mut png_bytes = Vec::with_capacity((image_width * image_height) as usize / 2);
    let encoder = PngEncoder::new(Cursor::new(&mut png_bytes));
    encoder
        .write_image(
            final_img.as_raw(),
            image_width,
            image_height,
            ColorType::Rgba8.into(),
        )
        .context("failed to encode PNG screenshot")?;

    let png_base64 = base64::engine::general_purpose::STANDARD.encode(&png_bytes);

    Ok(CaptureResponse {
        output: frame.output_name,
        mime_type: "image/png".into(),
        png_base64,
        image_width,
        image_height,
        logical_width,
        logical_height,
        physical_width,
        physical_height,
        scale,
    })
}

fn pick_shm_candidate(candidates: &[ShmCandidate]) -> Option<ShmCandidate> {
    let priority = [
        wl_shm::Format::Argb8888,
        wl_shm::Format::Xrgb8888,
        wl_shm::Format::Abgr8888,
        wl_shm::Format::Xbgr8888,
    ];
    for wanted in priority {
        if let Some(found) = candidates.iter().find(|c| c.format == wanted) {
            return Some(*found);
        }
    }
    None
}

fn create_shm_fd(size: usize) -> anyhow::Result<OwnedFd> {
    let fd = memfd_create(
        "ncu-screencopy",
        MFdFlags::MFD_CLOEXEC | MFdFlags::MFD_ALLOW_SEALING,
    )
    .context("memfd_create failed")?;
    ftruncate(&fd, i64::try_from(size)?).context("ftruncate on memfd failed")?;
    Ok(fd)
}

fn read_shm_to_rgba(
    fd: &OwnedFd,
    byte_len: usize,
    format: wl_shm::Format,
    width: u32,
    height: u32,
    stride: u32,
    y_invert: bool,
) -> anyhow::Result<Vec<u8>> {
    let len_nz = std::num::NonZeroUsize::new(byte_len).context("empty SHM buffer")?;
    let ptr = unsafe {
        mmap(
            None,
            len_nz,
            ProtFlags::PROT_READ,
            MapFlags::MAP_SHARED,
            fd,
            0,
        )
        .context("mmap on screencopy memfd failed")?
    };

    let raw = unsafe { std::slice::from_raw_parts(ptr.as_ptr().cast::<u8>(), byte_len) };
    let mut out = vec![0_u8; (width as usize) * (height as usize) * 4];
    let row_bytes = (width as usize) * 4;

    for dst_y in 0..(height as usize) {
        let src_y = if y_invert {
            (height as usize) - 1 - dst_y
        } else {
            dst_y
        };
        let src_start = src_y * (stride as usize);
        let src_row = &raw[src_start..src_start + row_bytes];
        let dst_start = dst_y * row_bytes;
        let dst_row = &mut out[dst_start..dst_start + row_bytes];

        match format {
            wl_shm::Format::Argb8888 => {
                for (src_px, dst_px) in src_row
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .zip(dst_row.as_chunks_mut::<4>().0.iter_mut())
                {
                    *dst_px = [src_px[2], src_px[1], src_px[0], src_px[3]];
                }
            }
            wl_shm::Format::Xrgb8888 => {
                for (src_px, dst_px) in src_row
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .zip(dst_row.as_chunks_mut::<4>().0.iter_mut())
                {
                    *dst_px = [src_px[2], src_px[1], src_px[0], 0xFF];
                }
            }
            wl_shm::Format::Abgr8888 => {
                dst_row.copy_from_slice(src_row);
            }
            wl_shm::Format::Xbgr8888 => {
                for (src_px, dst_px) in src_row
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .zip(dst_row.as_chunks_mut::<4>().0.iter_mut())
                {
                    *dst_px = [src_px[0], src_px[1], src_px[2], 0xFF];
                }
            }
            _ => {}
        }
    }

    unsafe {
        let _ = munmap(ptr, byte_len);
    }

    Ok(out)
}

impl Dispatch<wl_registry::WlRegistry, ()> for ScreencopyApp {
    fn event(
        state: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global {
            name,
            interface,
            version,
        } = event
        {
            match interface.as_str() {
                "wl_shm" => {
                    state.shm =
                        Some(registry.bind::<wl_shm::WlShm, _, _>(name, version.min(2), qh, ()));
                }
                "wl_output" => {
                    let idx = state.outputs.len();
                    let wl_output =
                        registry.bind::<wl_output::WlOutput, _, _>(name, version.min(4), qh, idx);
                    state.outputs.push(BoundOutput {
                        wl_output,
                        name: None,
                        mode_width: 0,
                        mode_height: 0,
                        scale: 1,
                    });
                }
                "zwlr_screencopy_manager_v1" => {
                    let bind_ver = version.min(3);
                    state.manager_version = bind_ver;
                    state.manager = Some(
                        registry.bind::<zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1, _, _>(
                            name,
                            bind_ver,
                            qh,
                            (),
                        ),
                    );
                }
                _ => {}
            }
        }
    }
}

impl Dispatch<wl_output::WlOutput, usize> for ScreencopyApp {
    fn event(
        state: &mut Self,
        _: &wl_output::WlOutput,
        event: wl_output::Event,
        idx: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(out) = state.outputs.get_mut(*idx) else {
            return;
        };
        match event {
            wl_output::Event::Name { name } => out.name = Some(name),
            wl_output::Event::Mode { width, height, .. } => {
                out.mode_width = width.max(0) as u32;
                out.mode_height = height.max(0) as u32;
            }
            wl_output::Event::Scale { factor } => out.scale = factor.max(1),
            _ => {}
        }
    }
}

impl Dispatch<wl_shm::WlShm, ()> for ScreencopyApp {
    fn event(
        _: &mut Self,
        _: &wl_shm::WlShm,
        _: wl_shm::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_shm_pool::WlShmPool, ()> for ScreencopyApp {
    fn event(
        _: &mut Self,
        _: &wl_shm_pool::WlShmPool,
        _: wl_shm_pool::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_buffer::WlBuffer, ()> for ScreencopyApp {
    fn event(
        _: &mut Self,
        _: &wl_buffer::WlBuffer,
        _: wl_buffer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1, ()> for ScreencopyApp {
    fn event(
        _: &mut Self,
        _: &zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1,
        _: zwlr_screencopy_manager_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<zwlr_screencopy_frame_v1::ZwlrScreencopyFrameV1, ()> for ScreencopyApp {
    fn event(
        state: &mut Self,
        frame: &zwlr_screencopy_frame_v1::ZwlrScreencopyFrameV1,
        event: zwlr_screencopy_frame_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            zwlr_screencopy_frame_v1::Event::Buffer {
                format,
                width,
                height,
                stride,
            } => {
                if let WEnum::Value(fmt) = format {
                    state.frame.candidates.push(ShmCandidate {
                        format: fmt,
                        width,
                        height,
                        stride,
                    });
                }
                if frame.version() < 3 {
                    state.frame.buffer_done = true;
                }
            }
            zwlr_screencopy_frame_v1::Event::BufferDone => {
                state.frame.buffer_done = true;
            }
            zwlr_screencopy_frame_v1::Event::Flags {
                flags: WEnum::Value(f),
            } => {
                state.frame.y_invert = f.contains(zwlr_screencopy_frame_v1::Flags::YInvert);
            }
            zwlr_screencopy_frame_v1::Event::Ready { .. } => {
                state.frame.ready = true;
            }
            zwlr_screencopy_frame_v1::Event::Failed => {
                state.frame.failed = true;
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_screencopy_produces_valid_png_when_wayland_present() -> anyhow::Result<()> {
        let env = ncu_core::env::discover_desktop_env();
        if env.wayland_display.is_none() {
            return Ok(());
        }
        let resp = capture_screen_png(
            &CaptureRequest {
                output: None,
                max_width: Some(640),
            },
            None,
            None,
        )?;

        assert_eq!(resp.mime_type, "image/png");
        assert!(resp.image_width > 0 && resp.image_width <= 640);
        assert!(resp.image_height > 0);
        let decoded = base64::engine::general_purpose::STANDARD.decode(&resp.png_base64)?;
        assert!(decoded.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]));
        Ok(())
    }
}
