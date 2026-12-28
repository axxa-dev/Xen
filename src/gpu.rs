mod blur;
mod device;
use crate::host::Win;
use crate::raster::Boundary;
use crate::{Presentation, Raster, raster::Instance};
#[cfg(not(target_os = "android"))]
pub(crate) use device::Choice;
pub(crate) use device::{Device, Driver};
use device::{Kind, checked};
use std::collections::HashMap;

pub(crate) type Attempt<T> = Result<T, (crate::RendererFailure, String)>;

struct Live {
    texture: wgpu::Texture,
    bindings: wgpu::BindGroup,
    version: usize,
    frame: usize,
}

/// What one window has on the device of the run: its surface, and what paints the frames it shows.
pub(crate) struct Gpu {
    window: Win,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    painter: Painter,
    /// How many more frames until one is seen for certain: a surface has at most three on their way.
    #[cfg(not(target_os = "android"))]
    unseen: u8,
    #[cfg(windows)]
    presented_size: Option<(u32, u32)>,
}

/// What paints the frames of one window, wherever they go: everything that follows its size or its frames.
pub(crate) struct Painter {
    device: wgpu::Device,
    queue: wgpu::Queue,
    format: wgpu::TextureFormat,
    pipeline: wgpu::RenderPipeline,
    viewport: wgpu::Buffer,
    instances: wgpu::Buffer,
    /// The common texture of glyphs `bindings` read.
    glyphs: wgpu::Texture,
    paints: wgpu::Texture,
    paint_version: usize,
    bindings: wgpu::BindGroup,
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
}

/// The pass that clears a frame outside the window's outline (`outline.wgsl`).
struct Cut {
    pipeline: wgpu::RenderPipeline,
    bindings: wgpu::BindGroup,
    window: wgpu::Buffer,
    /// What was last written to `window`: its size and the radii of its corners.
    written: [f32; 8],
}

/// The surface of a window, and how an adapter is to present to it.
pub(crate) struct Target {
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    /// Whether the compositor multiplies a colour by its alpha itself. `None`: it reads no alpha.
    straight: Option<bool>,
}

impl Target {
    /// `clear` is a window meant to be seen through. Gives the surface back if the adapter cannot present to it. To ask
    /// is a talk with the system, so it is asked once.
    fn new(
        adapter: &wgpu::Adapter,
        surface: wgpu::Surface<'static>,
        clear: bool,
        presentation: Presentation,
    ) -> Result<Self, wgpu::Surface<'static>> {
        let caps = surface.get_capabilities(adapter);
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
            .or_else(|| caps.formats.first().copied());
        let Some(format) = format else {
            return Err(surface);
        };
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
            present_mode: mode(presentation, &caps.present_modes),
            desired_maximum_frame_latency: 2,
            alpha_mode: alpha.unwrap_or(wgpu::CompositeAlphaMode::Auto),
            view_formats: vec![],
        };
        log::debug!(
            "{:?} surface {format:?}, {:?}, alpha {:?}, frames in flight {}",
            adapter.get_info().backend,
            config.present_mode,
            caps.alpha_modes,
            config.desired_maximum_frame_latency
        );
        Ok(Self {
            surface,
            config,
            straight: alpha.map(|mode| mode == Alpha::PostMultiplied),
        })
    }
}

/// How to present, out of what the surface offers.
fn mode(asked: Presentation, offered: &[wgpu::PresentMode]) -> wgpu::PresentMode {
    match asked {
        Presentation::Latest if offered.contains(&wgpu::PresentMode::Mailbox) => {
            wgpu::PresentMode::Mailbox
        }
        Presentation::Latest | Presentation::Queued => wgpu::PresentMode::AutoVsync,
    }
}

impl Painter {
    /// Paints for surfaces of `format`. `straight` is [`Target::straight`].
    fn new(
        shared: &mut Device,
        format: wgpu::TextureFormat,
        straight: Option<bool>,
    ) -> Attempt<Self> {
        use crate::RendererFailure as Failure;
        let backend = shared.backend();
        let (device, queue) = (shared.device.clone(), shared.queue.clone());
        let refused = |error| (Failure::Pipeline, format!("{backend:?} {error}"));
        let pipeline = shared.pipeline(Kind::Paint, format).map_err(refused)?;
        let viewport = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Viewport"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let instances = instance_buffer(&device, 4096);
        let glyphs = shared.glyphs.clone();
        let paints = table_texture(
            &device,
            PAINT_WIDTH,
            1,
            wgpu::TextureFormat::Rgba32Uint,
            "Paint parameters",
        );
        let bindings = bind_atlas(&device, &pipeline, &viewport, &glyphs, &paints);
        // Transparent, for every draw range that ends without a live surface.
        let blank = bind_surface(&device, &pipeline, 1, 1).1;
        let cut = match straight {
            Some(straight) => {
                let pipeline = shared.pipeline(Kind::Cut { straight }, format);
                Some(Cut::new(&device, pipeline.map_err(refused)?))
            }
            None => None,
        };
        Ok(Self {
            device,
            queue,
            format,
            pipeline,
            viewport,
            instances,
            glyphs,
            paints,
            paint_version: 0,
            bindings,
            instance_frame: 0,
            surfaces: HashMap::new(),
            blank,
            solid: None,
            cut,
            layers: Vec::new(),
            layer_size: (0, 0),
            compose: None,
            blur: None,
        })
    }

    fn upload(&mut self, shared: &mut Device, raster: &Raster) -> Result<(), String> {
        shared.upload_glyphs(raster)?;
        // Another window's frame may have put a larger texture in its place.
        let mut rebind = self.glyphs != shared.glyphs;
        if rebind {
            self.glyphs = shared.glyphs.clone();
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
                &self.glyphs,
                &self.paints,
            );
            if let Some((pipeline, bindings)) = &mut self.compose {
                *bindings = layer_bindings(&self.device, pipeline, &self.viewport, &self.paints);
            }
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
    fn prepare_layers(
        &mut self,
        shared: &mut Device,
        raster: &Raster,
        width: u32,
        height: u32,
    ) -> Result<(), String> {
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
        if self.compose.is_none() {
            let compose = shared.pipeline(Kind::Compose, self.format)?;
            let viewport = layer_bindings(&self.device, &compose, &self.viewport, &self.paints);
            self.compose = Some((compose, viewport));
        }
        if self.layer_size != (width, height) {
            self.layer_size = (width, height);
            self.layers.clear();
            self.blur = None;
        }
        let Some((compose, _)) = &self.compose else {
            return Ok(());
        };
        checked(&self.device, "Layer", || {
            while self.layers.len() < deepest {
                let view = canvas(&self.device, "Layer", [width, height], self.format);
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
        })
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

    /// Whether an attachment takes linear colours, because it encodes what is written.
    fn linear(&self) -> bool {
        use wgpu::TextureFormat::{Bgra8UnormSrgb, Rgba8UnormSrgb};
        matches!(self.format, Bgra8UnormSrgb | Rgba8UnormSrgb)
    }

    /// Paints for a surface of this size from now on.
    fn fit(&self, width: u32, height: u32) -> Result<(), String> {
        if width.max(height) > self.device.limits().max_texture_dimension_2d {
            return Err("Window exceeds GPU texture limits".into());
        }
        let viewport = [
            2.0 / width as f32,
            -2.0 / height as f32,
            u8::from(self.linear()) as f32,
            0.0,
        ];
        self.queue
            .write_buffer(&self.viewport, 0, bytemuck::bytes_of(&viewport));
        Ok(())
    }

    /// What paints `raster` on `view`, once it is submitted.
    fn paint(
        &mut self,
        shared: &mut Device,
        raster: &Raster,
        view: &wgpu::TextureView,
        width: u32,
        height: u32,
    ) -> Result<wgpu::CommandBuffer, String> {
        self.upload(shared, raster)?;
        // Only fully opaque batches can skip blending and atlas lookups. Keep
        // the general pipeline for the entire scene whenever coverage matters.
        let solid = raster.solid_only();
        if solid && self.solid.is_none() {
            let pipeline = shared.pipeline(Kind::Solid, self.format)?;
            let bindings = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Opaque viewport"),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.viewport.as_entire_binding(),
                }],
            });
            self.solid = Some((pipeline, bindings));
        }
        self.prepare_layers(shared, raster, width, height)?;
        self.prepare_blur(shared, raster, width, height)?;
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
        let linear = self.linear();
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
                0 => blur.map_or(view, blur::BlurPasses::root),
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
            blur.present(&mut encoder, view);
        }
        if let (Some(cut), Some(radii)) = (&mut self.cut, raster.outline)
            && radii != [0.; 4]
        {
            let (w, h) = (width as f32, height as f32);
            let [a, b, c, d] = radii.map(|radius| radius.min(w.min(h) * 0.5));
            let window = [w, h, 0., 0., a, b, c, d];
            if cut.written != window {
                cut.written = window;
                (self.queue).write_buffer(&cut.window, 0, bytemuck::bytes_of(&window));
            }
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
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
        Ok(encoder.finish())
    }

    /// Paints `raster` once where nobody sees it, and waits until that is done. Many drivers leave a part of their work to
    /// the first frame that needs it.
    #[cfg(not(target_os = "android"))]
    fn rehearse(
        &mut self,
        shared: &mut Device,
        raster: &Raster,
        (width, height): (u32, u32),
    ) -> Result<(), String> {
        if width == 0 || height == 0 {
            return Ok(());
        }
        self.fit(width, height)?;
        let view = checked(&self.device, "Rehearsal", || {
            canvas(&self.device, "Rehearsal", [width, height], self.format)
        })?;
        let commands = self.paint(shared, raster, &view, width, height)?;
        self.queue.submit([commands]);
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|error| error.to_string())?;
        shared.sound()
    }
}

impl Gpu {
    /// Draws a window on the surface made for it. `painter` paints for such surfaces, if there is one already.
    pub(crate) fn new(
        shared: &mut Device,
        window: Win,
        target: Target,
        painter: Option<Painter>,
    ) -> Attempt<Self> {
        let Target {
            surface,
            config,
            straight,
        } = target;
        let painter = match painter {
            Some(painter) => painter,
            None => Painter::new(shared, config.format, straight)?,
        };
        Ok(Self {
            window,
            surface,
            config,
            painter,
            #[cfg(not(target_os = "android"))]
            unseen: 4,
            #[cfg(windows)]
            presented_size: None,
        })
    }

    /// Whether presenting waits for the screen, rather than putting the frame in the place of one that waits.
    #[cfg(not(target_os = "android"))]
    pub(crate) fn waits(&self) -> bool {
        self.config.present_mode != wgpu::PresentMode::Mailbox
    }

    /// Whether it cuts the window's outline out of its frames, and so says how opaque each pixel is.
    #[cfg(not(target_os = "android"))]
    pub(crate) fn cuts(&self) -> bool {
        self.painter.cut.is_some()
    }

    /// True only when the submitted image is a valid base for the next application frame.
    pub(crate) fn draw(
        &mut self,
        shared: &mut Device,
        raster: &Raster,
        width: u32,
        height: u32,
        mut clock: crate::timing::Frame,
    ) -> Result<bool, String> {
        if width == 0 || height == 0 {
            return Ok(false);
        }
        if (width, height) != (self.config.width, self.config.height) {
            self.painter.fit(width, height)?;
            self.config.width = width;
            self.config.height = height;
            self.surface.configure(&self.painter.device, &self.config);
        }
        use wgpu::CurrentSurfaceTexture as Frame;
        let frame = match self.surface.get_current_texture() {
            Frame::Lost | Frame::Outdated => {
                self.surface.configure(&self.painter.device, &self.config);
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
        let view = frame.texture.create_view(&Default::default());
        let commands = (self.painter).paint(shared, raster, &view, width, height)?;
        clock.lap();
        self.painter.queue.submit([commands]);
        shared.sound()?;
        shared.proven = true;
        clock.lap();
        #[cfg(feature = "frame-metrics")]
        if crate::timing::loses_device() {
            self.painter.device.destroy();
            // It says so once it has nothing left to do. A driver that is reset says so at once.
            let _ = self
                .painter
                .device
                .poll(wgpu::PollType::wait_indefinitely());
        }
        #[cfg(not(target_os = "android"))]
        {
            self.window.covers();
            self.window.pre_present_notify();
        }
        self.painter.queue.present(frame);
        // A driver that is gone by now has shown nothing, and the system says nothing of a frame it was not given.
        shared.sound()?;
        #[cfg(not(target_os = "android"))]
        if self.unseen > 0 {
            self.unseen -= 1;
            if self.unseen == 0 {
                self.window.covered();
            }
        }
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
    fn new(device: &wgpu::Device, pipeline: wgpu::RenderPipeline) -> Self {
        let window = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Window outline"),
            size: 32,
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
            written: [0.; 8],
        }
    }
}

/// A texture that is painted on and read.
fn canvas(
    device: &wgpu::Device,
    label: &str,
    [width, height]: [u32; 2],
    format: wgpu::TextureFormat,
) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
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
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
            texture_binding_view_dimension: Some(wgpu::TextureViewDimension::D2),
        })
        .create_view(&Default::default())
}

/// `straight` is a surface whose colour the compositor multiplies by alpha itself: only alpha is scaled then.
fn cut_pipeline(
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
    straight: bool,
) -> wgpu::RenderPipeline {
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
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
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
    })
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presentation_asks_for_what_the_surface_offers() {
        use Presentation::{Latest, Queued};
        use wgpu::PresentMode::{AutoVsync, Fifo, Immediate, Mailbox};
        assert_eq!(Presentation::default(), Latest);
        assert_eq!(mode(Latest, &[Fifo, Mailbox]), Mailbox);
        assert_eq!(mode(Latest, &[Fifo, Immediate]), AutoVsync);
        assert_eq!(mode(Queued, &[Fifo, Mailbox, Immediate]), AutoVsync);
        assert_eq!(mode(Queued, &[]), AutoVsync);
    }
}
