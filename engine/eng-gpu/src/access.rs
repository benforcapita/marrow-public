//! The access handle: the fixed `Copy` constant a renderer brick captures at
//! construction. Every drawing call happens inside a frame scope the brick
//! opens through it; bookkeeping around the frame stays here.

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use crate::GpuError;
use crate::session::{Inner, recreate_gpu, try_lock_inner};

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
}

/// One open frame. Exists only inside [`GpuAccess::frame`]'s scope. Renderer
/// bricks issue drawing calls through it; the scope's end submits the work.
pub struct Frame<'a> {
    gpu: &'a mut crate::session::Gpu,
    encoder: wgpu::CommandEncoder,
}

impl GpuAccess {
    /// Opens a frame. The closure never runs when the session is dormant,
    /// suspended or zero-sized: nothing draws and nothing crashes, returning
    /// `Ok(false)`. Returns `Ok(true)` when a frame ran and submitted.
    ///
    /// If the device was lost since the previous frame, `eng-gpu` recreates it
    /// automatically before invoking `draw` and invalidates stored pipelines
    /// so they rebuild lazily. Unrecoverable loss returns `platform.device_lost`.
    /// If the device is lost during `draw` or submission, `frame` returns
    /// `Ok(false)` and leaves the loss flag set so the next frame recovers
    /// silently without failing the runtime.
    ///
    /// Non-reentrant: calling `frame`, `resize`, `readback`, or `recreate` on
    /// the same session from inside `draw` returns `platform.reentrant_frame`.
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
        let encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("eng-gpu frame"),
            });
        let mut frame = Frame { gpu, encoder };
        draw(&mut frame);
        let commands = frame.encoder.finish();
        frame.gpu.queue.submit([commands]);
        if frame.gpu.lost.load(Ordering::Acquire) {
            return Ok(false);
        }
        Ok(true)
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
        self.gpu
            .target
            .create_view(&wgpu::TextureViewDescriptor::default())
    }

    /// The target texture itself, for direct pixel uploads.
    ///
    /// Ordering warning: `queue.write_texture` executes before this frame's
    /// encoder commands regardless of call order, so a render pass using
    /// `LoadOp::Clear` in the same frame will erase any upload to this texture.
    /// Upload in a separate frame or draw instead.
    pub fn target_texture(&self) -> &wgpu::Texture {
        &self.gpu.target
    }

    /// The target's size in pixels this frame.
    pub fn size(&self) -> (u32, u32) {
        (self.gpu.width, self.gpu.height)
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
