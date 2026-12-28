@group(0) @binding(0) var<uniform> viewport: vec4f;
@group(0) @binding(1) var atlas: texture_2d<f32>;
@group(0) @binding(2) var paint_table: texture_2d<u32>;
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
// Same 16-byte records and mask flags as raster/paint.rs. Using textureLoad
// instead of a storage buffer keeps this path available on downlevel GLES.
fn paint_record(index: u32) -> vec4u {
    let width = textureDimensions(paint_table).x;
    return textureLoad(paint_table, vec2i(vec2u(index % width, index / width)), 0);
}

fn box_distance(p: vec2f, box_rect: vec4f, radii: vec4f) -> f32 {
    let local = p - box_rect.xy;
    let far = box_rect.zw - p;
    let right = local.x > far.x;
    let radius = select(select(radii.x, radii.y, right), select(radii.w, radii.z, right), local.y > far.y);
    let d = max(-local, -far) + vec2f(radius);
    return length(max(d, vec2f(0.0))) + min(max(d.x, d.y), 0.0) - radius;
}

fn shadow_alpha(input: Fragment) -> f32 {
    let p = input.position.xy;
    let at = input.mask.x;
    let radii = bitcast<vec4f>(paint_record(at));
    let body = clamp(0.5 - box_distance(p, input.rect, radii), 0.0, 1.0);
    let inset = (input.mask.y & 1u) != 0u;
    if (inset && body == 0.0) || (!inset && body == 1.0) { return 0.0; }
    let box_rect = bitcast<vec4f>(paint_record(at + 1u));
    var soft = 0.0;
    if all(box_rect.zw > box_rect.xy) {
        let d = box_distance(p, box_rect, bitcast<vec4f>(paint_record(at + 2u)));
        soft = clamp(0.5 - d, 0.0, 1.0);
        if input.radius > 0.5 {
            let t = clamp(0.5 - d / (2.0 * input.radius), 0.0, 1.0);
            soft = t * t * (3.0 - 2.0 * t);
        }
    }
    let alpha = max(select(soft - body, body - soft, inset), 0.0);
    return floor(alpha * input.opacity * 255.0 + 0.5) / 255.0;
}

fn bayer_bits(v: u32) -> u32 {
    return ((v & 1u) << 4u) | ((v & 2u) << 1u) | ((v & 4u) >> 2u);
}
fn ramp_rgb(rgb: u32) -> vec3f {
    return vec3f(vec3u(rgb >> 16u, rgb >> 8u, rgb) & vec3u(255u));
}
fn gradient(input: Fragment) -> vec4f {
    let at = input.mask.x;
    let local = input.position.xy - input.rect.xy;
    let projection = bitcast<vec4f>(paint_record(at + 1u));
    let delta = local - projection.xy;
    var t = dot(delta, projection.zw);
    if (input.mask.y & 0x04000000u) != 0u { t = length(delta) * projection.z; }
    let count = input.mask.y & 0x03ffffffu;
    let first = at + 2u;
    var low = 0u;
    var high = count;
    // Upper bound: at a hard edge select the last coincident stop.
    while low < high {
        let mid = low + (high - low) / 2u;
        if bitcast<f32>(paint_record(first + mid).x) <= t { low = mid + 1u; }
        else { high = mid; }
    }
    let a = paint_record(first + max(low, 1u) - 1u);
    let b = paint_record(first + min(low, count - 1u));
    let start = bitcast<f32>(a.x);
    let end = bitcast<f32>(b.x);
    var rgb = ramp_rgb(a.y);
    var alpha = bitcast<f32>(a.z);
    if end > start {
        let f = (t - start) / (end - start);
        var weight = f;
        if a.z != b.z {
            let right = f * bitcast<f32>(b.z);
            alpha = (1.0 - f) * alpha + right;
            if alpha > 0.0 { weight = right / alpha; }
        }
        rgb += (ramp_rgb(b.y) - rgb) * weight;
    }
    let q = vec2u(local);
    let noise = (f32(2u * bayer_bits(q.x ^ q.y) + bayer_bits(q.y)) + 0.5) / 64.0;
    rgb = floor(rgb + vec3f(noise)) / 255.0;
    if viewport.z != 0.0 {
        rgb = select(pow((rgb + vec3f(0.055)) / 1.055, vec3f(2.4)), rgb / 12.92, rgb <= vec3f(0.04045));
    }
    let coverage = clamp(0.5 - box_distance(input.position.xy, input.rect, bitcast<vec4f>(paint_record(at))), 0.0, 1.0);
    return vec4f(rgb, floor(alpha * coverage * input.opacity * 255.0 + noise) / 255.0);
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
    // The top bit. The Android emulator's compiler reads a number that is larger than an i32 as the largest one.
    if (input.mask.y >> 31u) != 0u {
        let size=vec2u(input.mask.y & 0x7fffffffu, u32(input.radius));
        let uv=(p-input.rect.xy)/(input.rect.zw-input.rect.xy);
        let pos=min(vec2u(uv*vec2f(size)),size-vec2u(1u));
        let i=input.mask.x+4u*(pos.y*size.x+pos.x);
        var rgb=vec3f(channel(i),channel(i+1u),channel(i+2u));
        if viewport.z != 0.0 {rgb=select(pow((rgb+vec3f(0.055))/1.055,vec3f(2.4)),rgb/12.92,rgb<=vec3f(0.04045));}
        return vec4f(rgb,channel(i+3u));
    }
    if (input.mask.y & 0x10000000u) != 0u { return gradient(input); }
    if (input.mask.y & 0x08000000u) != 0u { return vec4f(input.color, shadow_alpha(input)); }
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
