//! The windowed run. One window on the main thread, the GPU session built
//! on its surface, and a loop that paces fixed ticks, hands each one its
//! input, draws once per redraw request and obeys the
//! lifecycle. The caller composes the runtime, injects input and inspects
//! state through its own hooks; a pilot closure can script resize, input
//! and close for proofs.

use std::env::VarError;
use std::sync::Arc;
use std::time::Instant;

use eng_gpu::{AdapterOverride, GpuAccess, Session};
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::Window;

use crate::PlatformError;
use crate::input::{DeviceInput, InputCapture, RawInput};
use crate::lifecycle::{Lifecycle, Presentation, SurfaceAction, WindowFact};
use crate::pacing::Pacer;

/// A scripted action the pilot may issue at the start of a loop turn.
/// Proofs drive resize, input and close through this seam; the default
/// pilot returns nothing and only real device input flows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PilotCommand {
    /// Inject raw input as if the device produced it.
    Input(RawInput),
    /// Ask the window manager for a new size; the change lands when the
    /// host reports it, exactly like a user resize.
    Resize { width: u32, height: u32 },
    /// Report a size as the host would. Platforms that report zero size on
    /// minimize or hide deliver exactly this fact; scripting it proves
    /// suspension handling where the window system cannot produce a literal
    /// zero-size event (X11 requires positive dimensions).
    HostResize { width: u32, height: u32 },
    /// Ask the loop to close cleanly.
    Close,
}

/// Reads `ENG_GPU_ADAPTER` and parses it. Unset or `auto` prefers hardware
/// with a software fallback, `software` forces the fallback adapter, `none`
/// behaves exactly as if no adapter exists. Anything else (including
/// non-UTF-8 values) fails closed.
#[expect(
    clippy::disallowed_methods,
    reason = "The one place that reads ENG_GPU_ADAPTER; every host calls this."
)]
pub fn adapter_override_from_env() -> Result<AdapterOverride, PlatformError> {
    match std::env::var("ENG_GPU_ADAPTER") {
        Ok(value) => parse_adapter_override(Some(value.as_str())),
        Err(VarError::NotPresent) => parse_adapter_override(None),
        Err(VarError::NotUnicode(_)) => Err(PlatformError::new(
            "platform.invalid_adapter_override",
            "ENG_GPU_ADAPTER is not valid UTF-8.",
            "Set ENG_GPU_ADAPTER to auto, software or none, or unset it.",
        )),
    }
}

/// The parse, pure: testable without touching process-global state.
pub fn parse_adapter_override(value: Option<&str>) -> Result<AdapterOverride, PlatformError> {
    match value {
        None | Some("auto") => Ok(AdapterOverride::Auto),
        Some("software") => Ok(AdapterOverride::Software),
        Some("none") => Ok(AdapterOverride::None),
        Some(other) => Err(PlatformError::new(
            "platform.invalid_adapter_override",
            format!("ENG_GPU_ADAPTER must be auto, software or none, not '{other}'."),
            "Set ENG_GPU_ADAPTER to auto, software or none, or unset it.",
        )),
    }
}

type ComposeHook<R> = Box<dyn FnOnce(&GpuAccess) -> Result<R, PlatformError>>;
type TurnHook<R> = Box<dyn FnMut(&mut R, &[DeviceInput]) -> Result<(), PlatformError>>;
type DrawHook<R> = Box<dyn FnMut(&mut R) -> Result<(), PlatformError>>;
type CloseHook<R> = Box<dyn FnOnce(&R) -> String>;
type PilotHook = Box<dyn FnMut(u64) -> Vec<PilotCommand>>;

/// The caller's hooks into the loop.
///
/// - `compose` receives the GPU access once, before the loop runs, and
///   builds the caller's runtime (linked bricks, fixture entities).
/// - `turn` runs one fixed tick with the input of that tick; how it reaches
///   the game is up to the caller. When several ticks are due at once, the
///   first gets what changed and the others the keys that are still down.
/// - `draw` runs once per redraw request while presentation is live.
/// - `close` inspects the runtime and produces the final report.
/// - `pilot` receives the frames elapsed so far (total fixed ticks run)
///   and may script input, resize and close; the default pilot returns an
///   empty list. Scripting in frames, not loop turns, keeps proofs uniform
///   in game time regardless of how host events cluster loop iterations.
///   It runs on every loop turn — frames repeat across sub-tick turns, so a
///   pilot that should fire once must keep its own once-state.
pub struct WindowedHooks<R> {
    compose: Option<ComposeHook<R>>,
    turn: TurnHook<R>,
    draw: DrawHook<R>,
    close: Option<CloseHook<R>>,
    pilot: PilotHook,
}

impl<R> WindowedHooks<R> {
    pub fn new(
        compose: impl FnOnce(&GpuAccess) -> Result<R, PlatformError> + 'static,
        turn: impl FnMut(&mut R, &[DeviceInput]) -> Result<(), PlatformError> + 'static,
        draw: impl FnMut(&mut R) -> Result<(), PlatformError> + 'static,
        close: impl FnOnce(&R) -> String + 'static,
        pilot: impl FnMut(u64) -> Vec<PilotCommand> + 'static,
    ) -> Self {
        Self {
            compose: Some(Box::new(compose)),
            turn: Box::new(turn),
            draw: Box::new(draw),
            close: Some(Box::new(close)),
            pilot: Box::new(pilot),
        }
    }
}

/// Runs a windowed game until close. Returns the caller's report text.
/// The window lives on the main thread; call this from it.
pub fn run_windowed<R>(
    title: &str,
    width: u32,
    height: u32,
    hooks: WindowedHooks<R>,
) -> Result<String, PlatformError> {
    let adapter = adapter_override_from_env()?;
    run_windowed_with_adapter(title, width, height, adapter, hooks)
}

/// Runs a windowed game with an explicit adapter override. Useful for proofs
/// that exercise `AdapterOverride::None` without mutating process-wide env.
pub fn run_windowed_with_adapter<R>(
    title: &str,
    width: u32,
    height: u32,
    adapter: AdapterOverride,
    hooks: WindowedHooks<R>,
) -> Result<String, PlatformError> {
    let event_loop = match EventLoop::new() {
        Ok(event_loop) => event_loop,
        Err(error) => {
            return Err(PlatformError::new(
                "platform.window_failed",
                format!("The event loop could not start: {error}."),
                "Run windowed on a host with a display, or offscreen.",
            ));
        }
    };
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = App {
        title: title.to_string(),
        width,
        height,
        adapter,
        hooks,
        frames: 0,
        lifecycle: Lifecycle::new(),
        capture: InputCapture::new(),
        pacer: Pacer::new(),
        clock: Instant::now(),
        window: None,
        session: None,
        runtime: None,
        report: None,
        failure: None,
    };
    let run_result = event_loop.run_app(&mut app);
    if let Some(failure) = app.failure {
        return Err(failure);
    }
    if let Err(error) = run_result {
        return Err(PlatformError::new(
            "platform.window_failed",
            format!("The event loop stopped before the run finished: {error}."),
            "Run windowed on the process's main thread.",
        ));
    }
    app.report.ok_or_else(|| {
        PlatformError::new(
            "platform.run_failed",
            "The loop ended without a close and produced no report.",
            "Close the window through the lifecycle, not by killing the loop.",
        )
    })
}

struct App<R> {
    title: String,
    width: u32,
    height: u32,
    adapter: AdapterOverride,
    hooks: WindowedHooks<R>,
    frames: u64,
    lifecycle: Lifecycle,
    capture: InputCapture,
    pacer: Pacer,
    clock: Instant,
    window: Option<Arc<Window>>,
    session: Option<Session>,
    runtime: Option<R>,
    report: Option<String>,
    failure: Option<PlatformError>,
}

impl<R> App<R> {
    /// Releases runtime, GPU session, and window handle so no window lingers
    /// after a normal close or a failed run.
    fn release_resources(&mut self) {
        self.runtime = None;
        self.close_session();
        self.window = None;
    }

    /// Records the first error, releases live resources, and requests loop
    /// exit. Subsequent errors never overwrite the root cause.
    fn fail(&mut self, event_loop: &ActiveEventLoop, error: PlatformError) {
        if self.failure.is_none() {
            self.failure = Some(error);
        }
        self.release_resources();
        event_loop.exit();
    }

    fn close_session(&mut self) {
        if let Some(session) = self.session.take() {
            let _ = session.close();
        }
    }

    fn apply(&mut self, event_loop: &ActiveEventLoop, fact: WindowFact) {
        if let WindowFact::Resized { width, height } = fact {
            self.capture.resized(width, height);
        }
        let decision = self.lifecycle.apply(fact);
        match decision.surface {
            Some(SurfaceAction::Reconfigure { width, height }) => {
                if let Some(session) = &self.session {
                    let (w, h) = if width > 0 && height > 0 {
                        let limit = session
                            .texture_dimension_limit()
                            .ok()
                            .flatten()
                            .unwrap_or(u32::MAX);
                        (width.min(limit), height.min(limit))
                    } else {
                        (width, height)
                    };
                    if let Err(error) = session.resize(w, h) {
                        self.fail(event_loop, error.into());
                    }
                }
            }
            Some(SurfaceAction::Drop) => {
                self.close_session();
            }
            None => {}
        }
    }

    /// Finishes the run: the caller's close hook reports from the runtime,
    /// then surface, session, window and runtime drop before exit.
    fn finish(&mut self, event_loop: &ActiveEventLoop) {
        if let (Some(close), Some(runtime)) = (self.hooks.close.take(), self.runtime.as_ref()) {
            self.report = Some(close(runtime));
        }
        self.release_resources();
        event_loop.exit();
    }
}

impl<R> ApplicationHandler for App<R> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        let Some(compose) = self.hooks.compose.take() else {
            self.fail(
                event_loop,
                PlatformError::new(
                    "platform.run_failed",
                    "resumed fired twice; one windowed run creates one runtime.",
                    "Avoid re-entering resumed on a single windowed run.",
                ),
            );
            return;
        };
        let attributes = Window::default_attributes()
            .with_title(self.title.clone())
            .with_inner_size(winit::dpi::PhysicalSize::new(self.width, self.height));
        let window = match event_loop.create_window(attributes) {
            Ok(window) => Arc::new(window),
            Err(error) => {
                self.fail(
                    event_loop,
                    PlatformError::new(
                        "platform.window_failed",
                        format!("The window could not be created: {error}."),
                        "Run windowed on a host with a display, or offscreen.",
                    ),
                );
                return;
            }
        };
        // The window manager owns the real size; the requested one is a hint.
        // Clamp zero-size startup windows to 1x1 when opening the surface;
        // applying the real size below suspends presentation if it was zero.
        let actual = window.inner_size();
        let init_width = actual.width.max(1);
        let init_height = actual.height.max(1);
        let session =
            match Session::create_windowed(window.clone(), init_width, init_height, self.adapter) {
                Ok(session) => session,
                Err(error) => {
                    self.fail(event_loop, error.into());
                    return;
                }
            };
        let access = session.access();
        self.session = Some(session);
        self.window = Some(window.clone());
        match compose(&access) {
            Ok(runtime) => {
                self.runtime = Some(runtime);
            }
            Err(error) => {
                self.fail(event_loop, error);
                return;
            }
        }
        self.apply(
            event_loop,
            WindowFact::Resized {
                width: actual.width,
                height: actual.height,
            },
        );
        window.request_redraw();
        self.clock = Instant::now();
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        self.release_resources();
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: winit::window::WindowId,
        event: WindowEvent,
    ) {
        match event {
            WindowEvent::Resized(size) => {
                self.apply(
                    event_loop,
                    WindowFact::Resized {
                        width: size.width,
                        height: size.height,
                    },
                );
            }
            WindowEvent::Focused(focused) => {
                if !focused {
                    self.capture.release_all();
                }
                self.apply(event_loop, WindowFact::Focused(focused));
            }
            WindowEvent::Occluded(occluded) => {
                self.apply(event_loop, WindowFact::Minimized(occluded));
            }
            WindowEvent::CloseRequested => self.apply(event_loop, WindowFact::CloseRequested),
            WindowEvent::KeyboardInput {
                event,
                is_synthetic,
                ..
            } => {
                self.capture.keyboard_input(
                    event.physical_key,
                    event.state,
                    event.repeat,
                    is_synthetic,
                );
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.capture.cursor_moved(position.x, position.y);
            }
            WindowEvent::MouseInput { state, button, .. } => {
                self.capture.mouse_input(state, button);
            }
            WindowEvent::RedrawRequested => {
                if self.lifecycle.presentation() != Presentation::Present {
                    return;
                }
                let runtime = match self.runtime.as_mut() {
                    Some(runtime) => runtime,
                    None => return,
                };
                if let Err(error) = (self.hooks.draw)(runtime) {
                    self.fail(event_loop, error);
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if self.failure.is_some() {
            event_loop.exit();
            return;
        }
        if self.lifecycle.presentation() == Presentation::Closing {
            self.finish(event_loop);
            return;
        }
        let frames = self.frames;
        for command in (self.hooks.pilot)(frames) {
            match command {
                PilotCommand::Input(input) => self.capture.push(input),
                PilotCommand::Resize { width, height } => {
                    let immediate = self.window.as_ref().and_then(|window| {
                        window.request_inner_size(winit::dpi::PhysicalSize::new(width, height))
                    });
                    if let Some(size) = immediate {
                        self.apply(
                            event_loop,
                            WindowFact::Resized {
                                width: size.width,
                                height: size.height,
                            },
                        );
                    }
                }
                PilotCommand::HostResize { width, height } => {
                    self.apply(event_loop, WindowFact::Resized { width, height });
                }
                PilotCommand::Close => self.apply(event_loop, WindowFact::CloseRequested),
            }
        }
        if self.failure.is_some() {
            event_loop.exit();
            return;
        }
        if self.lifecycle.presentation() == Presentation::Closing {
            self.finish(event_loop);
            return;
        }
        let now = Instant::now();
        let elapsed = now.duration_since(self.clock);
        self.clock = now;
        let due = self.pacer.turn(elapsed);
        if due.ticks > 0 {
            let Some(runtime) = self.runtime.as_mut() else {
                return;
            };
            self.frames += u64::from(due.ticks);
            let turn = &mut self.hooks.turn;
            let played = self
                .capture
                .each_tick(due.ticks, |inputs| turn(runtime, inputs));
            if let Err(error) = played {
                self.fail(event_loop, error);
                return;
            }
        }
        if due.redraw
            && self.lifecycle.presentation() == Presentation::Present
            && let Some(window) = &self.window
        {
            window.request_redraw();
        }
        // Wake on the remaining time until the next tick, not a full tick past
        // partial credit. Same `now`: one clock read per turn.
        event_loop.set_control_flow(ControlFlow::WaitUntil(now + self.pacer.until_next()));
    }
}
