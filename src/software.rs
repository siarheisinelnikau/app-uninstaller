//! egui -> CPU rasterizer -> retained bitmap -> Win32 GDI. No graphics API context.
use crate::{
    instance::InstanceGuard,
    repaint::{Repaint, SceneCache},
    ui::Desktop,
    window_placement::Placement,
};
use anyhow::Result;
use egui_software_backend::{BufferMutRef, ColorFieldOrder, EguiSoftwareRender};
use std::{
    num::NonZeroU32,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
use winit::{
    application::ApplicationHandler,
    dpi::LogicalSize,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy, OwnedDisplayHandle},
    window::{Window, WindowId},
};

enum Event {
    Repaint { when: Instant, pass: u64 },
    Access(egui_winit::accesskit_winit::Event),
    WorkerActivity,
    DiagnosticExit,
    DiagnosticVisibility(bool),
    DiagnosticMinimize,
}
impl From<egui_winit::accesskit_winit::Event> for Event {
    fn from(event: egui_winit::accesskit_winit::Event) -> Self {
        Self::Access(event)
    }
}

struct Canvas {
    surface: softbuffer::Surface<OwnedDisplayHandle, Rc<Window>>,
    _context: softbuffer::Context<OwnedDisplayHandle>,
    window: Rc<Window>,
    input: egui_winit::State,
    desktop: Desktop,
    renderer: EguiSoftwareRender,
    cache: SceneCache,
    pixels: Vec<[u8; 4]>,
    bitmap: Vec<u32>,
    size: [u32; 2],
    occluded: bool,
    needs_exposure: bool,
    initial_show_pending: bool,
    first_splash_present: Option<Instant>,
    activation_restore_started: Option<Instant>,
    placement: Option<Placement>,
    normal_frame_presented: bool,
    /// The window is shown cloaked until its first frame reaches it.
    cloaked: bool,
}
impl Canvas {
    fn remember_placement(&mut self) {
        if self.normal_frame_presented
            && let Some(placement) = &mut self.placement
        {
            placement.remember(&self.window);
        }
    }

    fn visible(&self) -> bool {
        let size = self.window.inner_size();
        !self.occluded
            && self.window.is_visible() != Some(false)
            && self.window.is_minimized() != Some(true)
            && size.width > 0
            && size.height > 0
    }
}
#[derive(Default)]
struct Counters {
    ui: AtomicU64,
    raster: AtomicU64,
    presents: AtomicU64,
    cache_presents: AtomicU64,
    equal: AtomicU64,
    wakeups: AtomicU64,
    frame_micros: AtomicU64,
    max_frame_micros: AtomicU64,
    repaint_events: AtomicU64,
    input_events: AtomicU64,
    visible: AtomicBool,
    phase: AtomicU64,
    splash_presents: AtomicU64,
    splash_visible_millis: AtomicU64,
    activation_messages: AtomicU64,
    activation_requests: AtomicU64,
    restored_by_activation: AtomicU64,
    activation_restore_presents: AtomicU64,
    activation_restore_ms: AtomicU64,
}

enum Fixture {
    Removal,
    FastLaunch,
    Session {
        settings: crate::settings::Settings,
        reduce_motion: bool,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Lifecycle {
    Live,
    ShowHide,
    Relaunch,
}

struct Host {
    ctx: egui::Context,
    proxy: EventLoopProxy<Event>,
    canvas: Option<Canvas>,
    repaint: Repaint,
    counters: Arc<Counters>,
    error: Option<String>,
    next_frame: Instant,
    frame_interval: Duration,
    urgent: bool,
    instance: Option<InstanceGuard>,
    cleanup: Option<PathBuf>,
    fixture: Option<Fixture>,
    lifecycle: Lifecycle,
    recording: Option<crate::capture::StartupRecording>,
}
impl Host {
    fn create(&mut self, event_loop: &ActiveEventLoop) -> Result<()> {
        let live = self.fixture.is_none();
        let icon = crate::branding::window_icon();
        let icon = winit::window::Icon::from_rgba(icon.rgba, icon.width, icon.height)?;
        let window = Rc::new(
            event_loop.create_window(
                Window::default_attributes()
                    .with_title("AppUninstaller")
                    .with_visible(false)
                    .with_active(live)
                    .with_inner_size(LogicalSize::new(1120., 760.))
                    .with_min_inner_size(LogicalSize::new(900., 620.))
                    .with_window_icon(Some(icon.clone())),
            )?,
        );
        let placement = self
            .instance
            .as_ref()
            .map(|session| Placement::restore(session.profile.clone(), &window));
        // winit's generic window icon sets ICON_SMALL; set ICON_BIG for taskbar/Alt-Tab.
        use winit::platform::windows::WindowExtWindows;
        window.set_taskbar_icon(Some(icon));
        let context = softbuffer::Context::new(event_loop.owned_display_handle())
            .map_err(|error| anyhow::anyhow!(error.to_string()))?;
        let surface = softbuffer::Surface::new(&context, window.clone())
            .map_err(|error| anyhow::anyhow!(error.to_string()))?;
        let mut input = egui_winit::State::new(
            self.ctx.clone(),
            egui::ViewportId::ROOT,
            event_loop,
            Some(window.scale_factor() as f32),
            window.theme(),
            Some(8192),
        );
        input.init_accesskit(event_loop, &window, self.proxy.clone());
        if !live {
            // The quiet diagnostic must not steal focus or consume unrelated mouse input.
            window
                .set_cursor_hittest(false)
                .map_err(|error| anyhow::anyhow!(error.to_string()))?;
        }
        self.frame_interval = monitor_interval(&window);
        let desktop = match &self.fixture {
            Some(Fixture::FastLaunch) => {
                let mut desktop = Desktop::preview(&self.ctx, "applications")?;
                desktop.preview_fast_launch();
                desktop
            }
            Some(Fixture::Removal) => {
                let mut desktop = Desktop::preview(&self.ctx, "applications-removal-load")?;
                desktop.use_live_preview_clock();
                desktop
            }
            Some(Fixture::Session {
                settings,
                reduce_motion,
            }) => {
                let mut desktop = Desktop::preview(&self.ctx, "applications")?;
                desktop.preview_session(settings.clone(), *reduce_motion);
                desktop
            }
            None => {
                let proxy = self.proxy.clone();
                Desktop::new(
                    &self.ctx,
                    self.instance
                        .clone()
                        .expect("Live desktop holds the instance lock"),
                    move || {
                        // Background results can arrive before egui has run its first frame.
                        let _ = proxy.send_event(Event::WorkerActivity);
                    },
                )
            }
        };
        if let Some(instance) = &self.instance {
            instance.activation.publish_window(&window)?;
        }
        self.canvas = Some(Canvas {
            surface,
            _context: context,
            window,
            input,
            desktop,
            renderer: EguiSoftwareRender::new(ColorFieldOrder::Bgra),
            cache: SceneCache::default(),
            pixels: vec![],
            bitmap: vec![],
            size: [0, 0],
            occluded: false,
            needs_exposure: true,
            initial_show_pending: true,
            first_splash_present: None,
            activation_restore_started: None,
            placement,
            normal_frame_presented: false,
            cloaked: false,
        });
        Ok(())
    }
    fn redraw(&mut self, event_loop: &ActiveEventLoop) -> Result<()> {
        let Some(canvas) = &mut self.canvas else {
            return Ok(());
        };
        if !canvas.visible() {
            self.repaint.queued = false;
            return Ok(());
        }
        let now = Instant::now();
        let requested = self.repaint.queued;
        self.repaint.queued = false;
        let size = canvas.window.inner_size();
        let size = [size.width, size.height];
        let mut changed = false;
        let mut input_started = now;
        if (self.repaint.needs_ui(now) && (self.urgent || now >= self.next_frame))
            || canvas.bitmap.is_empty()
            || size != canvas.size
        {
            self.urgent = false;
            self.next_frame = now + self.frame_interval;
            self.repaint.begin_frame(now);
            let info = canvas
                .input
                .egui_input_mut()
                .viewports
                .entry(egui::ViewportId::ROOT)
                .or_default();
            egui_winit::update_viewport_info(info, &self.ctx, &canvas.window, false);
            input_started = Instant::now();
            let input = canvas.input.take_egui_input(&canvas.window);
            let output = self.ctx.run(input, |ctx| canvas.desktop.update(ctx));
            self.counters.ui.fetch_add(1, Ordering::Relaxed);
            canvas
                .input
                .handle_platform_output(&canvas.window, output.platform_output);
            if let Some(viewport) = output.viewport_output.get(&egui::ViewportId::ROOT) {
                if viewport
                    .commands
                    .iter()
                    .any(|command| matches!(command, egui::ViewportCommand::Close))
                {
                    event_loop.exit();
                    return Ok(());
                }
                let mut info = egui::ViewportInfo::default();
                let mut actions = vec![];
                egui_winit::process_viewport_commands(
                    &self.ctx,
                    &mut info,
                    viewport.commands.clone(),
                    &canvas.window,
                    &mut actions,
                );
                if let Some(when) = Instant::now().checked_add(viewport.repaint_delay) {
                    self.repaint.request_at(when);
                }
            }
            changed = canvas.cache.changed(
                &output.shapes,
                size,
                output.pixels_per_point,
                !output.textures_delta.is_empty(),
            );
            if changed {
                canvas
                    .cache
                    .store(output.shapes, size, output.pixels_per_point);
                let primitives = self
                    .ctx
                    .tessellate(canvas.cache.shapes().to_vec(), output.pixels_per_point);
                let count = size[0] as usize * size[1] as usize;
                canvas.pixels.resize(count, [0, 0, 0, 255]);
                canvas.renderer.render(
                    &mut BufferMutRef::new(&mut canvas.pixels, size[0] as usize, size[1] as usize),
                    &primitives,
                    &output.textures_delta,
                    output.pixels_per_point,
                );
                canvas.bitmap.resize(count, 0);
                for (target, pixel) in canvas.bitmap.iter_mut().zip(&canvas.pixels) {
                    *target = u32::from_le_bytes([pixel[0], pixel[1], pixel[2], 0]);
                }
                self.counters.raster.fetch_add(1, Ordering::Relaxed);
            } else {
                self.counters.equal.fetch_add(1, Ordering::Relaxed);
            }
        }
        // OS exposure needs the retained bitmap. Unchanged input does not need a blit.
        if changed || !requested || canvas.needs_exposure {
            if canvas.size != size {
                canvas
                    .surface
                    .resize(
                        NonZeroU32::new(size[0]).unwrap(),
                        NonZeroU32::new(size[1]).unwrap(),
                    )
                    .map_err(|error| anyhow::anyhow!(error.to_string()))?;
                canvas.size = size;
            }
            let mut buffer = canvas
                .surface
                .buffer_mut()
                .map_err(|error| anyhow::anyhow!(error.to_string()))?;
            buffer.copy_from_slice(&canvas.bitmap);
            buffer
                .present()
                .map_err(|error| anyhow::anyhow!(error.to_string()))?;
            canvas.needs_exposure = false;
            if canvas.cloaked {
                canvas.cloaked = false;
                reveal(&canvas.window);
            }
            self.counters.presents.fetch_add(1, Ordering::Relaxed);
            let presenting_splash = canvas.desktop.splash_drawn();
            let presented_at = Instant::now();
            if !presenting_splash && !canvas.normal_frame_presented {
                canvas.normal_frame_presented = true;
                canvas.remember_placement();
            }
            if let Some(started) = canvas.activation_restore_started.take() {
                self.counters
                    .activation_restore_presents
                    .fetch_add(1, Ordering::Relaxed);
                self.counters.activation_restore_ms.store(
                    presented_at.duration_since(started).as_millis() as u64,
                    Ordering::Relaxed,
                );
            }
            if presenting_splash {
                if canvas.first_splash_present.is_none() {
                    canvas.first_splash_present = Some(presented_at);
                    canvas
                        .desktop
                        .splash_presented(&self.ctx, presented_at.duration_since(input_started));
                }
                self.counters
                    .splash_presents
                    .fetch_add(1, Ordering::Relaxed);
            } else if let Some(first) = canvas.first_splash_present.take() {
                self.counters.splash_visible_millis.store(
                    presented_at.duration_since(first).as_millis() as u64,
                    Ordering::Relaxed,
                );
            }
            if let Some(recording) = &mut self.recording {
                recording.presented(presented_at, size, presenting_splash, &canvas.pixels);
            }
            if !changed {
                self.counters.cache_presents.fetch_add(1, Ordering::Relaxed);
            }
        }
        let micros = now.elapsed().as_micros() as u64;
        self.counters
            .frame_micros
            .fetch_add(micros, Ordering::Relaxed);
        self.counters
            .max_frame_micros
            .fetch_max(micros, Ordering::Relaxed);
        Ok(())
    }
    fn fail(&mut self, event_loop: &ActiveEventLoop, error: anyhow::Error) {
        self.error = Some(format!("{error:#}"));
        event_loop.exit();
    }
}
impl ApplicationHandler<Event> for Host {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.canvas.is_none()
            && let Err(error) = self.create(event_loop)
        {
            self.fail(event_loop, error);
        }
    }
    fn new_events(&mut self, _: &ActiveEventLoop, _: winit::event::StartCause) {
        self.counters.wakeups.fetch_add(1, Ordering::Relaxed);
    }
    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: Event) {
        // Drain bounded worker results without constructing a hidden UI. This also
        // keeps downloads/progress and a user-requested updater exit from blocking.
        if let Some(canvas) = &mut self.canvas {
            if canvas.desktop.receive_background(&self.ctx) {
                self.repaint.invalidate();
            }
            if canvas.desktop.exit_requested() {
                event_loop.exit();
                return;
            }
        }
        match event {
            Event::Repaint { when, pass } => {
                self.counters.repaint_events.fetch_add(1, Ordering::Relaxed);
                let current = self.ctx.cumulative_pass_nr();
                if current == pass || current == pass + 1 {
                    self.repaint.request_at(when);
                }
            }
            Event::Access(event) => {
                if let Some(canvas) = &mut self.canvas {
                    match event.window_event {
                        egui_winit::accesskit_winit::WindowEvent::InitialTreeRequested => {
                            self.ctx.enable_accesskit();
                            self.repaint.invalidate();
                        }
                        egui_winit::accesskit_winit::WindowEvent::ActionRequested(request) => {
                            canvas.input.on_accesskit_action_request(request);
                            self.repaint.invalidate();
                        }
                        egui_winit::accesskit_winit::WindowEvent::AccessibilityDeactivated => {}
                    }
                }
            }
            Event::WorkerActivity => {}
            Event::DiagnosticExit => event_loop.exit(),
            Event::DiagnosticMinimize => {
                if let Some(canvas) = &mut self.canvas {
                    canvas.window.set_minimized(true);
                    self.repaint.queued = false;
                    self.counters.phase.store(1, Ordering::Relaxed);
                }
            }
            Event::DiagnosticVisibility(visible) => {
                if let Some(canvas) = &mut self.canvas {
                    canvas.window.set_visible(visible);
                    canvas.occluded = false;
                    self.repaint.queued = false;
                    self.counters
                        .phase
                        .store(if visible { 2 } else { 1 }, Ordering::Relaxed);
                    if visible {
                        canvas.needs_exposure = true;
                        self.repaint.invalidate();
                    }
                }
            }
        }
    }
    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(canvas) = &mut self.canvas else {
            return;
        };
        if canvas.window.id() != id {
            return;
        }
        let response = canvas.input.on_window_event(&canvas.window, &event);
        if matches!(
            event,
            WindowEvent::CursorMoved { .. }
                | WindowEvent::MouseInput { .. }
                | WindowEvent::KeyboardInput { .. }
                | WindowEvent::MouseWheel { .. }
        ) {
            self.counters.input_events.fetch_add(1, Ordering::Relaxed);
        }
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::RedrawRequested => {
                if let Err(error) = self.redraw(event_loop) {
                    self.fail(event_loop, error);
                }
            }
            WindowEvent::Occluded(occluded) => {
                canvas.occluded = occluded;
                if !occluded {
                    canvas.needs_exposure = true;
                    self.repaint.invalidate();
                }
            }
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                canvas.remember_placement();
                canvas.needs_exposure = true;
                self.urgent = true;
                self.repaint.invalidate()
            }
            WindowEvent::Moved(_) => {
                canvas.remember_placement();
                self.frame_interval = monitor_interval(&canvas.window);
                if response.repaint {
                    self.repaint.invalidate();
                }
            }
            WindowEvent::MouseInput { .. }
            | WindowEvent::KeyboardInput { .. }
            | WindowEvent::Ime(_) => {
                self.urgent = true;
                if response.repaint {
                    self.repaint.invalidate();
                }
            }
            _ => {
                if response.repaint {
                    self.repaint.invalidate();
                }
            }
        }
    }
    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(canvas) = &mut self.canvas
            && canvas.initial_show_pending
        {
            canvas.desktop.receive_background(&self.ctx);
            if canvas.desktop.launch_ready() {
                canvas.initial_show_pending = false;
                canvas.occluded = false;
                // Windows would otherwise show the new window's unpainted client area until the
                // first frame arrives.
                canvas.cloaked = set_cloak(&canvas.window, true);
                canvas.window.set_visible(true);
                self.repaint.invalidate();
                if let Some(directory) = self.cleanup.take() {
                    crate::updater::cleanup_pending(directory);
                }
            }
        }
        if let Some(canvas) = &mut self.canvas
            && !canvas.initial_show_pending
            && let Some(instance) = &self.instance
            && instance.activation.take_request()
        {
            self.counters
                .activation_requests
                .fetch_add(1, Ordering::Relaxed);
            let requested_at = Instant::now();
            let minimized = canvas.window.is_minimized() == Some(true);
            let hidden = canvas.window.is_visible() == Some(false);
            if hidden {
                canvas.window.set_visible(true);
            }
            if minimized {
                canvas.window.set_minimized(false);
            }
            crate::instance::request_foreground(&canvas.window);
            if minimized || hidden {
                canvas.occluded = false;
                canvas.needs_exposure = true;
                self.repaint.invalidate();
                canvas.activation_restore_started = Some(requested_at);
            }
            if minimized && canvas.window.is_minimized() == Some(false) {
                self.counters
                    .restored_by_activation
                    .fetch_add(1, Ordering::Relaxed);
                if self.lifecycle == Lifecycle::Relaunch {
                    self.counters.phase.store(2, Ordering::Relaxed);
                }
            }
        }
        let visible = self.canvas.as_ref().is_some_and(Canvas::visible);
        self.counters.visible.store(visible, Ordering::Relaxed);
        let now = Instant::now();
        let ready = self.urgent || now >= self.next_frame;
        if ready
            && self.repaint.queue(now, visible)
            && let Some(canvas) = &self.canvas
        {
            canvas.window.request_redraw();
        }
        // Never poll. Pending redraws are dispatched by winit before waiting.
        event_loop.set_control_flow(if visible {
            if self.repaint.needs_ui(now) && !ready {
                ControlFlow::WaitUntil(self.next_frame)
            } else {
                self.repaint
                    .deadline
                    .filter(|when| *when > now)
                    .map_or(ControlFlow::Wait, ControlFlow::WaitUntil)
            }
        } else {
            ControlFlow::Wait
        });
    }
    fn exiting(&mut self, _: &ActiveEventLoop) {
        self.ctx.set_request_repaint_callback(|_| {});
        if let Some(canvas) = &mut self.canvas {
            canvas.remember_placement();
            if let Some(placement) = &canvas.placement {
                let _ = placement.save();
            }
        }
        if let (Some(instance), Some(canvas)) = (&self.instance, &self.canvas) {
            instance.activation.unpublish_window(&canvas.window);
        }
        self.canvas = None;
    }
}

pub fn run(
    diagnostic_path: Option<PathBuf>,
    duration: Option<u64>,
    instance: InstanceGuard,
    cleanup: Option<PathBuf>,
) -> Result<()> {
    run_internal(
        diagnostic_path,
        duration,
        Some(instance),
        cleanup,
        None,
        None,
        Lifecycle::Live,
    )
}
pub fn verify(path: PathBuf) -> Result<()> {
    run_internal(
        Some(path),
        Some(36),
        None,
        None,
        Some(Fixture::Removal),
        None,
        Lifecycle::ShowHide,
    )
}
pub fn verify_splash(path: PathBuf, frames: Option<PathBuf>) -> Result<()> {
    let recording = frames
        .map(crate::capture::StartupRecording::new)
        .transpose()?;
    run_internal(
        Some(path),
        Some(24),
        None,
        None,
        Some(Fixture::FastLaunch),
        recording,
        Lifecycle::ShowHide,
    )
}

pub fn verify_session(
    profile: &Path,
    path: PathBuf,
    frames: Option<PathBuf>,
    reduce_motion: bool,
) -> Result<()> {
    anyhow::ensure!(
        profile.is_absolute(),
        "Use an absolute fixture profile directory"
    );
    let instance = InstanceGuard::try_acquire(profile)?
        .ok_or_else(|| anyhow::anyhow!("The fixture profile already has a running instance"))?;
    let settings = crate::settings::load(profile)?;
    let recording = frames
        .map(crate::capture::StartupRecording::new)
        .transpose()?;
    run_internal(
        Some(path),
        Some(24),
        Some(instance),
        None,
        Some(Fixture::Session {
            settings,
            reduce_motion,
        }),
        recording,
        Lifecycle::Relaunch,
    )
}

fn run_internal(
    diagnostic_path: Option<PathBuf>,
    duration: Option<u64>,
    instance: Option<InstanceGuard>,
    cleanup: Option<PathBuf>,
    fixture: Option<Fixture>,
    recording: Option<crate::capture::StartupRecording>,
    lifecycle: Lifecycle,
) -> Result<()> {
    let counters = Arc::new(Counters::default());
    let mut builder = EventLoop::<Event>::with_user_event();
    if let Some(instance) = &instance {
        use windows_sys::Win32::UI::WindowsAndMessaging::MSG;
        use winit::platform::windows::EventLoopBuilderExtWindows;

        let message = instance.activation.message;
        let counters = counters.clone();
        builder.with_msg_hook(move |raw| {
            // SAFETY: winit supplies a pointer to the live Win32 MSG before dispatch.
            if unsafe { (*raw.cast::<MSG>()).message } == message {
                counters.activation_messages.fetch_add(1, Ordering::Relaxed);
            }
            // Keep normal Win32 dispatch. AboutToWait consumes the paired signal.
            false
        });
    }
    let event_loop = builder.build()?;
    let proxy = event_loop.create_proxy();
    let ctx = egui::Context::default();
    let repaint_proxy = proxy.clone();
    ctx.set_request_repaint_callback(move |info| {
        if let Some(when) = Instant::now().checked_add(info.delay) {
            let _ = repaint_proxy.send_event(Event::Repaint {
                when,
                pass: info.current_cumulative_pass_nr,
            });
        }
    });
    let diagnostics = diagnostic_path
        .map(|path| Diagnostics::start(path, counters.clone(), proxy.clone(), duration, lifecycle));
    let mut host = Host {
        ctx,
        proxy,
        canvas: None,
        repaint: Repaint::default(),
        counters,
        error: None,
        next_frame: Instant::now(),
        frame_interval: Duration::from_secs_f64(1. / 60.),
        urgent: false,
        instance,
        cleanup,
        fixture,
        lifecycle,
        recording,
    };
    event_loop.run_app(&mut host)?;
    drop(diagnostics);
    if let Some(error) = host.error {
        anyhow::bail!(error);
    }
    if let Some(recording) = host.recording {
        recording.save()?;
    }
    Ok(())
}
fn set_cloak(window: &Window, cloaked: bool) -> bool {
    use windows_sys::Win32::Graphics::Dwm::{DWMWA_CLOAK, DwmSetWindowAttribute};

    let Some(hwnd) = crate::instance::window_handle(window) else {
        return false;
    };
    let value = i32::from(cloaked);
    // SAFETY: The window lives on this thread through the call, and the attribute reads a
    // Win32 BOOL from `value` only during it.
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_CLOAK as u32,
            (&raw const value).cast(),
            size_of_val(&value) as u32,
        ) >= 0
    }
}

/// Uncloaks the window once the compositor has its first frame.
fn reveal(window: &Window) {
    // SAFETY: DwmFlush has no arguments or preconditions.
    unsafe { windows_sys::Win32::Graphics::Dwm::DwmFlush() };
    set_cloak(window, false);
}

fn monitor_interval(window: &Window) -> Duration {
    let hz = window
        .current_monitor()
        .and_then(|monitor| monitor.refresh_rate_millihertz())
        .map(|rate| rate as f64 / 1000.)
        .unwrap_or(60.)
        .max(1.);
    Duration::from_secs_f64(1. / hz)
}

struct Diagnostics {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}
impl Diagnostics {
    fn start(
        path: PathBuf,
        counters: Arc<Counters>,
        proxy: EventLoopProxy<Event>,
        duration: Option<u64>,
        lifecycle: Lifecycle,
    ) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = stop.clone();
        let thread = std::thread::spawn(move || {
            let start = Instant::now();
            let mut previous_cpu = process_cpu();
            let mut previous_time = Instant::now();
            let mut previous_ui = 0;
            let mut previous_raster = 0;
            let mut previous_presents = 0;
            let mut previous_input = 0;
            let mut samples = vec![];
            let mut quiet_samples = 0;
            let logical_processors = std::thread::available_parallelism().map_or(1, usize::from);
            loop {
                std::thread::sleep(Duration::from_secs(1));
                let now = Instant::now();
                let cpu = process_cpu();
                let elapsed = now.duration_since(previous_time).as_secs_f64();
                let ui = counters.ui.load(Ordering::Relaxed);
                let raster = counters.raster.load(Ordering::Relaxed);
                let presents = counters.presents.load(Ordering::Relaxed);
                let input = counters.input_events.load(Ordering::Relaxed);
                let one_core_percent = cpu
                    .zip(previous_cpu)
                    .map(|(after, before)| 100. * (after - before) / elapsed);
                samples.push(serde_json::json!({"elapsed_seconds":start.elapsed().as_secs_f64(),"phase":counters.phase.load(Ordering::Relaxed),"visible":counters.visible.load(Ordering::Relaxed),"one_core_percent":one_core_percent,"machine_percent":one_core_percent.map(|value|value/logical_processors as f64),"ui_passes":ui-previous_ui,"rasterizations":raster-previous_raster,"presentations":presents-previous_presents,"input_events":input-previous_input}));
                let quiet = ui == previous_ui
                    && raster == previous_raster
                    && presents == previous_presents
                    && input == previous_input;
                previous_cpu = cpu;
                previous_time = now;
                previous_ui = ui;
                previous_raster = raster;
                previous_presents = presents;
                previous_input = input;
                let phase = counters.phase.load(Ordering::Relaxed);
                let report = serde_json::json!({"backend":"CPU / Win32 GDI","executable":std::env::current_exe().ok(),"pid":std::process::id(),"release_build":!cfg!(debug_assertions),"fixture":lifecycle != Lifecycle::Live,"ui_passes":ui,"rasterizations":raster,"presentations":presents,"unchanged_scenes":counters.equal.load(Ordering::Relaxed),"cache_presentations":counters.cache_presents.load(Ordering::Relaxed),"event_loop_wakeups":counters.wakeups.load(Ordering::Relaxed),"repaint_events":counters.repaint_events.load(Ordering::Relaxed),"input_events":counters.input_events.load(Ordering::Relaxed),"max_draw_ms":counters.max_frame_micros.load(Ordering::Relaxed) as f64/1000.,"splash_presentations":counters.splash_presents.load(Ordering::Relaxed),"splash_visible_ms":counters.splash_visible_millis.load(Ordering::Relaxed),"activation_messages":counters.activation_messages.load(Ordering::Relaxed),"activation_requests":counters.activation_requests.load(Ordering::Relaxed),"restored_by_activation":counters.restored_by_activation.load(Ordering::Relaxed),"activation_restore_presents":counters.activation_restore_presents.load(Ordering::Relaxed),"activation_restore_ms":counters.activation_restore_ms.load(Ordering::Relaxed),"samples":samples});
                if let Some(parent) = path.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                if let Ok(bytes) = serde_json::to_vec_pretty(&report) {
                    let _ = std::fs::write(&path, bytes);
                }
                if lifecycle != Lifecycle::Live {
                    if quiet {
                        quiet_samples += 1;
                    } else {
                        quiet_samples = 0;
                    }
                    if quiet_samples >= 5 {
                        quiet_samples = 0;
                        match (lifecycle, phase) {
                            (Lifecycle::Relaunch, 0) => {
                                let _ = proxy.send_event(Event::DiagnosticMinimize);
                            }
                            (Lifecycle::ShowHide, 0) => {
                                let _ = proxy.send_event(Event::DiagnosticVisibility(false));
                            }
                            (Lifecycle::ShowHide, 1) => {
                                let _ = proxy.send_event(Event::DiagnosticVisibility(true));
                            }
                            (_, 2) => {
                                let _ = proxy.send_event(Event::DiagnosticExit);
                                break;
                            }
                            _ => {}
                        }
                    }
                }
                if duration.is_some_and(|seconds| start.elapsed().as_secs() >= seconds) {
                    let _ = proxy.send_event(Event::DiagnosticExit);
                    break;
                }
                if thread_stop.load(Ordering::Relaxed) {
                    break;
                }
            }
        });
        Self {
            stop,
            thread: Some(thread),
        }
    }
}
impl Drop for Diagnostics {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
fn process_cpu() -> Option<f64> {
    use windows_sys::Win32::{
        Foundation::FILETIME,
        System::Threading::{GetCurrentProcess, GetProcessTimes},
    };
    let mut create = FILETIME::default();
    let mut exit = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    if unsafe {
        GetProcessTimes(
            GetCurrentProcess(),
            &mut create,
            &mut exit,
            &mut kernel,
            &mut user,
        )
    } == 0
    {
        return None;
    }
    let ticks = |time: FILETIME| ((time.dwHighDateTime as u64) << 32) | time.dwLowDateTime as u64;
    Some((ticks(kernel) + ticks(user)) as f64 / 10_000_000.)
}
