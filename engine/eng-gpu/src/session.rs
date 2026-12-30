//! Session creation and custody. A session is created once per run mode by
//! the host and lives for the process; the access handle renderer bricks
//! capture borrows the leaked inner state, the way the testing environment
//! shares its log. Calling [`Session::close`] releases the GPU objects
//! (surface, window handle, device, pipelines) cleanly while keeping the
//! leaked mutex cell safe to observe as dormant.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};

use crate::GpuError;
use crate::access::GpuAccess;
use crate::picture::{Picture, PictureTextures, no_picture};

/// How the host runs: no GPU at all, or a headless offscreen target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Simulation-only: never initializes a display or graphics adapter.
    Dormant,
    /// Headless rendering into a texture (read back on demand).
    Offscreen { width: u32, height: u32 },
}

/// Overrides adapter selection. The host reads `ENG_GPU_ADAPTER` and passes
/// the parsed value here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdapterOverride {
    /// Hardware preferred, software fallback allowed.
    Auto,
    /// Software only.
    Software,
    /// Behave exactly as if no adapter exists.
    None,
}

pub(crate) type SurfaceFactory = Box<
    dyn Fn(&wgpu::Instance) -> Result<wgpu::Surface<'static>, wgpu::CreateSurfaceError>
        + Send
        + Sync,
>;

/// What a frame draws into: a texture the host owns, or the surface of a
/// window the host owns. The texture is rebuilt on resize; the surface is
/// reconfigured in place, or recreated from `recreate_surface` if lost.
pub(crate) enum Target {
    Offscreen(wgpu::Texture),
    Windowed {
        surface: wgpu::Surface<'static>,
        config: wgpu::SurfaceConfiguration,
        recreate_surface: SurfaceFactory,
        configured: bool,
        configure_failures: u32,
    },
}

pub(crate) struct Gpu {
    pub(crate) instance: wgpu::Instance,
    pub(crate) device: wgpu::Device,
    pub(crate) queue: wgpu::Queue,
    pub(crate) target: Target,
    pub(crate) format: wgpu::TextureFormat,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) software: bool,
    pub(crate) lost: Arc<AtomicBool>,
    pub(crate) loss_streak: u32,
    pub(crate) clean_frames: u32,
    pub(crate) pipelines: BTreeMap<&'static str, Arc<wgpu::RenderPipeline>>,
    pub(crate) textures: BTreeMap<String, Arc<wgpu::Texture>>,
    pub(crate) buffers: BTreeMap<String, Arc<wgpu::Buffer>>,
    pub(crate) picture: Option<PictureTextures>,
}

pub(crate) struct Inner {
    pub(crate) gpu: Option<Gpu>,
    pub(crate) adapter: AdapterOverride,
    pub(crate) presented_frames: u64,
}

/// The host-held GPU session. Custody of device objects lives here; renderer
/// bricks receive only the fixed `Copy` access handle.
pub struct Session {
    inner: &'static Mutex<Inner>,
}

impl Session {
    /// Creates a session for one run mode. A dormant session never requests
    /// an adapter, so simulation-only runs work on hosts with no GPU.
    pub fn create(mode: &Mode, adapter: AdapterOverride) -> Result<Self, GpuError> {
        let gpu = match mode {
            Mode::Dormant => None,
            Mode::Offscreen { width, height } => {
                if *width == 0 || *height == 0 {
                    return Err(GpuError::new(
                        "platform.invalid_target",
                        format!("An offscreen target must be at least 1x1, not {width}x{height}."),
                        "Give the capture target a positive size.",
                    ));
                }
                Some(open_gpu(adapter, *width, *height)?)
            }
        };
        let inner = Box::leak(Box::new(Mutex::new(Inner {
            gpu,
            adapter,
            presented_frames: 0,
        })));
        Ok(Self { inner })
    }

    /// Creates a session whose target is a window's surface. The host owns
    /// the window and passes it as an `Arc` so the surface outlives the
    /// event loop's borrowing rules. Zero size is rejected: a hidden window
    /// starts at 1x1 and resizes down, never the other way.
    pub fn create_windowed<W>(
        window: Arc<W>,
        width: u32,
        height: u32,
        adapter: AdapterOverride,
    ) -> Result<Self, GpuError>
    where
        Arc<W>: Into<wgpu::SurfaceTarget<'static>>,
        W: Send + Sync + 'static,
    {
        if width == 0 || height == 0 {
            return Err(GpuError::new(
                "platform.invalid_target",
                format!("A windowed target must open at least 1x1, not {width}x{height}."),
                "Open the window with a positive size; resize down later.",
            ));
        }
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let surface = instance
            .create_surface(Arc::clone(&window))
            .map_err(|error| {
                GpuError::new(
                    "platform.window_failed",
                    format!("The window cannot provide a drawing surface: {error}."),
                    "Create the window on the main thread before opening the session.",
                )
            })?;
        let recreate_surface: SurfaceFactory =
            Box::new(move |inst| inst.create_surface(Arc::clone(&window)));
        let (selected, device, queue, software, lost) =
            open_device(&instance, adapter, Some(&surface))?;
        let limit = device.limits().max_texture_dimension_2d;
        let width = width.min(limit);
        let height = height.min(limit);
        let config = surface_config(&surface, &selected, width, height)?;
        let configured = match configure_surface(&device, &surface, &config) {
            Ok(()) => !lost.load(Ordering::Acquire),
            Err(error) => {
                if lost.load(Ordering::Acquire) {
                    false
                } else {
                    return Err(surface_configure_error(&error));
                }
            }
        };
        let format = config.format;
        let gpu = Gpu {
            instance,
            device,
            queue,
            target: Target::Windowed {
                surface,
                config,
                recreate_surface,
                configured,
                configure_failures: 0,
            },
            format,
            width,
            height,
            software,
            lost,
            loss_streak: 0,
            clean_frames: 0,
            pipelines: BTreeMap::new(),
            textures: BTreeMap::new(),
            buffers: BTreeMap::new(),
            picture: None,
        };
        let inner = Box::leak(Box::new(Mutex::new(Inner {
            gpu: Some(gpu),
            adapter,
            presented_frames: 0,
        })));
        Ok(Self { inner })
    }

    /// Releases the GPU objects (surface, window handle, device, pipelines)
    /// cleanly on shutdown. Subsequent frames through any captured `GpuAccess`
    /// behave as dormant no-ops.
    pub fn close(&self) -> Result<(), GpuError> {
        let mut inner = try_lock_inner(self.inner)?;
        inner.gpu = None;
        Ok(())
    }

    /// Whether the session's adapter is a software implementation.
    pub fn adapter_is_software(&self) -> Result<bool, GpuError> {
        let inner = try_lock_inner(self.inner)?;
        Ok(inner.gpu.as_ref().is_some_and(|gpu| gpu.software))
    }

    /// Maximum 2D texture dimension supported by the active device, or `None`
    /// when the session is dormant or closed.
    pub fn texture_dimension_limit(&self) -> Result<Option<u32>, GpuError> {
        let inner = try_lock_inner(self.inner)?;
        Ok(inner
            .gpu
            .as_ref()
            .map(|gpu| gpu.device.limits().max_texture_dimension_2d))
    }

    /// The fixed handle the host passes once into a renderer brick's
    /// constructor. Copy: every copy names this same session.
    pub fn access(&self) -> GpuAccess {
        GpuAccess::new(self.inner)
    }

    /// Changes the target size. Zero width or height suspends drawing:
    /// frames open as no-ops until a positive size returns, and a windowed
    /// surface is never configured to zero, which wgpu forbids. A dormant or
    /// closed session records nothing. Positive sizes above the device's 2D
    /// texture limit fail with `platform.invalid_target` and leave the current
    /// target unchanged.
    pub fn resize(&self, width: u32, height: u32) -> Result<(), GpuError> {
        let mut inner = try_lock_inner(self.inner)?;
        if let Some(gpu) = inner.gpu.as_mut() {
            if width > 0 && height > 0 {
                validate_target_size(&gpu.device, width, height)?;
                match &mut gpu.target {
                    Target::Offscreen(_) => {
                        gpu.target = Target::Offscreen(target_texture(&gpu.device, width, height));
                    }
                    Target::Windowed {
                        surface,
                        config,
                        configured,
                        ..
                    } => {
                        config.width = width;
                        config.height = height;
                        // No frame can be open here: the host resizes strictly
                        // between frames, so no surface texture is alive.
                        // Any configure failure (transient InvalidSurface or
                        // concurrent device loss) leaves `configured = false`
                        // so the next frame recovers via `ensure_configured()`.
                        *configured = configure_surface(&gpu.device, surface, config).is_ok()
                            && !gpu.lost.load(Ordering::Acquire);
                    }
                }
            }
            gpu.width = width;
            gpu.height = height;
        }
        Ok(())
    }

    /// Reads the offscreen target back as tightly packed RGBA8 bytes,
    /// `width * height * 4`, padding stripped. Synchronous: the device is
    /// polled until the copy completes. Returns `platform.device_lost` if the
    /// device was lost before or during the copy.
    pub fn readback(&self) -> Result<Vec<u8>, GpuError> {
        let inner = try_lock_inner(self.inner)?;
        let gpu = match inner.gpu.as_ref() {
            Some(gpu) => gpu,
            None => {
                return Err(readback_no_target(
                    "A dormant session has no target to read.",
                ));
            }
        };
        reject_lost(gpu)?;
        if gpu.width == 0 || gpu.height == 0 {
            return Err(readback_no_target(
                "The target is suspended at zero size; there is nothing to read.",
            ));
        }
        let target = match &gpu.target {
            Target::Offscreen(texture) => texture,
            Target::Windowed { .. } => {
                return Err(readback_no_target(
                    "A windowed target presents to the window; it cannot be read back.",
                ));
            }
        };
        read_texture(gpu, target)
    }

    /// Reads back the picture that the latest frame drew, in a window or
    /// offscreen, before any enlarging. `platform.no_picture` if it drew none.
    pub fn picture(&self) -> Result<Picture, GpuError> {
        let inner = try_lock_inner(self.inner)?;
        let gpu = inner.gpu.as_ref().ok_or_else(no_picture)?;
        reject_lost(gpu)?;
        if gpu.width == 0 || gpu.height == 0 {
            return Err(GpuError::new(
                "platform.no_picture",
                "The window is minimized or has no size, so nothing was drawn.",
                "Show the window again and draw the tick before reading its picture.",
            ));
        }
        let textures = gpu.picture.as_ref().filter(|picture| picture.drawn);
        let color = &textures.ok_or_else(no_picture)?.color;
        Ok(Picture {
            width: color.width(),
            height: color.height(),
            rgba: read_texture(gpu, color)?,
        })
    }

    /// Destroys the active device in an orderly way and polls once so wgpu
    /// delivers the device-lost callback. Used by tests that verify automatic
    /// recovery on the next [`GpuAccess::frame`] without calling [`Self::recreate`].
    #[doc(hidden)]
    pub fn destroy_device(&self) -> Result<(), GpuError> {
        let inner = try_lock_inner(self.inner)?;
        if let Some(gpu) = inner.gpu.as_ref() {
            gpu.device.destroy();
            let _ = wait_idle(&gpu.device);
        }
        Ok(())
    }

    /// Recreates the device after loss or suspension. Stored pipelines,
    /// textures and buffers are invalidated; frames rebuild them on next use. A
    /// dormant or closed session has nothing to recreate. Failure is
    /// unrecoverable loss.
    pub fn recreate(&self) -> Result<(), GpuError> {
        let mut inner = try_lock_inner(self.inner)?;
        let adapter = inner.adapter;
        let Some(gpu) = inner.gpu.as_mut() else {
            return Ok(());
        };
        recreate_gpu(gpu, adapter)?;
        gpu.loss_streak = 0;
        gpu.clean_frames = 0;
        Ok(())
    }
}

fn reject_lost(gpu: &Gpu) -> Result<(), GpuError> {
    if gpu.lost.load(Ordering::Acquire) {
        return Err(GpuError::new(
            "platform.device_lost",
            "The graphics device was lost before readback could run.",
            "Draw the next frame or call recreate() before reading back.",
        ));
    }
    Ok(())
}

/// A copy that stopped because the device is gone says so, and the caller can
/// draw again. Any other failure would only repeat itself.
fn copy_failed(lost: &AtomicBool, message: String) -> GpuError {
    if lost.load(Ordering::Acquire) {
        return GpuError::new(
            "platform.device_lost",
            message,
            "Draw the next frame or call recreate() before reading back.",
        );
    }
    readback_device_failed(message)
}

/// Waits for the device. When Vulkan first notices a lost device here, wgpu
/// 31.0.1 panics instead of returning an error (`Device::poll` in its
/// `wgpu_core` backend). That panic ends here and marks the device as lost; the
/// next frame replaces it.
fn finish<T, E: std::fmt::Display>(
    lost: &AtomicBool,
    wait: impl FnOnce() -> Result<T, E>,
) -> Result<(), GpuError> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(wait)) {
        Ok(Ok(_)) => Ok(()),
        Ok(Err(error)) => Err(copy_failed(
            lost,
            format!("The device could not finish the readback copy: {error}."),
        )),
        Err(cause) => {
            lost.store(true, Ordering::Release);
            let text = cause.downcast_ref::<String>().map(String::as_str);
            let text = text.or_else(|| cause.downcast_ref::<&str>().copied());
            let cause = text.unwrap_or("wgpu gave no reason");
            Err(copy_failed(
                lost,
                format!("The graphics device was lost during the readback copy: {cause}"),
            ))
        }
    }
}

/// Copies an RGBA8 texture into bytes and strips the row padding.
fn read_texture(gpu: &Gpu, texture: &wgpu::Texture) -> Result<Vec<u8>, GpuError> {
    let width = texture.width() as usize;
    let height = texture.height() as usize;
    let row_bytes = width * 4;
    let padded = row_bytes.div_ceil(256) * 256;
    let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("eng-gpu readback"),
        size: (padded * height) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("eng-gpu readback"),
        });
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded as u32),
                rows_per_image: Some(texture.height()),
            },
        },
        wgpu::Extent3d {
            width: texture.width(),
            height: texture.height(),
            depth_or_array_layers: 1,
        },
    );
    gpu.queue.submit([encoder.finish()]);
    if gpu.lost.load(Ordering::Acquire) {
        return Err(GpuError::new(
            "platform.device_lost",
            "The graphics device was lost while submitting the readback copy.",
            "Recreate the session or draw the next frame to recover the device before reading back.",
        ));
    }
    let (sender, receiver) = std::sync::mpsc::channel();
    buffer.map_async(wgpu::MapMode::Read, .., move |result| {
        drop(sender.send(result));
    });
    finish(&gpu.lost, || wait_idle(&gpu.device))?;
    match receiver.recv() {
        Ok(Ok(())) => {}
        Ok(Err(error)) => {
            return Err(copy_failed(
                &gpu.lost,
                format!("The readback buffer could not be mapped: {error}."),
            ));
        }
        Err(error) => {
            return Err(copy_failed(
                &gpu.lost,
                format!("The readback completion signal was lost: {error}."),
            ));
        }
    }
    let mapped = match buffer.slice(..).get_mapped_range() {
        Ok(mapped) => mapped,
        Err(error) => {
            return Err(copy_failed(
                &gpu.lost,
                format!("The readback bytes could not be read: {error}."),
            ));
        }
    };
    let mut bytes = vec![0u8; row_bytes * height];
    for row in 0..height {
        bytes[row * row_bytes..(row + 1) * row_bytes]
            .copy_from_slice(&mapped[row * padded..row * padded + row_bytes]);
    }
    drop(mapped);
    buffer.unmap();
    Ok(bytes)
}

pub(crate) fn try_lock_inner(
    inner: &'static Mutex<Inner>,
) -> Result<MutexGuard<'static, Inner>, GpuError> {
    match inner.try_lock() {
        Ok(guard) => Ok(guard),
        Err(TryLockError::Poisoned(poison)) => Ok(poison.into_inner()),
        Err(TryLockError::WouldBlock) => Err(GpuError::new(
            "platform.reentrant_frame",
            "GPU session is already locked by an active frame or another thread.",
            "Finish the active GpuAccess::frame closure (and serialize session calls across threads) before calling frame, resize, readback, recreate, or close.",
        )),
    }
}

pub(crate) fn recreate_gpu(gpu: &mut Gpu, adapter: AdapterOverride) -> Result<(), GpuError> {
    let fresh_surface = match &gpu.target {
        Target::Offscreen(_) => None,
        Target::Windowed {
            recreate_surface, ..
        } => Some(recreate_surface(&gpu.instance).map_err(|error| {
            GpuError::new(
                "platform.window_failed",
                format!("The window surface could not be recreated: {error}."),
                "Restart the run; the window can no longer provide a drawing surface.",
            )
        })?),
    };
    let (selected, device, queue, software, lost) =
        open_device(&gpu.instance, adapter, fresh_surface.as_ref()).map_err(|cause| {
            GpuError::new(
                "platform.device_lost",
                format!(
                    "The graphics device could not be recreated: {}",
                    cause.message
                ),
                "Restart the run; the adapter no longer provides a device.",
            )
        })?;
    if gpu.width > 0 && gpu.height > 0 {
        validate_target_size(&device, gpu.width, gpu.height)?;
    }
    match &mut gpu.target {
        Target::Offscreen(_) => {
            if gpu.width > 0 && gpu.height > 0 {
                gpu.target = Target::Offscreen(target_texture(&device, gpu.width, gpu.height));
            }
        }
        Target::Windowed {
            surface,
            config,
            configured,
            configure_failures,
            ..
        } => {
            if let Some(fresh) = fresh_surface {
                *surface = fresh;
                *configured = false;
                *configure_failures = 0;
            }
            let new_config =
                surface_config(surface, &selected, gpu.width.max(1), gpu.height.max(1))?;
            gpu.format = new_config.format;
            *config = new_config;
            if gpu.width > 0 && gpu.height > 0 {
                // Defer any configure failure to the next frame's
                // `ensure_configured()` so transient InvalidSurface errors
                // during device-loss recovery do not abort the session before
                // the new device is stored.
                *configured = configure_surface(&device, surface, config).is_ok()
                    && !lost.load(Ordering::Acquire);
            } else {
                *configured = false;
            }
        }
    }
    gpu.device = device;
    gpu.queue = queue;
    gpu.software = software;
    gpu.lost = lost;
    gpu.pipelines.clear();
    gpu.textures.clear();
    gpu.buffers.clear();
    gpu.picture = None;
    Ok(())
}

/// Computes a surface configuration for `(width, height)`, picking an 8-bit
/// non-sRGB format (`Bgra8Unorm` or `Rgba8Unorm`) so windowed color values
/// match offscreen `Rgba8Unorm`, and requesting `AutoVsync` to avoid tearing.
fn surface_config(
    surface: &wgpu::Surface<'_>,
    adapter: &wgpu::Adapter,
    width: u32,
    height: u32,
) -> Result<wgpu::SurfaceConfiguration, GpuError> {
    let mut config = surface
        .get_default_config(adapter, width, height)
        .ok_or_else(|| {
            GpuError::new(
                "platform.unsupported_host",
                "The adapter cannot draw into this window's surface.",
                "Update the graphics driver or run offscreen.",
            )
        })?;
    let caps = surface.get_capabilities(adapter);
    let format = [
        wgpu::TextureFormat::Bgra8Unorm,
        wgpu::TextureFormat::Rgba8Unorm,
    ]
    .into_iter()
    .find(|wanted| caps.formats.contains(wanted))
    .ok_or_else(|| {
        GpuError::new(
            "platform.unsupported_host",
            format!(
                "The window surface offers no 8-bit non-sRGB format (available: {:?}).",
                caps.formats
            ),
            "Update the graphics driver or run offscreen.",
        )
    })?;
    config.format = format;
    config.present_mode = wgpu::PresentMode::AutoVsync;
    Ok(config)
}

/// Blocks until the device is idle. wgpu 31.0.1 panics here when the driver
/// reports a loss, so readback checks `Gpu::lost` first and no frame calls
/// this. A device we destroyed ourselves is safe to wait for.
#[expect(
    clippy::disallowed_methods,
    reason = "The one blocking poll: readback and orderly destruction need it."
)]
fn wait_idle(device: &wgpu::Device) -> Result<wgpu::PollStatus, wgpu::PollError> {
    device.poll(wgpu::PollType::Wait {
        submission_index: None,
        timeout: None,
    })
}

/// Configures a surface inside a validation error scope, returning any
/// validation error so callers can distinguish a real configuration failure on
/// a healthy device from concurrent device loss.
#[expect(
    clippy::disallowed_methods,
    reason = "The one configure call, inside the error scope that keeps it from panicking."
)]
pub(crate) fn configure_surface(
    device: &wgpu::Device,
    surface: &wgpu::Surface<'_>,
    config: &wgpu::SurfaceConfiguration,
) -> Result<(), wgpu::Error> {
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    surface.configure(device, config);
    match block_on(scope.pop()) {
        None => Ok(()),
        Some(error) => Err(error),
    }
}

pub(crate) fn surface_configure_error(error: &wgpu::Error) -> GpuError {
    GpuError::new(
        "platform.window_failed",
        format!("The window surface could not be configured: {error}."),
        "Check the window size and surface format, or restart the run.",
    )
}

/// Drives a wgpu future to completion. Native adapter/device requests resolve
/// inline without external wakeups, so a no-op waker is enough and no async
/// runtime dependency is needed.
pub(crate) fn block_on<F: Future>(future: F) -> F::Output {
    let waker = std::task::Waker::noop();
    let mut context = std::task::Context::from_waker(waker);
    let mut pinned = std::pin::pin!(future);
    loop {
        match pinned.as_mut().poll(&mut context) {
            std::task::Poll::Ready(output) => return output,
            std::task::Poll::Pending => std::thread::yield_now(),
        }
    }
}

pub(crate) fn validate_target_size(
    device: &wgpu::Device,
    width: u32,
    height: u32,
) -> Result<(), GpuError> {
    let limit = device.limits().max_texture_dimension_2d;
    if width > limit || height > limit {
        return Err(GpuError::new(
            "platform.invalid_target",
            format!("Target size {width}x{height} exceeds the device limit of {limit}x{limit}."),
            format!("Keep both target dimensions within {limit} pixels."),
        ));
    }
    Ok(())
}

pub(crate) fn target_texture(device: &wgpu::Device, width: u32, height: u32) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("eng-gpu target"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
        texture_binding_view_dimension: None,
    })
}

fn open_candidate(
    instance: &wgpu::Instance,
    fallback: bool,
    compatible: Option<&wgpu::Surface<'_>>,
) -> Result<
    (
        wgpu::Adapter,
        wgpu::Device,
        wgpu::Queue,
        bool,
        Arc<AtomicBool>,
    ),
    GpuError,
> {
    let selected = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        force_fallback_adapter: fallback,
        compatible_surface: compatible,
        apply_limit_buckets: false,
    }))
    .map_err(|error| {
        no_adapter(format!(
            "No graphics adapter satisfies the request: {error}."
        ))
    })?;
    let software = selected.get_info().device_type == wgpu::DeviceType::Cpu;
    #[expect(
        clippy::disallowed_methods,
        reason = "The one place a device opens; its loss and error handlers are set below."
    )]
    let (device, queue) = block_on(selected.request_device(&wgpu::DeviceDescriptor::default()))
        .map_err(|error| {
            GpuError::new(
                "platform.unsupported_host",
                format!("The adapter cannot provide a device: {error}."),
                "Update the graphics driver or run simulation-only.",
            )
        })?;
    let lost = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&lost);
    device.set_device_lost_callback(move |_reason, _message| {
        flag.store(true, Ordering::Release);
    });
    let error_flag = Arc::clone(&lost);
    device.on_uncaptured_error(Arc::new(move |error| {
        if error_flag.load(Ordering::Acquire) {
            return;
        }
        #[expect(
            clippy::panic,
            reason = "wgpu uncaptured errors on a live device indicate a programmer bug and must stay loud"
        )]
        {
            panic!("unhandled wgpu device error: {error}");
        }
    }));
    Ok((selected, device, queue, software, lost))
}

fn open_device(
    instance: &wgpu::Instance,
    adapter: AdapterOverride,
    compatible: Option<&wgpu::Surface<'_>>,
) -> Result<
    (
        wgpu::Adapter,
        wgpu::Device,
        wgpu::Queue,
        bool,
        Arc<AtomicBool>,
    ),
    GpuError,
> {
    match adapter {
        AdapterOverride::None => Err(no_adapter(
            "No graphics adapter satisfies the request (disabled by AdapterOverride::None).",
        )),
        AdapterOverride::Software => open_candidate(instance, true, compatible),
        AdapterOverride::Auto => open_candidate(instance, false, compatible).or_else(|hw_err| {
            open_candidate(instance, true, compatible).map_err(|sw_err| {
                if hw_err.code == "platform.unsupported_host" {
                    GpuError::new(
                        "platform.unsupported_host",
                        format!("{} Fallback failed: {}", hw_err.message, sw_err.message),
                        hw_err.hint,
                    )
                } else {
                    sw_err
                }
            })
        }),
    }
}

fn open_gpu(adapter: AdapterOverride, width: u32, height: u32) -> Result<Gpu, GpuError> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let (_selected, device, queue, software, lost) = open_device(&instance, adapter, None)?;
    validate_target_size(&device, width, height)?;
    let target = Target::Offscreen(target_texture(&device, width, height));
    Ok(Gpu {
        instance,
        device,
        queue,
        target,
        format: wgpu::TextureFormat::Rgba8Unorm,
        width,
        height,
        software,
        lost,
        loss_streak: 0,
        clean_frames: 0,
        pipelines: BTreeMap::new(),
        textures: BTreeMap::new(),
        buffers: BTreeMap::new(),
        picture: None,
    })
}

fn readback_no_target(message: &str) -> GpuError {
    GpuError::new(
        "platform.readback_failed",
        message,
        "Read back only from a live offscreen target of positive size.",
    )
}

fn readback_device_failed(message: impl Into<String>) -> GpuError {
    GpuError::new(
        "platform.readback_failed",
        message,
        "Call recreate() on the session and draw the frame again.",
    )
}

fn no_adapter(message: impl Into<String>) -> GpuError {
    GpuError::new(
        "platform.no_adapter",
        message,
        "Install software Vulkan drivers or run simulation-only.",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    type Wait = fn() -> Result<(), String>;

    /// A real loss inside wgpu cannot be staged, so this stands in for its three
    /// ways to end.
    #[test]
    fn a_device_lost_while_waiting_is_named_and_never_unwinds() {
        #[expect(
            clippy::panic,
            reason = "It stands in for the panic in wgpu's Device::poll."
        )]
        let panics: Wait = || panic!("Error in {}: lost", "Device::poll");
        let fails: Wait = || Err("timeout".into());
        for (wait, lost, code, lost_after) in [
            (panics, false, "platform.device_lost", true),
            (fails, true, "platform.device_lost", true),
            (fails, false, "platform.readback_failed", false),
        ] {
            let flag = AtomicBool::new(lost);
            let error = finish(&flag, wait).err();
            assert_eq!(error.as_ref().map(|error| error.code), Some(code));
            assert_eq!(flag.load(Ordering::Acquire), lost_after);
            let message = error.map(|error| error.message).unwrap_or_default();
            assert!(
                message.contains("timeout") || message.contains("Device::poll"),
                "{message}"
            );
        }
        assert_eq!(
            finish(&AtomicBool::new(false), || Ok::<_, String>(())),
            Ok(())
        );
    }
}
