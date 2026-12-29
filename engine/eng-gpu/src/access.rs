//! The access handle: the fixed `Copy` constant a renderer brick captures at
//! construction. Every drawing call happens inside a frame scope the brick
//! opens through it; bookkeeping around the frame stays here.

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use crate::GpuError;
use crate::session::{Inner, Target, recreate_gpu, try_lock_inner};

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
    /// automatically before invoking `draw` and invalidates stored pipelines
    /// so they rebuild lazily. Unrecoverable loss returns `platform.device_lost`.
    /// If the device is lost during `draw` or submission, `frame` returns
    /// `Ok(false)` and leaves the loss flag set so the next frame recovers
    /// silently without failing the runtime.
    ///
    /// Non-reentrant: calling `frame`, `resize`, `readback`, `recreate`, or
    /// `close` on the same session from inside `draw` returns
    /// `platform.reentrant_frame`.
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
        // Check the loss flag before touching the device: in wgpu 31.0.1,
        // Device::poll panics on Vulkan ERROR_DEVICE_LOST instead of returning
        // an error, so we never poll inside frame().
        if gpu.lost.load(Ordering::Acquire) {
            recreate_gpu(gpu, adapter)?;
        }
        if gpu.width == 0 || gpu.height == 0 {
            return Ok(false);
        }
        let surface_texture = if matches!(gpu.target, Target::Windowed { .. }) {
            match acquire(gpu) {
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
            return Ok(false);
        }
        if let Some(texture) = frame.surface_texture.take() {
            // Note: wgpu's SurfaceTexture::present returns () without reporting
            // compositor errors, so presented_frames counts present() calls.
            frame.gpu.queue.present(texture);
        }
        guard.presented_frames = guard.presented_frames.saturating_add(1);
        Ok(true)
    }
}

/// Configures a surface inside a validation error scope so a concurrent
/// device or surface loss never panics before the next frame can recover.
fn configure_surface(
    device: &wgpu::Device,
    lost: &std::sync::atomic::AtomicBool,
    surface: &wgpu::Surface<'_>,
    config: &wgpu::SurfaceConfiguration,
) -> bool {
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    surface.configure(device, config);
    let error = crate::session::block_on(scope.pop());
    error.is_none() && !lost.load(Ordering::Acquire)
}

/// Acquires the window's next texture. An outdated surface is reconfigured
/// once and retried; a lost surface is recreated from the retained window
/// handle and reconfigured once; occlusion, timeout and validation failures
/// skip the frame, which is what wgpu prescribes.
fn acquire(gpu: &mut crate::session::Gpu) -> Option<wgpu::SurfaceTexture> {
    let Target::Windowed {
        surface,
        config,
        recreate_surface,
    } = &mut gpu.target
    else {
        return None;
    };
    match surface.get_current_texture() {
        wgpu::CurrentSurfaceTexture::Success(texture)
        | wgpu::CurrentSurfaceTexture::Suboptimal(texture) => Some(texture),
        wgpu::CurrentSurfaceTexture::Outdated => {
            if gpu.width == 0 || gpu.height == 0 {
                return None;
            }
            if !configure_surface(&gpu.device, &gpu.lost, surface, config) {
                return None;
            }
            match surface.get_current_texture() {
                wgpu::CurrentSurfaceTexture::Success(texture)
                | wgpu::CurrentSurfaceTexture::Suboptimal(texture) => Some(texture),
                _ => None,
            }
        }
        wgpu::CurrentSurfaceTexture::Lost => {
            if gpu.width == 0 || gpu.height == 0 {
                return None;
            }
            let Ok(fresh) = recreate_surface(&gpu.instance) else {
                return None;
            };
            *surface = fresh;
            if !configure_surface(&gpu.device, &gpu.lost, surface, config) {
                return None;
            }
            match surface.get_current_texture() {
                wgpu::CurrentSurfaceTexture::Success(texture)
                | wgpu::CurrentSurfaceTexture::Suboptimal(texture) => Some(texture),
                _ => None,
            }
        }
        _ => None,
    }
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
