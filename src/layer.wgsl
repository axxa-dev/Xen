// A finished layer composed over what was painted before it. The layer was drawn on a clear texture the size of
// the window, so it holds premultiplied colour and its own coverage; the instance is the one that ends the layer
// in the scene's order, and carries the layer's bounds and how much of it does not show.

@group(0) @binding(0) var<uniform> viewport: vec4f;
@group(1) @binding(0) var layer: texture_2d<f32>;

struct Fragment {
    @builtin(position) position: vec4f,
    @location(0) @interpolate(flat) opacity: f32,
};

@vertex
fn vs(
    @builtin(vertex_index) vertex: u32,
    @location(0) bounds: vec4f,
    @location(2) rgb: u32,
) -> Fragment {
    let corner = vec2<bool>((vertex & 1u) != 0u, (vertex & 2u) != 0u);
    let pixel = select(bounds.xy, bounds.zw, corner);
    let clip = pixel * viewport.xy + vec2f(-1.0, 1.0);
    return Fragment(vec4f(clip, 0.0, 1.0), 1.0 - f32(rgb >> 24u) / 255.0);
}

@fragment
fn fs(input: Fragment) -> @location(0) vec4f {
    return textureLoad(layer, vec2i(input.position.xy), 0) * input.opacity;
}
