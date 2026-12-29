//! The graphics device of a run, and what its windows have in common on it (D-0050): the pipelines and the texture of
//! the drawn glyphs. Opening a driver is most of the time the first window takes, so the others use what it opened.
#[cfg(not(target_os = "android"))]
use super::Painter;
use super::{Attempt, Target, blur, compose_pipeline, cut_pipeline, pipeline, table_texture};
use crate::{
    Backend, Raster, RendererFailure as Failure,
    host::Win,
    raster::{ATLAS_WIDTH, AtlasCursor},
};
use std::sync::{Arc, Mutex};

/// What a pipeline is for. Each exists once for a format of surface, from the first frame that needs it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    /// Quads, glyphs, pictures and everything else that blends with what is under it.
    Paint,
    /// The same instances where all of them are opaque quads.
    Solid,
    /// A layer over the pass under it.
    Compose,
    /// Clears what is outside the window's outline. `straight` is a surface whose colour the compositor multiplies by
    /// alpha itself.
    Cut { straight: bool },
    /// One step of a backdrop blur.
    Blur(blur::Step),
}

/// An open driver and the adapters it has. Opening it needs the display and no window, and takes the most of all.
pub(crate) struct Driver {
    backend: Backend,
    instance: wgpu::Instance,
    adapters: Vec<wgpu::Adapter>,
}

/// The adapter that can present to a window, and what is painted for that one. It holds nothing of the window, so a
/// device can be opened with it on any thread.
pub(crate) struct Choice {
    backend: Backend,
    instance: wgpu::Instance,
    adapter: wgpu::Adapter,
    /// What it is to paint for, before there is a surface: [`Target`]'s format, and how that one takes an alpha.
    #[cfg(not(target_os = "android"))]
    paints: (wgpu::TextureFormat, Option<bool>),
}

pub(crate) struct Device {
    backend: Backend,
    pub(crate) software_adapter: bool,
    instance: wgpu::Instance,
    adapter: wgpu::Adapter,
    pub(super) device: wgpu::Device,
    pub(super) queue: wgpu::Queue,
    pipelines: Vec<(Kind, wgpu::TextureFormat, wgpu::RenderPipeline)>,
    /// The glyphs every window draws from. A larger one takes its place when they need more rows.
    pub(super) glyphs: wgpu::Texture,
    /// How many rows the device lets it have.
    pub(crate) rows: u32,
    uploaded: AtlasCursor,
    /// The first thing that went wrong on the device and that no check of ours was waiting for.
    fault: Arc<Mutex<Option<String>>>,
    /// Whether a frame was ever presented with it.
    pub(crate) proven: bool,
}

impl Driver {
    pub(crate) fn open(
        display: impl raw_window_handle::HasDisplayHandle + std::fmt::Debug + Send + Sync + 'static,
        backend: Backend,
    ) -> Attempt<Self> {
        let backends = match backend {
            Backend::Metal => wgpu::Backends::METAL,
            Backend::Vulkan => wgpu::Backends::VULKAN,
            Backend::OpenGl => wgpu::Backends::GL,
            Backend::Software => unreachable!("software has its own surface"),
        };
        if !wgpu::Instance::enabled_backend_features().contains(backends) {
            return Err(crate::renderer::not_built(backend));
        }
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends,
            // This renderer issues no indirect draw, so nothing needs the pipelines that check one: building
            // them is a measurable part of opening a device.
            flags: wgpu::InstanceFlags::from_build_config()
                .difference(wgpu::InstanceFlags::VALIDATION_INDIRECT_CALL),
            ..wgpu::InstanceDescriptor::new_with_display_handle(Box::new(display))
        });
        let adapters = pollster::block_on(instance.enumerate_adapters(backends));
        Ok(Self {
            backend,
            instance,
            adapters,
        })
    }

    /// The first adapter that can present to `window`, and the surface to present on. This belongs on the thread of the
    /// window.
    pub(crate) fn choose(
        self,
        window: &Win,
        clear: bool,
        presentation: crate::Presentation,
    ) -> Attempt<(Choice, Target)> {
        let Self {
            backend,
            instance,
            adapters,
        } = self;
        let mut surface = create_surface(&instance, window, backend)?;
        let mut reason = "No suitable graphics adapter found";
        for adapter in adapters {
            match Target::new(&adapter, surface, clear, presentation) {
                Ok(target) => {
                    let choice = Choice {
                        backend,
                        instance,
                        adapter,
                        #[cfg(not(target_os = "android"))]
                        paints: (target.config.format, target.straight),
                    };
                    return Ok((choice, target));
                }
                Err(back) => surface = back,
            }
            reason = "none of them can present to this window";
        }
        Err((Failure::Adapter, format!("{backend:?} adapter: {reason}")))
    }
}

impl Choice {
    pub(crate) fn open(self, hardware_only: bool) -> Attempt<Device> {
        let Self {
            backend,
            instance,
            adapter,
            ..
        } = self;
        let info = adapter.get_info();
        log::debug!(
            "{backend:?} adapter {:?} {:?} driver {:?} {:?}",
            info.device_type,
            info.name,
            info.driver,
            info.driver_info
        );
        let name = info.name.to_ascii_lowercase();
        let software_adapter = info.device_type == wgpu::DeviceType::Cpu
            || ["llvmpipe", "softpipe", "swiftshader", "lavapipe"]
                .iter()
                .any(|driver| name.contains(driver));
        if hardware_only && software_adapter {
            return Err((
                Failure::SoftwareAdapter,
                "Only a CPU adapter was available".into(),
            ));
        }
        let limits = wgpu::Limits::downlevel_webgl2_defaults()
            .using_resolution(adapter.limits())
            .using_alignment(adapter.limits());
        // A window needs a few buffers and an atlas. Reserving blocks for more than that takes over 100 MB of
        // graphics memory on Vulkan before the first frame, and gains nothing.
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            required_limits: limits,
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            ..Default::default()
        }))
        .map_err(|e| (Failure::Device, format!("{backend:?} device: {e}")))?;
        #[cfg(feature = "frame-metrics")]
        eprintln!("adapter {:?} {:?}", backend, info.device_type);
        // Left to itself, wgpu ends the process for an error nobody waits for. Of a driver that was reset it says nothing to
        // whoever asked for something, and tells it apart.
        let fault: Arc<Mutex<Option<String>>> = Arc::default();
        let heard = |fault: &Arc<Mutex<Option<String>>>| {
            let fault = fault.clone();
            move |error: String| {
                let mut first = fault
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                first.get_or_insert(error);
            }
        };
        let (wrong, lost) = (heard(&fault), heard(&fault));
        device.on_uncaptured_error(Arc::new(move |error: wgpu::Error| wrong(error.to_string())));
        device.set_device_lost_callback(move |_, message| lost(message));
        let glyphs = glyph_texture(&device, 64);
        let rows = device.limits().max_texture_dimension_2d;
        Ok(Device {
            backend,
            software_adapter,
            instance,
            adapter,
            device,
            queue,
            pipelines: Vec::new(),
            glyphs,
            rows,
            uploaded: AtlasCursor::default(),
            fault,
            proven: false,
        })
    }

    /// The same, and paints `raster` with it once where nobody sees it: whoever is given both has little left to wait for
    /// with the first frame of the window.
    #[cfg(not(target_os = "android"))]
    pub(crate) fn rehearse(
        self,
        hardware_only: bool,
        raster: &Raster,
        size: (u32, u32),
    ) -> Attempt<(Device, Painter)> {
        let (backend, (format, straight)) = (self.backend, self.paints);
        let mut device = self.open(hardware_only)?;
        let mut painter = Painter::new(&mut device, format, straight)?;
        painter
            .rehearse(&mut device, raster, size)
            .map_err(|error| (Failure::Presentation, format!("{backend:?} {error}")))?;
        Ok((device, painter))
    }
}

impl Device {
    /// What is wrong with the device, if anything is: nothing more can be drawn with it.
    pub(super) fn sound(&self) -> Result<(), String> {
        let fault = self
            .fault
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        fault.clone().map_or(Ok(()), Err)
    }

    pub(crate) fn backend(&self) -> Backend {
        self.backend
    }

    /// A surface for one more window.
    pub(crate) fn surface(
        &self,
        window: &Win,
        clear: bool,
        presentation: crate::Presentation,
    ) -> Attempt<Target> {
        let surface = create_surface(&self.instance, window, self.backend)?;
        Target::new(&self.adapter, surface, clear, presentation).map_err(|_| {
            let reason = "the device of the other windows cannot present to this one";
            (Failure::Surface, reason.into())
        })
    }

    /// The pipeline of this kind for surfaces of `format`.
    pub(super) fn pipeline(
        &mut self,
        kind: Kind,
        format: wgpu::TextureFormat,
    ) -> Result<wgpu::RenderPipeline, String> {
        let known = |one: &&(Kind, wgpu::TextureFormat, _)| one.0 == kind && one.1 == format;
        if let Some((.., made)) = self.pipelines.iter().find(known) {
            return Ok(made.clone());
        }
        let device = &self.device;
        let made = checked(device, &format!("{kind:?} pipeline"), || match kind {
            Kind::Paint => pipeline(device, format, false),
            Kind::Solid => pipeline(device, format, true),
            Kind::Compose => compose_pipeline(device, format),
            Kind::Cut { straight } => cut_pipeline(device, format, straight),
            Kind::Blur(step) => blur::pipeline(device, format, step),
        })?;
        self.pipelines.push((kind, format, made.clone()));
        Ok(made)
    }

    /// Brings the glyph texture to what `raster` draws from, whichever window's frame was uploaded last.
    pub(super) fn upload_glyphs(&mut self, raster: &Raster) -> Result<(), String> {
        let rows = raster.atlas.rows();
        if rows > self.glyphs.height() {
            let limit = self.rows;
            if rows > limit {
                return Err(format!(
                    "Glyph atlas needs {rows} rows, device supports {limit}"
                ));
            }
            self.glyphs = glyph_texture(&self.device, rows.next_power_of_two().min(limit));
            self.uploaded = AtlasCursor::default();
        }
        if let Some((y, pixels)) = raster.atlas.changes(&mut self.uploaded) {
            self.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    origin: wgpu::Origin3d { x: 0, y, z: 0 },
                    ..self.glyphs.as_image_copy()
                },
                pixels,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(ATLAS_WIDTH as u32),
                    rows_per_image: None,
                },
                wgpu::Extent3d {
                    width: ATLAS_WIDTH as u32,
                    height: rows - y,
                    depth_or_array_layers: 1,
                },
            );
        }
        Ok(())
    }
}

/// Makes something on the device, or says what the device found wrong with it.
pub(super) fn checked<T>(
    device: &wgpu::Device,
    what: &str,
    make: impl FnOnce() -> T,
) -> Result<T, String> {
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let made = make();
    match pollster::block_on(scope.pop()) {
        Some(error) => Err(format!("{what}: {error}")),
        None => Ok(made),
    }
}

fn glyph_texture(device: &wgpu::Device, rows: u32) -> wgpu::Texture {
    let format = wgpu::TextureFormat::R8Unorm;
    table_texture(device, ATLAS_WIDTH as u32, rows, format, "Glyph coverage")
}

fn create_surface(
    instance: &wgpu::Instance,
    window: &Win,
    backend: Backend,
) -> Result<wgpu::Surface<'static>, (Failure, String)> {
    #[cfg(not(target_os = "android"))]
    let target = match window.clone().pane() {
        Ok(Some(pane)) => wgpu::SurfaceTarget::from(pane),
        Ok(None) => window.clone().into(),
        Err(error) => return Err((Failure::Surface, format!("{backend:?} surface: {error}"))),
    };
    #[cfg(target_os = "android")]
    let target = window.clone();
    instance.create_surface(target).map_err(|e| {
        // On Apple systems Vulkan is a library the user installs. When the dynamic loader does not find it,
        // `wgpu` has no Vulkan instance and says only that no backend could make the surface.
        let hint = if cfg!(target_vendor = "apple") && backend == Backend::Vulkan {
            "; Vulkan on macOS needs its loader (libvulkan.dylib) and a driver such as MoltenVK where the \
             dynamic loader looks: a run path of the executable, DYLD_LIBRARY_PATH or \
             DYLD_FALLBACK_LIBRARY_PATH"
        } else {
            ""
        };
        (Failure::Surface, format!("{backend:?} surface: {e}{hint}"))
    })
}
