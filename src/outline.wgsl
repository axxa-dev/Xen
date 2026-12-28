// The window's outline: four corner squares drawn over the finished frame. Each fragment scales what is under it
// by how much of the pixel lies inside the rounded corner, so the frame leaves the pass premultiplied (or with
// straight alpha, by the pipeline's blend) and clear outside the outline. The measure is `outline_cover` in
// raster.rs, so the software presenter cuts the same pixels.

struct Window {
    // Width and height in physical pixels, unused.
    size: vec4f,
    // The corner radii clockwise from the top left.
    radii: vec4f,
};
@group(0) @binding(0) var<uniform> window: Window;

struct Corner {
    @builtin(position) position: vec4f,
    // Centre of the corner's arc in physical pixels.
    @location(0) @interpolate(flat) centre: vec2f,
    // Which way the corner points from that centre: -1 or 1 on each axis.
    @location(1) @interpolate(flat) side: vec2f,
    @location(2) @interpolate(flat) radius: f32,
};

@vertex
fn vs(@builtin(vertex_index) vertex: u32, @builtin(instance_index) corner: u32) -> Corner {
    let size = window.size.xy;
    let right = (corner & 1u) != 0u;
    let bottom = (corner & 2u) != 0u;
    let radius = select(
        select(window.radii.x, window.radii.y, right),
        select(window.radii.w, window.radii.z, right),
        bottom,
    );
    let reach = ceil(radius);
    let side = vec2f(select(-1.0, 1.0, right), select(-1.0, 1.0, bottom));
    let origin = vec2f(select(0.0, size.x - reach, right), select(0.0, size.y - reach, bottom));
    let pixel = origin + vec2f(f32(vertex & 1u), f32((vertex >> 1u) & 1u)) * reach;
    let centre = vec2f(select(radius, size.x - radius, right), select(radius, size.y - radius, bottom));
    let clip = pixel / size * vec2f(2.0, -2.0) + vec2f(-1.0, 1.0);
    return Corner(vec4f(clip, 0.0, 1.0), centre, side, radius);
}

@fragment
fn fs(input: Corner) -> @location(0) vec4f {
    let beyond = max((input.position.xy - input.centre) * input.side, vec2f(0.0));
    let cover = clamp(input.radius + 0.5 - length(beyond), 0.0, 1.0);
    return vec4f(0.0, 0.0, 0.0, cover);
}
