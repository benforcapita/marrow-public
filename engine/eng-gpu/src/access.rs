//! The access handle: the fixed `Copy` constant a renderer brick captures at
//! construction. Every drawing call happens inside a frame scope the brick
//! opens through it; bookkeeping around the frame stays here.

use std::collections::BTreeMap;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use crate::GpuError;
use crate::picture::{PictureTarget, PictureTextures};
use crate::session::{
    Inner, Target, configure_surface, recreate_gpu, surface_configure_error, try_lock_inner,
};

const MAX_CONSECUTIVE_LOSSES: u32 = 3;
const CLEAN_FRAMES_TO_RESET_LOSS: u32 = 60;
const MAX_CONFIGURE_FAILURES: u32 = 3;

/// Live GPU access, handed once from the host to a renderer brick's
/// constructor. Copy and fixed: it is a reference to the host-held session,
/// never GPU state of its own.
#[derive(Clone, Copy)]
pub struct GpuAccess {
    inner: &'static Mutex<Inner>,
}

impl GpuAccess {
    pub(crate) fn new(inner: &'static Mutex<Inner>) -> Self {
        Self { inner }
    }

    /// The target's current size, or nothing when dormant or closed. Pure
    /// read: no frame opens and nothing is submitted. `(0, 0)` means suspended.
    pub fn target_size(&self) -> Option<(u32, u32)> {
        try_lock_inner(self.inner)
            .ok()
            .and_then(|guard| guard.gpu.as_ref().map(|gpu| (gpu.width, gpu.height)))
    }

    /// Number of frames that actually submitted (and presented when windowed)
    /// on this session so far. Pure read; used by proofs to verify presentation
    /// across lifecycle transitions.
    pub fn presented_frames(&self) -> u64 {
        try_lock_inner(self.inner)
            .ok()
            .map(|guard| guard.presented_frames)
            .unwrap_or(0)
    }

    /// Drops every stored texture and buffer, so the next frame that asks for
    /// one uploads it again. Pipelines stay. The host calls this between frames
    /// after it publishes new content. A dormant or closed session stores nothing.
    pub fn forget_uploads(&self) -> Result<(), GpuError> {
        let mut guard = try_lock_inner(self.inner)?;
        if let Some(gpu) = guard.gpu.as_mut() {
            gpu.textures.clear();
            gpu.buffers.clear();
        }
        Ok(())
    }
}

/// One open frame. Exists only inside [`GpuAccess::frame`]'s scope. Renderer
/// bricks issue drawing calls through it; the scope's end submits the work
/// and presents a windowed frame.
pub struct Frame<'a> {
    gpu: &'a mut crate::session::Gpu,
    encoder: wgpu::CommandEncoder,
    surface_texture: Option<wgpu::SurfaceTexture>,
}

impl GpuAccess {
    /// Opens a frame. The closure never runs when the session is dormant,
    /// closed, suspended, zero-sized, or when a windowed surface skips
    /// acquisition: nothing draws and nothing crashes, returning `Ok(false)`.
    /// Returns `Ok(true)` when a frame ran, submitted, and (when windowed)
    /// presented.
    ///
    /// If the device was lost since the previous frame, `eng-gpu` recreates it
    /// automatically before invoking `draw` and invalidates stored pipelines,
    /// textures and buffers so they rebuild lazily. Up to two recoveries without
    /// 60 clean frames in between recover silently; a third loss within that
    /// window returns
    /// `platform.device_lost` so a persistently failing GPU or shader does not
    /// freeze silently forever. If the device is lost during `draw`,
    /// submission, or presentation, `frame` returns `Ok(false)` and leaves the
    /// loss flag set for the next frame's recovery check.
    ///
    /// Non-reentrant: calling `frame`, `forget_uploads`, `resize`, `readback`,
    /// `picture`, `recreate`, or `close` on the same session from inside `draw`
    /// returns `platform.reentrant_frame`.
    ///
    /// Valid usage:
    ///
    /// ```
    /// use eng_gpu::{AdapterOverride, Mode, Session};
    /// let session = Session::create(&Mode::Dormant, AdapterOverride::None)?;
    /// let access = session.access();
    /// let drawn = access.frame(|frame| {
    ///     let _ = frame.size();
    /// })?;
    /// assert!(!drawn);
    /// # Ok::<(), eng_gpu::GpuError>(())
    /// ```
    ///
    /// A frame cannot outlive its scope:
    ///
    /// ```compile_fail,E0521
    /// use eng_gpu::{AdapterOverride, Mode, Session};
    /// let session = match Session::create(&Mode::Dormant, AdapterOverride::None) {
    ///     Ok(session) => session,
    ///     Err(_) => return,
    /// };
    /// let access = session.access();
    /// let mut stolen = None;
    /// let _ = access.frame(|frame| {
    ///     stolen = Some(frame);
    /// });
    /// ```
    pub fn frame(&self, draw: impl FnOnce(&mut Frame<'_>)) -> Result<bool, GpuError> {
        let mut guard = try_lock_inner(self.inner)?;
        let adapter = guard.adapter;
        let Some(gpu) = guard.gpu.as_mut() else {
            return Ok(false);
        };
        // Only a picture that this frame draws may be read back.
        if let Some(picture) = gpu.picture.as_mut() {
            picture.drawn = false;
        }
        // Check the loss flag before touching the device: in wgpu 31.0.1,
        // Device::poll panics on Vulkan ERROR_DEVICE_LOST instead of returning
        // an error, so we never poll inside frame(). Every loss — between
        // frames, during acquire, draw, submit, or present — flows through
        // this branch and is counted once.
        if gpu.lost.load(Ordering::Acquire) {
            gpu.clean_frames = 0;
            if gpu.loss_streak.saturating_add(1) >= MAX_CONSECUTIVE_LOSSES {
                gpu.loss_streak = MAX_CONSECUTIVE_LOSSES;
                return Err(GpuError::new(
                    "platform.device_lost",
                    format!(
                        "The graphics device was lost {} times without {} clean frames in between; inspect the renderer shader or commands for repeated GPU resets.",
                        MAX_CONSECUTIVE_LOSSES, CLEAN_FRAMES_TO_RESET_LOSS
                    ),
                    "Restart the run or inspect the renderer shader/commands causing repeated GPU resets.",
                ));
            }
            gpu.loss_streak += 1;
            recreate_gpu(gpu, adapter)?;
        }
        if gpu.width == 0 || gpu.height == 0 {
            return Ok(false);
        }
        let surface_texture = if matches!(gpu.target, Target::Windowed { .. }) {
            match acquire(gpu)? {
                Some(texture) => Some(texture),
                None => return Ok(false),
            }
        } else {
            None
        };
        let encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("eng-gpu frame"),
            });
        let mut frame = Frame {
            gpu,
            encoder,
            surface_texture,
        };
        draw(&mut frame);
        let commands = frame.encoder.finish();
        frame.gpu.queue.submit([commands]);
        if frame.gpu.lost.load(Ordering::Acquire) {
            frame.gpu.clean_frames = 0;
            return Ok(false);
        }
        if let Some(texture) = frame.surface_texture.take() {
            // Note: wgpu's SurfaceTexture::present returns () without reporting
            // compositor errors, so presented_frames counts present() calls.
            frame.gpu.queue.present(texture);
            if frame.gpu.lost.load(Ordering::Acquire) {
                frame.gpu.clean_frames = 0;
                return Ok(false);
            }
        }
        frame.gpu.clean_frames = frame.gpu.clean_frames.saturating_add(1);
        if frame.gpu.clean_frames >= CLEAN_FRAMES_TO_RESET_LOSS {
            frame.gpu.loss_streak = 0;
        }
        guard.presented_frames = guard.presented_frames.saturating_add(1);
        Ok(true)
    }
}

/// Attempts to configure the windowed surface; if configuration fails on a
/// healthy device, recreates the surface once from the retained window handle
/// and retries so a lost surface never leaves the window permanently blank.
/// Repeated configuration failures on a healthy device return
/// `platform.window_failed`.
fn ensure_configured(gpu: &mut crate::session::Gpu) -> Result<bool, GpuError> {
    let Target::Windowed {
        surface,
        config,
        recreate_surface,
        configured,
        configure_failures,
    } = &mut gpu.target
    else {
        return Ok(false);
    };
    match configure_surface(&gpu.device, surface, config) {
        Ok(()) if !gpu.lost.load(Ordering::Acquire) => {
            *configured = true;
            Ok(true)
        }
        Ok(()) => {
            *configured = false;
            Ok(false)
        }
        Err(_) if gpu.lost.load(Ordering::Acquire) => {
            *configured = false;
            Ok(false)
        }
        Err(first_error) => {
            *configured = false;
            // The surface itself may be lost while the device is still alive:
            // replace the surface once before counting a healthy-device failure.
            if let Ok(fresh) = recreate_surface(&gpu.instance) {
                *surface = fresh;
                match configure_surface(&gpu.device, surface, config) {
                    Ok(()) if !gpu.lost.load(Ordering::Acquire) => {
                        *configured = true;
                        return Ok(true);
                    }
                    Ok(()) => return Ok(false),
                    Err(_) if gpu.lost.load(Ordering::Acquire) => return Ok(false),
                    Err(second_error) => {
                        *configure_failures = configure_failures.saturating_add(1);
                        if *configure_failures >= MAX_CONFIGURE_FAILURES {
                            return Err(surface_configure_error(&second_error));
                        }
                        return Ok(false);
                    }
                }
            }
            *configure_failures = configure_failures.saturating_add(1);
            if *configure_failures >= MAX_CONFIGURE_FAILURES {
                return Err(surface_configure_error(&first_error));
            }
            Ok(false)
        }
    }
}

fn reset_configure_failures(gpu: &mut crate::session::Gpu) {
    if let Target::Windowed {
        configure_failures, ..
    } = &mut gpu.target
    {
        *configure_failures = 0;
    }
}

fn record_lost_surface_failure(gpu: &mut crate::session::Gpu) -> Result<(), GpuError> {
    if gpu.lost.load(Ordering::Acquire) {
        return Ok(());
    }
    if let Target::Windowed {
        configure_failures, ..
    } = &mut gpu.target
    {
        *configure_failures = configure_failures.saturating_add(1);
        if *configure_failures >= MAX_CONFIGURE_FAILURES {
            return Err(GpuError::new(
                "platform.window_failed",
                format!(
                    "The window surface was lost {} times without acquiring a frame.",
                    MAX_CONFIGURE_FAILURES
                ),
                "Close and reopen the window or restart the run.",
            ));
        }
    }
    Ok(())
}

/// Asks the window's surface for its next texture; `None` when the target is
/// offscreen. wgpu panics if the surface is not configured, so only
/// [`acquire`] calls this, once `ensure_configured` has succeeded.
#[expect(
    clippy::disallowed_methods,
    reason = "The one acquisition call; acquire configures the surface first."
)]
fn next_texture(target: &Target) -> Option<wgpu::CurrentSurfaceTexture> {
    match target {
        Target::Windowed { surface, .. } => Some(surface.get_current_texture()),
        Target::Offscreen(_) => None,
    }
}

/// Acquires the window's next texture. An unconfigured or outdated surface is
/// configured once (recreating the surface if it was lost on a live device)
/// and retried; a lost surface is recreated from the retained window handle
/// and reconfigured once; occlusion and timeouts skip the frame, which is what
/// wgpu prescribes. Repeated configuration or surface-loss recovery failures on
/// a live device return `platform.window_failed`.
fn acquire(gpu: &mut crate::session::Gpu) -> Result<Option<wgpu::SurfaceTexture>, GpuError> {
    let needs_configure = matches!(
        gpu.target,
        Target::Windowed {
            configured: false,
            ..
        }
    );
    if needs_configure {
        if gpu.width == 0 || gpu.height == 0 {
            return Ok(None);
        }
        if !ensure_configured(gpu)? {
            return Ok(None);
        }
    }
    let Some(current) = next_texture(&gpu.target) else {
        return Ok(None);
    };
    match current {
        wgpu::CurrentSurfaceTexture::Success(texture)
        | wgpu::CurrentSurfaceTexture::Suboptimal(texture) => {
            reset_configure_failures(gpu);
            Ok(Some(texture))
        }
        wgpu::CurrentSurfaceTexture::Outdated => {
            if gpu.width == 0 || gpu.height == 0 {
                return Ok(None);
            }
            if !ensure_configured(gpu)? {
                return Ok(None);
            }
            let Some(retry) = next_texture(&gpu.target) else {
                return Ok(None);
            };
            match retry {
                wgpu::CurrentSurfaceTexture::Success(texture)
                | wgpu::CurrentSurfaceTexture::Suboptimal(texture) => {
                    reset_configure_failures(gpu);
                    Ok(Some(texture))
                }
                _ => Ok(None),
            }
        }
        wgpu::CurrentSurfaceTexture::Lost => {
            if gpu.width == 0 || gpu.height == 0 {
                return Ok(None);
            }
            let recreated = if let Target::Windowed {
                surface,
                recreate_surface,
                configured,
                ..
            } = &mut gpu.target
            {
                *configured = false;
                if let Ok(fresh) = recreate_surface(&gpu.instance) {
                    *surface = fresh;
                    true
                } else {
                    false
                }
            } else {
                false
            };
            if !recreated {
                record_lost_surface_failure(gpu)?;
                return Ok(None);
            }
            if !ensure_configured(gpu)? {
                return Ok(None);
            }
            let Some(retry) = next_texture(&gpu.target) else {
                return Ok(None);
            };
            match retry {
                wgpu::CurrentSurfaceTexture::Success(texture)
                | wgpu::CurrentSurfaceTexture::Suboptimal(texture) => {
                    reset_configure_failures(gpu);
                    Ok(Some(texture))
                }
                wgpu::CurrentSurfaceTexture::Lost => {
                    record_lost_surface_failure(gpu)?;
                    Ok(None)
                }
                _ => Ok(None),
            }
        }
        _ => Ok(None),
    }
}

/// The entry of a store, created on first use.
fn keep<T>(store: &mut BTreeMap<String, Arc<T>>, key: &str, create: impl FnOnce() -> T) -> Arc<T> {
    if let Some(kept) = store.get(key) {
        return Arc::clone(kept);
    }
    let made = Arc::new(create());
    store.insert(key.into(), Arc::clone(&made));
    made
}

impl Frame<'_> {
    /// The device renderer bricks create pipelines and buffers on.
    pub fn device(&self) -> &wgpu::Device {
        &self.gpu.device
    }

    /// The encoder drawing commands are recorded into this frame.
    pub fn encoder(&mut self) -> &mut wgpu::CommandEncoder {
        &mut self.encoder
    }

    /// The queue, for texture and buffer uploads.
    ///
    /// Note on ordering: `queue.write_buffer` and `queue.write_texture` run
    /// before the commands recorded on [`Frame::encoder`] when the frame ends,
    /// regardless of call order inside the closure.
    pub fn queue(&self) -> &wgpu::Queue {
        &self.gpu.queue
    }

    /// A fresh view of the target this frame draws into. Owned, so taking a
    /// view never borrows the frame and the encoder stays free to use.
    pub fn target(&self) -> wgpu::TextureView {
        self.target_texture()
            .create_view(&wgpu::TextureViewDescriptor::default())
    }

    /// The target texture itself, for direct pixel uploads. In a windowed
    /// frame this is the acquired surface texture.
    ///
    /// Ordering warning: `queue.write_texture` executes before this frame's
    /// encoder commands regardless of call order, so a render pass using
    /// `LoadOp::Clear` in the same frame will erase any upload to this texture.
    /// Upload in a separate frame or draw instead.
    pub fn target_texture(&self) -> &wgpu::Texture {
        match &self.surface_texture {
            Some(texture) => &texture.texture,
            None => match &self.gpu.target {
                Target::Offscreen(texture) => texture,
                Target::Windowed { .. } => unreachable!("a windowed frame always acquires"),
            },
        }
    }

    /// The target's size in pixels this frame.
    pub fn size(&self) -> (u32, u32) {
        (self.gpu.width, self.gpu.height)
    }

    /// The target's texel format: fixed `Rgba8Unorm` offscreen, a non-sRGB
    /// surface format when windowed (matching offscreen color math where the
    /// surface supports it). Pipelines must be built against this.
    pub fn format(&self) -> wgpu::TextureFormat {
        self.gpu.format
    }

    /// Opens this frame's picture at the size the game asks for, whatever the
    /// size of the window. The host reads it with `Session::picture`.
    pub fn picture(&mut self, width: u32, height: u32) -> Result<PictureTarget, GpuError> {
        PictureTextures::open(&mut self.gpu.picture, &self.gpu.device, width, height)
    }

    /// Looks up a stored texture, uploading it the first time. A key names an
    /// item, whose content may change when the host publishes a new revision. The
    /// stored texture stays until [`GpuAccess::forget_uploads`] or a lost device
    /// drops it, and the next use uploads it again.
    pub fn texture(
        &mut self,
        key: &str,
        create: impl FnOnce(&wgpu::Device, &wgpu::Queue) -> wgpu::Texture,
    ) -> Arc<wgpu::Texture> {
        let (device, queue) = (&self.gpu.device, &self.gpu.queue);
        keep(&mut self.gpu.textures, key, || create(device, queue))
    }

    /// The same as [`Frame::texture`], for a buffer.
    pub fn buffer(
        &mut self,
        key: &str,
        create: impl FnOnce(&wgpu::Device, &wgpu::Queue) -> wgpu::Buffer,
    ) -> Arc<wgpu::Buffer> {
        let (device, queue) = (&self.gpu.device, &self.gpu.queue);
        keep(&mut self.gpu.buffers, key, || create(device, queue))
    }

    /// Looks up a stored render pipeline, creating it the first time. The
    /// store is keyed by a stable name the renderer supplies; recreation drops
    /// the entries, so next use rebuilds them lazily. The returned `Arc` is
    /// owned, so the lookup never keeps the frame borrowed while a render
    /// pass is open.
    pub fn pipeline(
        &mut self,
        key: &'static str,
        create: impl FnOnce(&wgpu::Device) -> wgpu::RenderPipeline,
    ) -> Arc<wgpu::RenderPipeline> {
        let device = &self.gpu.device;
        Arc::clone(
            self.gpu
                .pipelines
                .entry(key)
                .or_insert_with(|| Arc::new(create(device))),
        )
    }
}
