mod blur;
use crate::host::Win;
use crate::raster::Boundary;
use crate::{
    Backend, Raster,
    raster::{ATLAS_WIDTH, AtlasCursor, Instance},
};
use std::collections::HashMap;

struct Live {
    texture: wgpu::Texture,
    bindings: wgpu::BindGroup,
    version: usize,
    frame: usize,
}

pub(crate) struct Gpu {
    pub(crate) software_adapter: bool,
    window: Win,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::RenderPipeline,
    viewport: wgpu::Buffer,
    instances: wgpu::Buffer,
    atlas: wgpu::Texture,
    paints: wgpu::Texture,
    paint_version: usize,
    bindings: wgpu::BindGroup,
    uploaded: AtlasCursor,
    instance_frame: usize,
    /// One texture per live surface drawn by the latest frame, by surface identity.
    surfaces: HashMap<usize, Live>,
    blank: wgpu::BindGroup,
    solid: Option<(wgpu::RenderPipeline, wgpu::BindGroup)>,
    /// Present when the surface composites alpha: what cuts the window's outline out of a finished frame.
    cut: Option<Cut>,
    /// One texture the size of the window per depth of layer in use, with the bindings that sample it.
    layers: Vec<(wgpu::TextureView, wgpu::BindGroup)>,
    layer_size: (u32, u32),
    /// What composes a layer over the pass under it, with its viewport; made when the first layer is drawn.
    compose: Option<(wgpu::RenderPipeline, wgpu::BindGroup)>,
    blur: Option<blur::BlurPasses>,
    #[cfg(windows)]
    presented_size: Option<(u32, u32)>,
}

/// The pass that clears a frame outside the window's outline (`outline.wgsl`).
struct Cut {
    pipeline: wgpu::RenderPipeline,
    bindings: wgpu::BindGroup,
    window: wgpu::Buffer,
    /// Width, height and radius last written to `window`.
    written: [f32; 3],
}

impl Gpu {
    pub(crate) fn new(
        window: Win,
        backend: Backend,
        hardware_only: bool,
        clear: bool,
        presentation: crate::Presentation,
    ) -> Result<Self, (crate::RendererFailure, String)> {
        use crate::RendererFailure as Failure;
        let backends = match backend {
            Backend::Metal => wgpu::Backends::METAL,
            Backend::Vulkan => wgpu::Backends::VULKAN,
            Backend::OpenGl => wgpu::Backends::GL,
            Backend::Software => unreachable!("software has its own surface"),
        };
        if !wgpu::Instance::enabled_backend_features().contains(backends) {
            return Err((
                Failure::NotCompiled,
                format!("{backend:?} is not available in this build"),
            ));
        }
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends,
            // This renderer issues no indirect draw, so nothing needs the pipelines that check one: building
            // them is a measurable part of opening a device.
            flags: wgpu::InstanceFlags::from_build_config()
                .difference(wgpu::InstanceFlags::VALIDATION_INDIRECT_CALL),
            ..wgpu::InstanceDescriptor::new_with_display_handle(Box::new(window.clone()))
        });
        let surface = instance.create_surface(window.clone()).map_err(|e| {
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
        })?;
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            compatible_surface: Some(&surface),
            ..Default::default()
        }))
        .map_err(|e| (Failure::Adapter, format!("{backend:?} adapter: {e}")))?;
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
        let caps = surface.get_capabilities(&adapter);
        #[cfg(feature = "frame-metrics")]
        eprintln!(
            "adapter {:?} {:?} copy_dst={}",
            backend,
            info.device_type,
            caps.usages.contains(wgpu::TextureUsages::COPY_DST)
        );
        // Prefer an unorm target so RGB blending matches the window buffer.
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| {
                matches!(
                    f,
                    wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Rgba8Unorm
                )
            })
            .or_else(|| caps.formats.first().copied())
            .ok_or_else(|| (Failure::Surface, "No compatible surface format".into()))?;
        // A window meant to be seen through needs a surface whose alpha the compositor reads. `Inherit` is what
        // X11 offers for a window with an alpha visual, and compositors read that as premultiplied.
        use wgpu::CompositeAlphaMode as Alpha;
        let alpha = clear
            .then(|| {
                [Alpha::PreMultiplied, Alpha::Inherit, Alpha::PostMultiplied]
                    .into_iter()
                    .find(|mode| caps.alpha_modes.contains(mode))
            })
            .flatten();
        let config = wgpu::SurfaceConfiguration {
            color_space: Default::default(),
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: 0,
            height: 0,
            present_mode: presentation.mode(&caps.present_modes),
            desired_maximum_frame_latency: 2,
            alpha_mode: alpha.unwrap_or(wgpu::CompositeAlphaMode::Auto),
            view_formats: vec![],
        };
        log::debug!(
            "{backend:?} surface {format:?}, {:?}, alpha {:?}, frames in flight {}",
            config.present_mode,
            caps.alpha_modes,
            config.desired_maximum_frame_latency
        );
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let pipeline = pipeline(&device, format, false);
        if let Some(error) = pollster::block_on(scope.pop()) {
            return Err((Failure::Pipeline, format!("{backend:?} pipeline: {error}")));
        }
        let viewport = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Viewport"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let instances = instance_buffer(&device, 4096);
        let atlas = table_texture(
            &device,
            ATLAS_WIDTH as u32,
            64,
            wgpu::TextureFormat::R8Unorm,
            "Glyph coverage",
        );
        let paints = table_texture(
            &device,
            PAINT_WIDTH,
            1,
            wgpu::TextureFormat::Rgba32Uint,
            "Paint parameters",
        );
        let bindings = bind_atlas(&device, &pipeline, &viewport, &atlas, &paints);
        // Transparent, for every draw range that ends without a live surface.
        let blank = bind_surface(&device, &pipeline, 1, 1).1;
        let cut = match alpha {
            Some(mode) => {
                let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
                let cut = Cut::new(&device, format, mode == Alpha::PostMultiplied);
                if let Some(error) = pollster::block_on(scope.pop()) {
                    return Err((Failure::Pipeline, format!("{backend:?} outline: {error}")));
                }
                Some(cut)
            }
            None => None,
        };
        Ok(Self {
            software_adapter,
            window,
            surface,
            config,
            device,
            queue,
            pipeline,
            viewport,
            instances,
            atlas,
            paints,
            paint_version: 0,
            bindings,
            uploaded: AtlasCursor::default(),
            instance_frame: 0,
            surfaces: HashMap::new(),
            blank,
            solid: None,
            cut,
            layers: Vec::new(),
            layer_size: (0, 0),
            compose: None,
            blur: None,
            #[cfg(windows)]
            presented_size: None,
        })
    }

    fn upload(&mut self, raster: &Raster) -> Result<(), String> {
        let rows = raster.atlas.rows();
        let mut rebind = false;
        if rows > self.atlas.height() {
            let limit = self.device.limits().max_texture_dimension_2d;
            if rows > limit {
                return Err(format!(
                    "Glyph atlas needs {rows} rows, device supports {limit}"
                ));
            }
            self.atlas = table_texture(
                &self.device,
                ATLAS_WIDTH as u32,
                rows.next_power_of_two().min(limit),
                wgpu::TextureFormat::R8Unorm,
                "Glyph coverage",
            );
            rebind = true;
            self.uploaded = AtlasCursor::default();
        }
        if self.paint_version != raster.paints.version {
            let data = &raster.paints.data;
            let width = PAINT_WIDTH as usize;
            let rows = data.len().div_ceil(width);
            if rows > self.paints.height() as usize {
                let limit = self.device.limits().max_texture_dimension_2d;
                if rows > limit as usize {
                    return Err(format!(
                        "Paint table needs {rows} rows, device supports {limit}"
                    ));
                }
                self.paints = table_texture(
                    &self.device,
                    PAINT_WIDTH,
                    (rows as u32).next_power_of_two().min(limit),
                    wgpu::TextureFormat::Rgba32Uint,
                    "Paint parameters",
                );
                rebind = true;
                self.blur = None;
            }
            // Write the final partial row separately rather than allocating padding.
            let whole = data.len() / width;
            let (full, tail) = data.split_at(whole * width);
            for (records, y, w, h) in [
                (full, 0, PAINT_WIDTH, whole as u32),
                (tail, whole as u32, tail.len() as u32, 1),
            ] {
                if records.is_empty() {
                    continue;
                }
                self.queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        origin: wgpu::Origin3d { x: 0, y, z: 0 },
                        ..self.paints.as_image_copy()
                    },
                    bytemuck::cast_slice(records),
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(w * 16),
                        rows_per_image: None,
                    },
                    wgpu::Extent3d {
                        width: w,
                        height: h,
                        depth_or_array_layers: 1,
                    },
                );
            }
            self.paint_version = raster.paints.version;
        }
        if rebind {
            self.bindings = bind_atlas(
                &self.device,
                &self.pipeline,
                &self.viewport,
                &self.atlas,
                &self.paints,
            );
            if let Some((pipeline, bindings)) = &mut self.compose {
                *bindings = layer_bindings(&self.device, pipeline, &self.viewport, &self.paints);
            }
        }
        if let Some((y, pixels)) = raster.atlas.changes(&mut self.uploaded) {
            self.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    origin: wgpu::Origin3d { x: 0, y, z: 0 },
                    ..self.atlas.as_image_copy()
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
        let bytes = std::mem::size_of_val(raster.instances.as_slice()) as u64;
        if bytes > self.instances.size() {
            let limit = self.device.limits().max_buffer_size;
            if bytes > limit {
                return Err(format!(
                    "Instance data needs {bytes} bytes, device supports {limit}"
                ));
            }
            self.instances = instance_buffer(&self.device, bytes.next_power_of_two().min(limit));
            self.instance_frame = 0;
        }
        raster.visit_uploads(self.instance_frame, |range| {
            let offset = (range.start * size_of::<Instance>()) as u64;
            self.queue.write_buffer(
                &self.instances,
                offset,
                bytemuck::cast_slice(&raster.instances[range]),
            );
        });
        self.instance_frame = raster.frame;
        self.upload_surfaces(raster);
        Ok(())
    }

    /// Have a texture for every depth of layer this frame draws, at the size of the window.
    fn prepare_layers(&mut self, raster: &Raster, width: u32, height: u32) -> Result<(), String> {
        let (mut depth, mut deepest) = (0_usize, 0);
        for &(_, boundary) in &raster.layers {
            match boundary {
                Boundary::Start => depth += 1,
                Boundary::End => depth -= 1,
                Boundary::Blur => continue,
            }
            deepest = deepest.max(depth);
        }
        if deepest == 0 {
            return Ok(());
        }
        let scope = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let (compose, _) = self.compose.get_or_insert_with(|| {
            let compose = compose_pipeline(&self.device, self.config.format);
            let viewport = layer_bindings(&self.device, &compose, &self.viewport, &self.paints);
            (compose, viewport)
        });
        if self.layer_size != (width, height) {
            self.layer_size = (width, height);
            self.layers.clear();
            self.blur = None;
        }
        while self.layers.len() < deepest {
            let texture = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("Layer"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: self.config.format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
                texture_binding_view_dimension: Some(wgpu::TextureViewDimension::D2),
            });
            let view = texture.create_view(&Default::default());
            let bindings = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Layer"),
                layout: &compose.get_bind_group_layout(1),
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                }],
            });
            self.layers.push((view, bindings));
        }
        match pollster::block_on(scope.pop()) {
            Some(error) => Err(format!("Layer: {error}")),
            None => Ok(()),
        }
    }

    // A surface the device cannot hold is left out of this device's frame: what
    // another program sends must not cost the window its renderer.
    fn upload_surfaces(&mut self, raster: &Raster) {
        let limit = self.device.limits().max_texture_dimension_2d;
        for (_, surface) in &raster.surfaces {
            let (width, height) = surface.size();
            let pixels = surface.bytes();
            if pixels.is_empty() || width.max(height) > limit {
                continue;
            }
            let live = match self.surfaces.entry(surface.id()) {
                std::collections::hash_map::Entry::Occupied(live)
                    if (live.get().texture.width(), live.get().texture.height())
                        == (width, height) =>
                {
                    live.into_mut()
                }
                entry => {
                    let (texture, bindings) =
                        bind_surface(&self.device, &self.pipeline, width, height);
                    entry
                        .insert_entry(Live {
                            texture,
                            bindings,
                            version: 0,
                            frame: 0,
                        })
                        .into_mut()
                }
            };
            live.frame = raster.frame;
            if live.version != surface.version() {
                live.version = surface.version();
                self.queue.write_texture(
                    live.texture.as_image_copy(),
                    pixels,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(width * 4),
                        rows_per_image: None,
                    },
                    live.texture.size(),
                );
            }
        }
        self.surfaces.retain(|_, live| live.frame == raster.frame);
    }

    /// True only when the submitted image is a valid base for the next application frame.
    pub(crate) fn draw(
        &mut self,
        raster: &Raster,
        width: u32,
        height: u32,
        mut clock: crate::timing::Frame,
    ) -> Result<bool, String> {
        if width == 0 || height == 0 {
            return Ok(false);
        }
        if (width, height) != (self.config.width, self.config.height) {
            if width.max(height) > self.device.limits().max_texture_dimension_2d {
                return Err("Window exceeds GPU texture limits".into());
            }
            self.config.width = width;
            self.config.height = height;
            self.surface.configure(&self.device, &self.config);
            let viewport = [
                2.0 / width as f32,
                -2.0 / height as f32,
                u8::from(matches!(
                    self.config.format,
                    wgpu::TextureFormat::Bgra8UnormSrgb | wgpu::TextureFormat::Rgba8UnormSrgb
                )) as f32,
                0.0,
            ];
            self.queue
                .write_buffer(&self.viewport, 0, bytemuck::bytes_of(&viewport));
        }
        use wgpu::CurrentSurfaceTexture as Frame;
        let frame = match self.surface.get_current_texture() {
            Frame::Lost | Frame::Outdated => {
                self.surface.configure(&self.device, &self.config);
                self.surface.get_current_texture()
            }
            result => result,
        };
        let frame = match frame {
            Frame::Success(frame) => frame,
            Frame::Suboptimal(frame) => {
                self.config.width = 0;
                frame
            }
            Frame::Occluded => return Ok(false),
            Frame::Timeout => {
                self.window.request_redraw();
                return Ok(false);
            }
            error => return Err(format!("Acquiring surface: {error:?}")),
        };
        clock.lap();
        self.upload(raster)?;
        // Only fully opaque batches can skip blending and atlas lookups. Keep
        // the general pipeline for the entire scene whenever coverage matters.
        let solid = raster.solid_only();
        if solid && self.solid.is_none() {
            let scope = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
            let pipeline = pipeline(&self.device, self.config.format, true);
            let bindings = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Opaque viewport"),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.viewport.as_entire_binding(),
                }],
            });
            if let Some(error) = pollster::block_on(scope.pop()) {
                return Err(format!("Solid pipeline: {error}"));
            }
            self.solid = Some((pipeline, bindings));
        }
        let view = frame.texture.create_view(&Default::default());
        self.prepare_layers(raster, width, height)?;
        self.prepare_blur(raster, width, height)?;
        let blur = self
            .blur
            .as_ref()
            .filter(|_| raster.stats().backdrop_blurs > 0);
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let (pipeline, bindings) = match &self.solid {
            Some((pipeline, bindings)) if solid => (pipeline, bindings),
            _ => (&self.pipeline, &self.bindings),
        };
        // One pass for a frame without layers. A layer is drawn on a texture of its own between the pass that
        // holds what is under it and the pass that composes it and goes on: paint order is the order of passes.
        let count = raster.instance_count() as u32;
        // The same colour the instance shader writes for this value: an sRGB attachment takes it linear.
        let linear = matches!(
            self.config.format,
            wgpu::TextureFormat::Bgra8UnormSrgb | wgpu::TextureFormat::Rgba8UnormSrgb
        );
        let channel = |shift: u32| {
            let value = f64::from((raster.backdrop >> shift) as u8) / 255.;
            match linear {
                false => value,
                true if value <= 0.04045 => value / 12.92,
                true => ((value + 0.055) / 1.055).powf(2.4),
            }
        };
        let backdrop = wgpu::Color {
            r: channel(16),
            g: channel(8),
            b: channel(0),
            a: 1.,
        };
        let marks = raster
            .layers
            .iter()
            .map(|&(index, end)| (index as u32, Some(end)));
        let (mut depth, mut from, mut fresh, mut composed) = (0, 0, true, None);
        for (to, mark) in marks.chain([(count, None)]) {
            let target = match depth {
                0 => blur.map_or(&view, blur::BlurPasses::root),
                depth => &self.layers[depth - 1].0,
            };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: match (fresh, depth) {
                            (false, _) => wgpu::LoadOp::Load,
                            (true, 0) => wgpu::LoadOp::Clear(backdrop),
                            (true, _) => wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        },
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_vertex_buffer(0, self.instances.slice(..));
            if let (Some(end), Some((compose, viewport))) = (composed, &self.compose) {
                pass.set_pipeline(compose);
                pass.set_bind_group(0, viewport, &[]);
                pass.set_bind_group(1, &self.layers[depth].1, &[]);
                pass.draw(0..4, end..end + 1);
            }
            if from < to {
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, bindings, &[]);
                // Paint order is kept: each range ends with the surface it samples.
                let mut drawn = from;
                for (slot, surface) in &raster.surfaces {
                    let end = *slot as u32 + 1;
                    if end <= from || end > to {
                        continue;
                    }
                    let live = self.surfaces.get(&surface.id());
                    pass.set_bind_group(1, live.map_or(&self.blank, |live| &live.bindings), &[]);
                    pass.draw(0..4, drawn..end);
                    drawn = end;
                }
                if drawn < to {
                    if !solid {
                        pass.set_bind_group(1, &self.blank, &[]);
                    }
                    pass.draw(0..4, drawn..to);
                }
            }
            // End the attachment pass before using its pixels as a source.
            drop(pass);
            from = to + 1;
            (depth, fresh, composed) = match mark {
                Some(Boundary::Start) => (depth + 1, true, None),
                Some(Boundary::End) => (depth - 1, false, Some(to)),
                Some(Boundary::Blur) => {
                    blur.expect("prepared backdrop").draw(
                        self,
                        &mut encoder,
                        raster,
                        to,
                        depth,
                        target,
                    );
                    (depth, false, None)
                }
                None => (depth, false, None),
            };
        }
        if let Some(blur) = blur {
            blur.present(&mut encoder, &view);
        }
        if let (Some(cut), Some(radius)) = (&mut self.cut, raster.outline)
            && radius > 0.
        {
            let window = [
                width as f32,
                height as f32,
                radius.min(width.min(height) as f32 * 0.5),
            ];
            if cut.written != window {
                cut.written = window;
                self.queue.write_buffer(
                    &cut.window,
                    0,
                    bytemuck::bytes_of(&[window[0], window[1], window[2], 0.]),
                );
            }
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&cut.pipeline);
            pass.set_bind_group(0, &cut.bindings, &[]);
            pass.draw(0..4, 0..4);
        }
        let commands = encoder.finish();
        clock.lap();
        self.queue.submit([commands]);
        clock.lap();
        #[cfg(not(target_os = "android"))]
        self.window.pre_present_notify();
        self.queue.present(frame);
        clock.presented(true);
        // On Wine a resize can clear the first successful swap (also at
        // initial Vulkan exposure). Replay once per actual size, not whenever
        // a driver reports Suboptimal for the same extent.
        #[cfg(windows)]
        if self.presented_size.replace((width, height)) != Some((width, height)) {
            self.window.request_redraw();
        }
        // A suboptimal image was presented but the next acquisition must reconfigure.
        Ok(self.config.width != 0)
    }
}

impl Cut {
    /// `straight` is a surface whose colour the compositor multiplies by alpha itself: only alpha is scaled then.
    fn new(device: &wgpu::Device, format: wgpu::TextureFormat, straight: bool) -> Self {
        let shader = device.create_shader_module(wgpu::include_wgsl!("outline.wgsl"));
        // The frame under the pass is opaque: scaling it by the corner's cover gives the composited pixel.
        let scaled = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::Zero,
            dst_factor: wgpu::BlendFactor::SrcAlpha,
            operation: wgpu::BlendOperation::Add,
        };
        let kept = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::Zero,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        };
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Window outline"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState {
                        color: if straight { kept } else { scaled },
                        alpha: scaled,
                    }),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let window = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Window outline"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Window outline"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: window.as_entire_binding(),
            }],
        });
        Self {
            pipeline,
            bindings,
            window,
            written: [0.; 3],
        }
    }
}

/// Composes a layer's texture over the target: premultiplied colour, scaled by the layer's opacity.
fn layer_bindings(
    device: &wgpu::Device,
    pipeline: &wgpu::RenderPipeline,
    viewport: &wgpu::Buffer,
    table: &wgpu::Texture,
) -> wgpu::BindGroup {
    let view = table.create_view(&Default::default());
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Layer viewport and masks"),
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: viewport.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(&view),
            },
        ],
    })
}

fn compose_pipeline(device: &wgpu::Device, format: wgpu::TextureFormat) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::include_wgsl!("layer.wgsl"));
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Layer"),
        layout: None,
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs"),
            compilation_options: Default::default(),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: size_of::<Instance>() as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                // The whole instance, as the scene's pipeline reads it; the shader takes the bounds and the colour.
                attributes: &wgpu::vertex_attr_array![
                    0 => Float32x4, 1 => Float32x4, 2 => Uint32, 3 => Float32, 4 => Uint32x2
                ],
            })],
        },
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleStrip,
            ..Default::default()
        },
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

fn instance_buffer(device: &wgpu::Device, size: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Ordered scene instances"),
        size,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

// Integer texels retain the exact f32 bits, indices and packed RGB of
// software paint records without a fragment storage buffer on GL.
const PAINT_WIDTH: u32 = 256;

fn table_texture(
    device: &wgpu::Device,
    width: u32,
    height: u32,
    format: wgpu::TextureFormat,
    label: &str,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: Some(wgpu::TextureViewDimension::D2),
    })
}

fn bind_atlas(
    device: &wgpu::Device,
    pipeline: &wgpu::RenderPipeline,
    viewport: &wgpu::Buffer,
    atlas: &wgpu::Texture,
    paints: &wgpu::Texture,
) -> wgpu::BindGroup {
    let view = atlas.create_view(&Default::default());
    let paint_view = paints.create_view(&Default::default());
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Viewport, glyphs and paint parameters"),
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: viewport.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(&view),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(&paint_view),
            },
        ],
    })
}

fn bind_surface(
    device: &wgpu::Device,
    pipeline: &wgpu::RenderPipeline,
    width: u32,
    height: u32,
) -> (wgpu::Texture, wgpu::BindGroup) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Live surface"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: Some(wgpu::TextureViewDimension::D2),
    });
    let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Live surface"),
        layout: &pipeline.get_bind_group_layout(1),
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::TextureView(&texture.create_view(&Default::default())),
        }],
    });
    (texture, bindings)
}

fn pipeline(
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
    solid: bool,
) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::include_wgsl!("shader.wgsl"));
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Ordered quads and glyphs"),
        layout: None,
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs"),
            compilation_options: Default::default(),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: size_of::<Instance>() as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &wgpu::vertex_attr_array![
                    0 => Float32x4, 1 => Float32x4, 2 => Uint32, 3 => Float32, 4 => Uint32x2
                ],
            })],
        },
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleStrip,
            ..Default::default()
        },
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some(if solid { "fs_solid" } else { "fs" }),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: (!solid).then_some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}
