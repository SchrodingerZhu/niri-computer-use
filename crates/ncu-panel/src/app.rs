//! The control panel: an iced daemon that hosts the computer-use daemon core,
//! one drawing-sheet window, the tray icon, and the agent pill child process.

use std::path::PathBuf;
use std::process::{Child, Command};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use iced::animation::Animation;
use iced::futures::Stream;
use iced::mouse;
use iced::widget::canvas::{self, Canvas, Event, Geometry};
use iced::window;
use iced::{Element, Fill, Rectangle, Renderer, Subscription, Task, Theme};
use ncu_core::{
    CapabilityPatch, DaemonSnapshot, LeaseState, ResolveApprovalParams, SessionCapabilities,
    VirtualCameraAction, VoiceConfigPatch,
};
use ncu_daemon::{DaemonCore, UiSignal};
use tokio::sync::mpsc;
use uuid::Uuid;

use crate::metrics::{Pulse, Sampler};
use crate::pen::{self, Fit, Ink, Pen, SHEET_H, SHEET_W};
use crate::sheets;
use crate::tray::{self, TrayCmd};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SheetId {
    Index,
    Pulse,
    Backup,
    Agent,
    Scheduler,
    Power,
    Hardware,
    Nixos,
}

impl SheetId {
    pub const ALL: [SheetId; 8] = [
        SheetId::Index,
        SheetId::Pulse,
        SheetId::Backup,
        SheetId::Agent,
        SheetId::Scheduler,
        SheetId::Power,
        SheetId::Hardware,
        SheetId::Nixos,
    ];

    pub fn name(self) -> &'static str {
        match self {
            SheetId::Index => "INDEX",
            SheetId::Pulse => "PULSE",
            SheetId::Backup => "BACKUP",
            SheetId::Agent => "AGENT",
            SheetId::Scheduler => "SCHEDULER",
            SheetId::Power => "POWER",
            SheetId::Hardware => "HARDWARE",
            SheetId::Nixos => "NIXOS",
        }
    }

    pub fn number(self) -> usize {
        Self::ALL.iter().position(|s| *s == self).unwrap_or(0) + 1
    }

    pub fn ready(self) -> bool {
        matches!(self, SheetId::Index | SheetId::Pulse | SheetId::Agent)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cap {
    Capture,
    Atspi,
    Input,
    Camera,
}

impl Cap {
    pub const ALL: [Cap; 4] = [Cap::Capture, Cap::Atspi, Cap::Input, Cap::Camera];

    pub fn get(self, c: &SessionCapabilities) -> bool {
        match self {
            Cap::Capture => c.allow_capture,
            Cap::Atspi => c.allow_atspi,
            Cap::Input => c.allow_input,
            Cap::Camera => c.allow_virtual_camera,
        }
    }

    pub fn patch(self, on: bool) -> CapabilityPatch {
        let mut p = CapabilityPatch::default();
        match self {
            Cap::Capture => p.allow_capture = Some(on),
            Cap::Atspi => p.allow_atspi = Some(on),
            Cap::Input => p.allow_input = Some(on),
            Cap::Camera => p.allow_virtual_camera = Some(on),
        }
        p
    }
}

/// Durations offered when starting a session, in minutes (`None` = no limit).
pub const DURATIONS: [Option<u64>; 4] = [Some(15), Some(30), Some(60), None];

/// Something clickable on a sheet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Hit {
    Sheet(SheetId),
    Duration(usize),
    Start,
    Pause,
    Resume,
    Stop,
    Cap(Cap),
    Approve(Uuid, bool),
    Mute,
    Camera,
}

#[derive(Debug, Clone)]
pub enum Message {
    Snapshot(Box<DaemonSnapshot>),
    Signal(UiSignal),
    Tray(TrayCmd),
    Sample,
    Frame(Instant),
    Hit(Hit),
    WindowClosed(window::Id),
    CloseRequested(window::Id),
    Opened,
    Done,
    Dark(bool),
    Exit,
}

static CORE: OnceLock<Arc<DaemonCore>> = OnceLock::new();
static UI_RX: Mutex<Option<mpsc::UnboundedReceiver<UiSignal>>> = Mutex::new(None);

pub struct Boot {
    pub core: Arc<DaemonCore>,
    pub ui_rx: mpsc::UnboundedReceiver<UiSignal>,
    pub socket_path: PathBuf,
    pub minimized: bool,
}

pub struct Panel {
    core: Arc<DaemonCore>,
    socket_path: PathBuf,
    pub snap: DaemonSnapshot,
    pub pulse: Pulse,
    pub prev_pulse: Pulse,
    sampler: Sampler,
    last_sample: Instant,
    pub sampled_at: Instant,
    window: Option<window::Id>,
    pub sheet: SheetId,
    pub drawn_at: Instant,
    pub now: Instant,
    pub duration: usize,
    pub caps: [Animation<bool>; 4],
    pub mute: Animation<bool>,
    pub dark: Animation<bool>,
    pill: Option<Child>,
    exiting: bool,
}

impl Panel {
    pub fn boot(b: Boot) -> (Self, Task<Message>) {
        let _ = CORE.set(Arc::clone(&b.core));
        if let Ok(mut g) = UI_RX.lock() {
            *g = Some(b.ui_rx);
        }
        let now = Instant::now();
        let mut sampler = Sampler::new();
        let pulse = sampler.sample(1.0);
        let anim = |v: bool| Animation::new(v).duration(Duration::from_millis(420));
        let snap = b.core.subscribe().borrow().clone();
        let mut panel = Self {
            core: b.core,
            socket_path: b.socket_path,
            snap,
            prev_pulse: pulse.clone(),
            pulse,
            sampler,
            last_sample: now,
            sampled_at: now,
            window: None,
            sheet: std::env::var("NCU_PANEL_SHEET")
                .ok()
                .and_then(|v| {
                    SheetId::ALL
                        .into_iter()
                        .find(|s| s.name().eq_ignore_ascii_case(&v))
                })
                .unwrap_or(SheetId::Pulse),
            drawn_at: now,
            now,
            duration: 1,
            caps: [anim(true), anim(true), anim(true), anim(false)],
            mute: anim(false),
            dark: Animation::new(false).duration(Duration::from_millis(900)),
            pill: None,
            exiting: false,
        };
        let task = if b.minimized {
            Task::none()
        } else {
            panel.open_window()
        };
        (panel, task)
    }

    fn open_window(&mut self) -> Task<Message> {
        if let Some(id) = self.window {
            return window::gain_focus(id);
        }
        let settings = window::Settings {
            size: iced::Size::new(1200.0, 780.0),
            min_size: Some(iced::Size::new(860.0, 560.0)),
            platform_specific: window::settings::PlatformSpecific {
                application_id: ncu_core::APP_ID.into(),
                ..Default::default()
            },
            exit_on_close_request: false,
            ..Default::default()
        };
        let (id, open) = window::open(settings);
        self.window = Some(id);
        self.drawn_at = Instant::now();
        open.map(|_| Message::Opened)
    }

    pub fn title(&self, _id: window::Id) -> String {
        ncu_core::MAIN_WINDOW_TITLE.into()
    }

    pub fn lease_caps(&self) -> Option<&SessionCapabilities> {
        match &self.snap.lease {
            LeaseState::Active { capabilities, .. } | LeaseState::Paused { capabilities, .. } => {
                Some(capabilities)
            }
            _ => None,
        }
    }

    fn act<F, Fut>(&self, f: F) -> Task<Message>
    where
        F: FnOnce(Arc<DaemonCore>) -> Fut,
        Fut: std::future::Future<Output = DaemonSnapshot> + Send + 'static,
    {
        Task::perform(f(Arc::clone(&self.core)), |_| Message::Done)
    }

    pub fn update(&mut self, msg: Message) -> Task<Message> {
        match msg {
            Message::Snapshot(snap) => {
                let now = Instant::now();
                if let Some(c) = match &snap.lease {
                    LeaseState::Active { capabilities, .. }
                    | LeaseState::Paused { capabilities, .. } => Some(capabilities.clone()),
                    _ => None,
                } {
                    for (i, cap) in Cap::ALL.iter().enumerate() {
                        let v = cap.get(&c);
                        if self.caps[i].value() != v {
                            self.caps[i].go_mut(v, now);
                        }
                    }
                }
                if self.mute.value() != snap.voice.muted {
                    self.mute.go_mut(snap.voice.muted, now);
                }
                self.snap = *snap;
                self.sync_pill();
                Task::none()
            }
            Message::Signal(sig) => match sig {
                UiSignal::OpenDashboard => self.open_window(),
                UiSignal::ApprovalArrived => {
                    self.sheet = SheetId::Agent;
                    self.drawn_at = Instant::now();
                    self.open_window()
                }
            },
            Message::Tray(cmd) => match cmd {
                TrayCmd::Open => self.open_window(),
                TrayCmd::Pause => self.act(|c| async move { c.pause_session().await }),
                TrayCmd::Resume => self.act(|c| async move { c.resume_session().await }),
                TrayCmd::Stop => self.act(|c| async move { c.stop_session().await }),
                TrayCmd::ToggleMute => {
                    let muted = !self.snap.voice.muted;
                    self.act(move |c| async move {
                        c.update_voice_from_ui(VoiceConfigPatch {
                            muted: Some(muted),
                            ..Default::default()
                        })
                        .await
                    })
                }
                TrayCmd::Quit => self.quit(),
            },
            Message::Sample => {
                let now = Instant::now();
                let dt = now.duration_since(self.last_sample).as_secs_f64();
                self.last_sample = now;
                self.prev_pulse = std::mem::take(&mut self.pulse);
                self.pulse = self.sampler.sample(dt);
                self.sampled_at = now;
                self.now = now;
                Task::none()
            }
            Message::Frame(now) => {
                self.now = now;
                Task::none()
            }
            Message::Hit(hit) => self.on_hit(hit),
            Message::Opened => Task::none(),
            Message::CloseRequested(id) => {
                // Closing the window hides the panel; the daemon keeps running in the tray.
                window::close(id)
            }
            Message::WindowClosed(id) => {
                if self.window == Some(id) {
                    self.window = None;
                }
                Task::none()
            }
            Message::Done => Task::none(),
            Message::Dark(d) => {
                if self.dark.value() != d {
                    self.dark.go_mut(d, Instant::now());
                }
                Task::none()
            }
            Message::Exit => iced::exit(),
        }
    }

    fn on_hit(&mut self, hit: Hit) -> Task<Message> {
        match hit {
            Hit::Sheet(s) => {
                if self.sheet != s {
                    self.sheet = s;
                    self.drawn_at = Instant::now();
                }
                Task::none()
            }
            Hit::Duration(i) => {
                self.duration = i.min(DURATIONS.len() - 1);
                Task::none()
            }
            Hit::Start => {
                let secs = DURATIONS[self.duration].map(|m| m * 60);
                self.act(move |c| async move {
                    c.start_session(secs, SessionCapabilities::default(), None)
                        .await
                })
            }
            Hit::Pause => self.act(|c| async move { c.pause_session().await }),
            Hit::Resume => self.act(|c| async move { c.resume_session().await }),
            Hit::Stop => self.act(|c| async move { c.stop_session().await }),
            Hit::Cap(cap) => {
                let on = !self.lease_caps().is_some_and(|c| cap.get(c));
                let patch = cap.patch(on);
                self.act(move |c| async move { c.update_capabilities(patch).await })
            }
            Hit::Approve(id, approved) => {
                let params = ResolveApprovalParams {
                    id: Some(id),
                    approved,
                    duration_secs: None,
                    capabilities: None,
                    note: None,
                };
                self.act(move |c| async move { c.resolve_approval(params).await })
            }
            Hit::Mute => {
                let muted = !self.snap.voice.muted;
                self.act(move |c| async move {
                    c.update_voice_from_ui(VoiceConfigPatch {
                        muted: Some(muted),
                        ..Default::default()
                    })
                    .await
                })
            }
            Hit::Camera => {
                let action = if self.snap.virtual_camera.running {
                    VirtualCameraAction::Stop
                } else {
                    VirtualCameraAction::Start
                };
                self.act(
                    move |c| async move { c.handle_ui_virtual_camera(action, None, None).await },
                )
            }
        }
    }

    fn quit(&mut self) -> Task<Message> {
        if self.exiting {
            return Task::none();
        }
        self.exiting = true;
        self.kill_pill();
        let core = Arc::clone(&self.core);
        let sock = self.socket_path.clone();
        Task::perform(
            async move {
                core.shutdown().await;
                ncu_daemon::cleanup_socket_file(&sock);
            },
            |_| Message::Exit,
        )
    }

    /// Runs the layer-shell pill as a child process while a session or approval is live.
    fn sync_pill(&mut self) {
        let want = !matches!(self.snap.lease, LeaseState::Stopped)
            || !self.snap.pending_approvals.is_empty();
        if let Some(child) = &mut self.pill
            && let Ok(Some(_)) = child.try_wait()
        {
            self.pill = None;
        }
        match (want, self.pill.is_some()) {
            (true, false) => {
                let exe =
                    std::env::current_exe().unwrap_or_else(|_| "niri-computer-use-gui".into());
                match Command::new(exe)
                    .arg("--pill")
                    .arg("--socket")
                    .arg(&self.socket_path)
                    .spawn()
                {
                    Ok(child) => self.pill = Some(child),
                    Err(err) => tracing::warn!("could not start the agent pill: {err}"),
                }
            }
            (false, true) => self.kill_pill(),
            _ => {}
        }
    }

    fn kill_pill(&mut self) {
        if let Some(mut child) = self.pill.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    fn animating(&self) -> bool {
        let now = Instant::now();
        now.duration_since(self.drawn_at) < sheets::DRAW_IN
            || now.duration_since(self.sampled_at) < sheets::TWEEN
            || self.caps.iter().any(|a| a.is_animating(now))
            || self.mute.is_animating(now)
            || self.dark.is_animating(now)
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let mut subs = vec![
            Subscription::run(snapshots).map(|s| Message::Snapshot(Box::new(s))),
            Subscription::run(ui_signals).map(Message::Signal),
            Subscription::run(tray::commands).map(Message::Tray),
            Subscription::run(crate::appearance::dark_mode).map(Message::Dark),
            window::close_requests().map(Message::CloseRequested),
            window::close_events().map(Message::WindowClosed),
        ];
        if self.window.is_some() {
            if self.sheet == SheetId::Pulse {
                subs.push(iced::time::every(Duration::from_secs(1)).map(|_| Message::Sample));
            }
            if self.sheet == SheetId::Agent && !matches!(self.snap.lease, LeaseState::Stopped) {
                subs.push(iced::time::every(Duration::from_secs(1)).map(Message::Frame));
            }
            if self.animating() {
                subs.push(window::frames().map(Message::Frame));
            }
        }
        Subscription::batch(subs)
    }

    pub fn view(&self, _id: window::Id) -> Element<'_, Message> {
        Canvas::new(SheetCanvas { panel: self })
            .width(Fill)
            .height(Fill)
            .into()
    }

    pub fn theme(&self, _id: window::Id) -> Theme {
        if self.dark.value() {
            Theme::Dark
        } else {
            Theme::Light
        }
    }
}

fn snapshots() -> impl Stream<Item = DaemonSnapshot> {
    iced::stream::channel(4, async |mut out| {
        use iced::futures::SinkExt;
        let Some(core) = CORE.get() else { return };
        let mut rx = core.subscribe();
        loop {
            let snap = rx.borrow_and_update().clone();
            if out.send(snap).await.is_err() || rx.changed().await.is_err() {
                break;
            }
        }
    })
}

fn ui_signals() -> impl Stream<Item = UiSignal> {
    iced::stream::channel(4, async |mut out| {
        use iced::futures::SinkExt;
        let rx = UI_RX.lock().ok().and_then(|mut g| g.take());
        let Some(mut rx) = rx else { return };
        while let Some(sig) = rx.recv().await {
            if out.send(sig).await.is_err() {
                break;
            }
        }
    })
}

/// Canvas program that draws the current sheet and turns clicks into [`Hit`]s.
struct SheetCanvas<'a> {
    panel: &'a Panel,
}

#[derive(Default)]
struct CanvasState {
    hover: Option<Hit>,
}

impl SheetCanvas<'_> {
    fn hit_at(&self, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Hit> {
        let pos = cursor.position_in(bounds)?;
        let p = Fit::new(bounds.size(), SHEET_W, SHEET_H).to_sheet(pos);
        sheets::regions(self.panel)
            .into_iter()
            .find(|(r, _)| r.contains(p))
            .map(|(_, h)| h)
    }
}

impl canvas::Program<Message> for SheetCanvas<'_> {
    type State = CanvasState;

    fn update(
        &self,
        state: &mut CanvasState,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        match event {
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                let h = self.hit_at(bounds, cursor);
                if h != state.hover {
                    state.hover = h;
                    return Some(canvas::Action::request_redraw());
                }
                None
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => self
                .hit_at(bounds, cursor)
                .map(|h| canvas::Action::publish(Message::Hit(h)).and_capture()),
            _ => None,
        }
    }

    fn draw(
        &self,
        state: &CanvasState,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = pen::frame(renderer, bounds);
        let fit = Fit::new(bounds.size(), SHEET_W, SHEET_H);
        {
            let t = self.panel.dark.interpolate(0.0, 1.0, Instant::now());
            let mut pen = Pen::new(&mut frame, Ink::for_dark(t), fit);
            pen.paper(bounds.size());
            sheets::draw(&mut pen, self.panel, state.hover);
        }
        vec![frame.into_geometry()]
    }

    fn mouse_interaction(
        &self,
        state: &CanvasState,
        _bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if state.hover.is_some() {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::default()
        }
    }
}
