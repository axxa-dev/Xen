// A backdrop read: resolve the prefix, reduce, convolve in X and Y, restore.
// The two grids use unorm code values even for an sRGB window attachment.
@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var paint_table: texture_2d<u32>;
@group(0) @binding(2) var<uniform> viewport: vec4f;

fn triangle(vertex: u32) -> vec4f {
    let p = vec2u((vertex << 1u) & 2u, vertex & 2u);
    return vec4f(vec2f(p) * 2.0 - vec2f(1.0), 0.0, 1.0);
}

@vertex
fn copy_vertex(@builtin(vertex_index) v: u32) -> @builtin(position) vec4f {
    return triangle(v);
}

@fragment
fn copy_pixel(@builtin(position) p: vec4f) -> @location(0) vec4f {
    return textureLoad(source, vec2i(p.xy), 0);
}

struct Fragment {
    @builtin(position) p: vec4f,
    @location(0) @interpolate(flat) stage: u32,
    @location(1) @interpolate(flat) footprint: vec4u,
    @location(2) @interpolate(flat) offset: u32,
};

@vertex
fn vs(@builtin(vertex_index) v: u32, @location(1) rect: vec4f, @location(4) mask: vec2u) -> Fragment {
    return Fragment(triangle(v % 3u), v / 3u, vec4u(rect), mask.x);
}

fn record(index: u32) -> vec4u {
    let w = textureDimensions(paint_table).x;
    return textureLoad(paint_table, vec2u(index % w, index / w), 0);
}

fn code(p: vec2u, encode: bool) -> vec3u {
    var rgb = textureLoad(source, vec2i(p), 0).rgb;
    if encode {
        rgb = select(1.055 * pow(rgb, vec3f(1.0 / 2.4)) - vec3f(0.055), 12.92 * rgb, rgb <= vec3f(0.0031308));
    }
    return vec3u(floor(rgb * 255.0 + vec3f(0.5)));
}

fn rounded(sum: vec3u, unit: u32) -> vec3u {
    return (sum + vec3u(unit / 2u)) / vec3u(unit);
}

@fragment
fn fs(input: Fragment) -> @location(0) vec4f {
    let p = vec2u(input.p.xy);
    let params = record(input.offset);
    let d = params.x;
    let radius = params.y;
    let origin = input.footprint.xy;
    let window = vec2u(round(vec2f(2.0, -2.0) / viewport.xy));
    let size = (min(input.footprint.zw, window) - origin + vec2u(d - 1u)) / vec2u(d);
    let last = size - vec2u(1u);
    var sum = vec3u(0u);
    var alpha = 1.0;
    if input.stage == 0u {
        for (var y = 0u; y < d; y++) {
            for (var x = 0u; x < d; x++) {
                let q = origin + p * d + vec2u(x,y);
                sum += code(min(q, window - vec2u(1u)), viewport.z != 0.0);
            }
        }
        sum = rounded(sum, d*d);
    } else if input.stage < 3u {
        let axis = select(vec2u(0u,1u), vec2u(1u,0u), input.stage == 1u);
        for (var i = 0u; i <= radius; i++) {
            let offset = axis * (radius - i);
            let weight = record(input.offset + 1u + i / 4u)[i % 4u];
            sum += code(p - min(p, offset), false) * weight;
            if i != radius { sum += code(min(last, p + offset), false) * weight; }
        }
        sum = rounded(sum, 16777216u);
    } else {
        let unit = 2u*d;
        let pos = max((p - origin) * 2u + vec2u(1u), vec2u(d)) - vec2u(d);
        let lo = pos / vec2u(unit);
        if d == 1u {
            sum = code(lo, false);
        } else {
            let hi = min(last,lo + vec2u(1u));
            let f = pos % vec2u(unit);
            let g = vec2u(unit) - f;
            sum = code(lo,false) * g.x * g.y + code(vec2u(hi.x,lo.y),false) * f.x * g.y
                + code(vec2u(lo.x,hi.y),false) * g.x * f.y + code(hi,false) * f.x * f.y;
            sum = rounded(sum, unit*unit);
        }
        alpha = f32(params.z) / 255.0;
    }
    var rgb = vec3f(sum) / 255.0;
    if input.stage == 3u && viewport.z != 0.0 {
        rgb = select(pow((rgb + vec3f(0.055))/1.055,vec3f(2.4)),rgb/12.92,rgb <= vec3f(0.04045));
    }
    return vec4f(rgb, alpha);
}
