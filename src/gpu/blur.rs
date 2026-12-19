//! Reusable textures and pipelines for frames that read earlier paint.
use super::{Gpu, Instance, Raster};
use crate::raster::Boundary;
use wgpu::{BindGroup, BlendState, CommandEncoder, RenderPipeline, TextureFormat, TextureView};

type BoxPixels = [u32; 4];

pub(super) struct BlurPasses {
    root: TextureView,
    prefix: Option<TextureView>,
    grids: [TextureView; 2],
    size: [u32; 2],
    capacity: [u32; 2],
    copy: RenderPipeline,
    filter: RenderPipeline,
    restore: RenderPipeline,
    // Auto layouts are pipeline-specific. Cache each view with its reader.
    root_copy: BindGroup,
    layers: Vec<BindGroup>,
    root_filter: BindGroup,
    prefix_filter: Option<BindGroup>,
    horizontal: BindGroup,
    vertical: BindGroup,
    output: BindGroup,
}

fn surface(gpu: &Gpu, [width, height]: [u32; 2], format: TextureFormat) -> TextureView {
    gpu.device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("Backdrop"),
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
fn pipeline(
    gpu: &Gpu,
    module: &wgpu::ShaderModule,
    format: TextureFormat,
    blend: Option<BlendState>,
    copy: bool,
) -> RenderPipeline {
    let layouts = [Some(wgpu::VertexBufferLayout {
        array_stride: size_of::<Instance>() as u64,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: &wgpu::vertex_attr_array![0=>Float32x4,1=>Float32x4,2=>Uint32,3=>Float32,4=>Uint32x2],
    })];
    gpu.device
        .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Backdrop"),
            layout: None,
            vertex: wgpu::VertexState {
                module,
                entry_point: Some(if copy { "copy_vertex" } else { "vs" }),
                compilation_options: Default::default(),
                buffers: if copy { &[] } else { &layouts },
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module,
                entry_point: Some(if copy { "copy_pixel" } else { "fs" }),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        })
}
fn bindings(gpu: &Gpu, pipe: &RenderPipeline, view: &TextureView, copy: bool) -> BindGroup {
    let table = gpu.paints.create_view(&Default::default());
    let entries = [
        wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::TextureView(view),
        },
        wgpu::BindGroupEntry {
            binding: 1,
            resource: wgpu::BindingResource::TextureView(&table),
        },
        wgpu::BindGroupEntry {
            binding: 2,
            resource: gpu.viewport.as_entire_binding(),
        },
    ];
    gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Backdrop source"),
        layout: &pipe.get_bind_group_layout(0),
        entries: if copy { &entries[..1] } else { &entries },
    })
}
fn pass<'a>(
    encoder: &'a mut CommandEncoder,
    view: &TextureView,
    [x, y, r, b]: BoxPixels,
    load: bool,
) -> wgpu::RenderPass<'a> {
    let mut p = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: if load {
                    wgpu::LoadOp::Load
                } else {
                    wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
                },
                store: wgpu::StoreOp::Store,
            },
        })],
        ..Default::default()
    });
    p.set_scissor_rect(x, y, r - x, b - y);
    p
}
impl BlurPasses {
    fn new(gpu: &Gpu, size: [u32; 2], capacity: [u32; 2], depth: usize) -> Self {
        let module = gpu
            .device
            .create_shader_module(wgpu::include_wgsl!("../blur.wgsl"));
        let format = gpu.config.format;
        let copy = pipeline(
            gpu,
            &module,
            format,
            Some(BlendState::PREMULTIPLIED_ALPHA_BLENDING),
            true,
        );
        let filter = pipeline(gpu, &module, TextureFormat::Rgba8Unorm, None, false);
        let restore = pipeline(
            gpu,
            &module,
            format,
            Some(BlendState::ALPHA_BLENDING),
            false,
        );
        let root = surface(gpu, size, format);
        let prefix = (depth > 0).then(|| surface(gpu, size, format));
        let grids = std::array::from_fn(|_| surface(gpu, capacity, TextureFormat::Rgba8Unorm));
        Self {
            root_copy: bindings(gpu, &copy, &root, true),
            layers: gpu.layers[..depth]
                .iter()
                .map(|(layer, _)| bindings(gpu, &copy, layer, true))
                .collect(),
            root_filter: bindings(gpu, &filter, &root, false),
            prefix_filter: prefix.as_ref().map(|v| bindings(gpu, &filter, v, false)),
            horizontal: bindings(gpu, &filter, &grids[0], false),
            vertical: bindings(gpu, &filter, &grids[1], false),
            output: bindings(gpu, &restore, &grids[0], false),
            root,
            prefix,
            grids,
            size,
            capacity,
            copy,
            filter,
            restore,
        }
    }
    pub(super) fn root(&self) -> &TextureView {
        &self.root
    }
    pub(super) fn present(&self, encoder: &mut CommandEncoder, view: &TextureView) {
        let [w, h] = self.size;
        let mut p = pass(encoder, view, [0, 0, w, h], false);
        p.set_pipeline(&self.copy);
        p.set_bind_group(0, &self.root_copy, &[]);
        p.draw(0..3, 0..1);
    }
    pub(super) fn draw(
        &self,
        gpu: &Gpu,
        encoder: &mut CommandEncoder,
        raster: &Raster,
        slot: u32,
        depth: usize,
        target: &TextureView,
    ) {
        let [w, h] = self.size;
        let Some(patch) = raster.patch(slot as usize, w, h) else {
            return;
        };
        let input = if depth == 0 {
            &self.root_filter
        } else {
            let mut p = pass(
                encoder,
                self.prefix.as_ref().expect("open groups have a prefix"),
                patch.src,
                false,
            );
            p.set_pipeline(&self.copy);
            for source in std::iter::once(&self.root_copy).chain(&self.layers[..depth]) {
                p.set_bind_group(0, source, &[]);
                p.draw(0..3, 0..1);
            }
            self.prefix_filter.as_ref().expect("prefix reader")
        };
        let [width, height] = patch.grid;
        let grid = [0, 0, width, height];
        for (stage, (view, source)) in [
            (&self.grids[0], input),
            (&self.grids[1], &self.horizontal),
            (&self.grids[0], &self.vertical),
            (target, &self.output),
        ]
        .into_iter()
        .enumerate()
        {
            let last = stage == 3;
            let mut p = pass(encoder, view, if last { patch.dst } else { grid }, last);
            p.set_pipeline(if last { &self.restore } else { &self.filter });
            p.set_bind_group(0, source, &[]);
            p.set_vertex_buffer(0, gpu.instances.slice(..));
            let from = stage as u32 * 3;
            p.draw(from..from + 3, slot..slot + 1);
        }
    }
}
impl Gpu {
    pub(super) fn prepare_blur(
        &mut self,
        raster: &Raster,
        width: u32,
        height: u32,
    ) -> Result<(), String> {
        if raster.stats().backdrop_blurs == 0 {
            return Ok(());
        }
        let size = [width, height];
        let mut capacity = [1, 1];
        let (mut depth, mut deepest) = (0usize, 0);
        for &(slot, boundary) in &raster.layers {
            match boundary {
                Boundary::Start => depth += 1,
                Boundary::End => depth -= 1,
                Boundary::Blur => {
                    if let Some(patch) = raster.patch(slot, width, height) {
                        deepest = deepest.max(depth);
                        for (n, m) in capacity.iter_mut().zip(patch.grid) {
                            *n = (*n).max(m);
                        }
                    }
                }
            }
        }
        if let Some(old) = &self.blur
            && old.size == size
        {
            if old.layers.len() >= deepest
                && capacity[0] <= old.capacity[0]
                && capacity[1] <= old.capacity[1]
            {
                return Ok(());
            }
            deepest = deepest.max(old.layers.len());
            for (n, m) in capacity.iter_mut().zip(old.capacity) {
                *n = (*n).max(m);
            }
        }
        // A continuously changing sigma must not rebuild targets every time
        // its halo grows by one texel. Keep the high-water mark until resize.
        for (extent, limit) in capacity.iter_mut().zip(size) {
            *extent = extent.next_power_of_two().min(limit);
        }
        let scope = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let blur = BlurPasses::new(self, size, capacity, deepest);
        if let Some(error) = pollster::block_on(scope.pop()) {
            return Err(format!("Backdrop: {error}"));
        }
        self.blur = Some(blur);
        Ok(())
    }
}
