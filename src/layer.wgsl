// A finished layer composed over what was painted before it. The layer was drawn on a clear texture the size of
// the window, so it holds premultiplied colour and its own coverage; the instance is the one that ends the layer
// in the scene's order, and carries the layer's bounds and how much of it does not show.

@group(0) @binding(0) var<uniform> viewport: vec4f;
@group(0) @binding(1) var paint_table: texture_2d<u32>;
@group(1) @binding(0) var layer: texture_2d<f32>;

struct Fragment {
    @builtin(position) position: vec4f,
    @location(0) @interpolate(flat) opacity: f32,
    @location(1) @interpolate(flat) mask: u32,
};

@vertex
fn vs(
    @builtin(vertex_index) vertex: u32,
    @location(0) bounds: vec4f,
    @location(2) rgb: u32,
    @location(4) mask: vec2u,
) -> Fragment {
    let corner = vec2<bool>((vertex & 1u) != 0u, (vertex & 2u) != 0u);
    let pixel = select(bounds.xy, bounds.zw, corner);
    let clip = pixel * viewport.xy + vec2f(-1.0, 1.0);
    return Fragment(vec4f(clip, 0.0, 1.0), 1.0 - f32(rgb >> 24u) / 255.0, mask.x);
}

fn record(index: u32) -> vec4u {
    let width = textureDimensions(paint_table).x;
    return textureLoad(paint_table, vec2u(index % width, index / width), 0);
}

fn coverage(id: u32, p: vec2f) -> f32 {
    let rect = bitcast<vec4f>(record(id - 2u));
    let radii = bitcast<vec4f>(record(id - 1u));
    let near_edge = p - rect.xy;
    let far_edge = rect.zw - p;
    let right = near_edge.x > far_edge.x;
    let radius = select(select(radii.x, radii.y, right), select(radii.w, radii.z, right), near_edge.y > far_edge.y);
    let d = vec2f(radius) - min(near_edge, far_edge);
    if min(d.x, d.y) <= 0.0 { return 1.0; }
    return clamp(radius + 0.5 - length(d), 0.0, 1.0);
}

@fragment
fn fs(input: Fragment) -> @location(0) vec4f {
    var opacity = input.opacity;
    if input.mask > 1u {
        var c = coverage(input.mask, input.position.xy);
        if c > 0.0 && c < 1.0 {
            var parent = record(input.mask).x;
            var due = 1.0;
            while parent > 1u {
                due = min(due, coverage(parent, input.position.xy));
                parent = record(parent).x;
            }
            c = select(0.0, min(c, due) / max(due, 1e-20), due > 0.0);
        }
        opacity = floor(c * opacity * 255.0 + 0.5) / 255.0;
    }
    return textureLoad(layer, vec2i(input.position.xy), 0) * opacity;
}
