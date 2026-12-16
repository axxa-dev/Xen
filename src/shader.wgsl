@group(0) @binding(0) var<uniform> viewport: vec4f;
@group(0) @binding(1) var atlas: texture_2d<f32>;
// The live surface of the draw range being issued; premultiplied RGBA.
@group(1) @binding(0) var surface: texture_2d<f32>;

struct Fragment {
    @builtin(position) position: vec4f,
    @location(0) @interpolate(flat) rect: vec4f,
    @location(1) @interpolate(flat) color: vec3f,
    @location(2) @interpolate(flat) radius: f32,
    @location(3) @interpolate(flat) mask: vec2u,
    // One for an opaque instance; less lets what is under it show through.
    @location(4) @interpolate(flat) opacity: f32,
};

@vertex
fn vs(
    @builtin(vertex_index) vertex: u32,
    @location(0) bounds: vec4f,
    @location(1) rect: vec4f,
    @location(2) rgb: u32,
    @location(3) radius: f32,
    @location(4) mask: vec2u,
) -> Fragment {
    let corner = vec2<bool>((vertex & 1u) != 0u, (vertex & 2u) != 0u);
    let pixel = select(bounds.xy, bounds.zw, corner);
    var color = vec3f(vec3u(rgb >> 16u, rgb >> 8u, rgb) & vec3u(255u)) / 255.0;
    if viewport.z != 0.0 {
        // An sRGB attachment encodes writes, so it must receive linear RGB.
        color = select(pow((color + vec3f(0.055)) / 1.055, vec3f(2.4)),
                       color / 12.92, color <= vec3f(0.04045));
    }
    let clip = pixel * viewport.xy + vec2f(-1.0, 1.0);
    return Fragment(vec4f(clip, 0.0, 1.0), rect, color, radius, mask, 1.0 - f32(rgb >> 24u) / 255.0);
}

@fragment
fn fs_solid(input: Fragment) -> @location(0) vec4f {
    return vec4f(input.color, 1.0);
}

fn channel(index:u32) -> f32 {
    let width=textureDimensions(atlas).x;
    return textureLoad(atlas, vec2i(vec2u(index % width, index / width)), 0).r;
}
@fragment
fn fs(input: Fragment) -> @location(0) vec4f {
    let p = input.position.xy;
    var alpha = 1.0;
    if (input.mask.y & 0x40000000u) != 0u {
        let size=textureDimensions(surface);
        let uv=(p-input.rect.xy)/(input.rect.zw-input.rect.xy);
        let texel=textureLoad(surface,vec2i(min(vec2u(uv*vec2f(size)),size-vec2u(1u))),0);
        // The pipeline blends straight alpha.
        var rgb=min(texel.rgb/max(texel.a,0.001),vec3f(1.0));
        if viewport.z != 0.0 {rgb=select(pow((rgb+vec3f(0.055))/1.055,vec3f(2.4)),rgb/12.92,rgb<=vec3f(0.04045));}
        return vec4f(rgb,texel.a);
    }
    if (input.mask.y & 0x80000000u) != 0u {
        let size=vec2u(input.mask.y & 0x7fffffffu, u32(input.radius));
        let uv=(p-input.rect.xy)/(input.rect.zw-input.rect.xy);
        let pos=min(vec2u(uv*vec2f(size)),size-vec2u(1u));
        let i=input.mask.x+4u*(pos.y*size.x+pos.x);
        var rgb=vec3f(channel(i),channel(i+1u),channel(i+2u));
        if viewport.z != 0.0 {rgb=select(pow((rgb+vec3f(0.055))/1.055,vec3f(2.4)),rgb/12.92,rgb<=vec3f(0.04045));}
        return vec4f(rgb,channel(i+3u));
    }
    if input.mask.y != 0u {
        let local = vec2u(p - input.rect.xy);
        let index = input.mask.x + local.y * input.mask.y + local.x;
        alpha=channel(index);
    } else if input.radius > 0.0 {
        let r = vec2f(input.radius);
        let delta = max(input.rect.xy + r - p, p - (input.rect.zw - r));
        alpha = clamp(input.radius + 0.5 - length(max(delta, vec2f(0.0))), 0.0, 1.0);
    }
    return vec4f(input.color, alpha * input.opacity);
}
