// All colours are sRGB-encoded, like the surface.

struct Screen {
    size: vec2<f32>,
    density: f32,
    unused: f32,
}

@group(0) @binding(0) var<uniform> screen: Screen;
@group(0) @binding(1) var photo: texture_2d<f32>;
@group(0) @binding(2) var blurred: texture_2d<f32>;
@group(0) @binding(3) var glyphs: texture_2d<f32>;
@group(0) @binding(4) var thumbnails: texture_2d_array<f32>;
@group(0) @binding(5) var pictures: texture_2d_array<f32>;
@group(0) @binding(6) var pages: texture_2d_array<f32>;
@group(0) @binding(7) var mask: texture_2d<f32>;
@group(0) @binding(8) var filtering: sampler;

const FILL = 0u;
const GLASS = 1u;
const GLYPH = 2u;
const PHOTO = 3u;
const RING = 4u;
const LINE = 5u;
const THUMBNAIL = 6u;
const PICTURE = 7u;
const PAGE = 8u;
const MASK = 9u;
const WAVES = 10u;

struct Quad {
    @builtin(position) pixel: vec4<f32>,
    @location(0) @interpolate(flat) rect: vec4<f32>,
    @location(1) @interpolate(flat) color: vec4<f32>,
    @location(2) @interpolate(flat) clip: vec4<f32>,
    @location(3) @interpolate(flat) data: vec4<f32>,
    // Of the corners, of the clip's corners, and the width of a stroke.
    @location(4) @interpolate(flat) sizes: vec3<f32>,
    @location(5) @interpolate(flat) kind: u32,
}

@vertex
fn quad(
    @builtin(vertex_index) vertex: u32,
    @location(0) rect: vec4<f32>,
    @location(1) color: vec4<f32>,
    @location(2) clip: vec4<f32>,
    @location(3) data: vec4<f32>,
    @location(4) sizes: vec3<f32>,
    @location(5) kind: u32,
) -> Quad {
    let corner = vec2(f32(vertex & 1u), f32(vertex >> 1u));
    let low = max(rect.xy, clip.xy);
    let high = max(low, min(rect.xy + rect.zw, clip.xy + clip.zw));
    let place = mix(low, high, corner) / screen.size * vec2(2.0, -2.0) + vec2(-1.0, 1.0);
    return Quad(vec4(place, 0.0, 1.0), rect, color, clip, data, sizes, kind);
}

// Distance to the edge of a rounded box in x, negative inside, and the outward normal.
fn edge(point: vec2<f32>, half_size: vec2<f32>, radius: f32) -> vec3<f32> {
    let q = abs(point) - half_size + radius;
    let outside = max(q, vec2(0.0));
    let distance = length(outside) + min(max(q.x, q.y), 0.0) - radius;
    let flat_side = select(vec2(0.0, 1.0), vec2(1.0, 0.0), q.x > q.y);
    let normal = select(flat_side, normalize(outside + 1e-6), min(q.x, q.y) > 0.0);
    return vec3(distance, normal * select(vec2(-1.0), vec2(1.0), point >= vec2(0.0)));
}

fn glass(pixel: vec2<f32>, side: vec3<f32>, tint: vec4<f32>, small: bool) -> vec3<f32> {
    // The rim is a quarter circle, which bends light more the closer it is to the edge.
    let rim = clamp(1.0 + side.x / (select(16.0, 8.0, small) * screen.density), 0.0, 1.0);
    let bend = 1.0 - sqrt(1.0 - rim * rim);
    let seen = pixel - side.yz * select(28.0, 16.0, small) * screen.density * bend;
    var color = textureSampleLevel(blurred, filtering, seen / screen.size, 0.0).rgb;
    let grey = dot(color, vec3(0.2126, 0.7152, 0.0722));
    color = clamp(mix(vec3(grey), color, 1.5), vec3(0.0), vec3(1.0));
    color = mix(color, tint.rgb, tint.a);
    let line = clamp(1.0 + side.x / (1.2 * screen.density), 0.0, 1.0);
    let facing = abs(dot(side.yz, vec2(0.7071)));
    return color + line * (0.08 + 0.35 * facing * facing);
}

@fragment
fn shade(quad: Quad) -> @location(0) vec4<f32> {
    let pixel = quad.pixel.xy;
    if quad.kind == PHOTO {
        return vec4(textureLoad(photo, vec2<i32>(pixel), 0).rgb, 1.0);
    }
    let clip_half = quad.clip.zw * 0.5;
    let clip_edge = edge(pixel - quad.clip.xy - clip_half, clip_half, quad.sizes.y);
    var color = quad.color;
    if quad.sizes.y > 0.0 {
        color.a *= clamp(0.5 - clip_edge.x, 0.0, 1.0);
    }
    if quad.kind == GLYPH {
        let texel = vec2<i32>(pixel - quad.rect.xy + quad.data.xy);
        color.a *= textureLoad(glyphs, texel, 0).r;
        return vec4(color.rgb * color.a, color.a);
    }
    if quad.kind == LINE {
        let along = quad.data.zw - quad.data.xy;
        let from_start = pixel - quad.data.xy;
        let share = clamp(dot(from_start, along) / max(dot(along, along), 1e-6), 0.0, 1.0);
        let gap = length(from_start - share * along) - quad.sizes.z * 0.5;
        color.a *= clamp(0.5 - gap, 0.0, 1.0);
        return vec4(color.rgb * color.a, color.a);
    }
    let half_size = quad.rect.zw * 0.5;
    let side = edge(pixel - quad.rect.xy - half_size, half_size, quad.sizes.x);
    let inside = clamp(0.5 - side.x, 0.0, 1.0);
    if quad.kind == GLASS {
        return vec4(glass(pixel, side, quad.color, quad.rect.w < 50.0 * screen.density), 1.0) * inside;
    }
    if quad.kind == THUMBNAIL {
        let uv = (pixel - quad.rect.xy) / quad.rect.zw * quad.data.xy;
        color = vec4(textureSampleLevel(thumbnails, filtering, uv, i32(quad.data.z), 0.0).rgb, color.a);
    }
    if quad.kind == PICTURE {
        let uv = (pixel - quad.rect.xy) / quad.rect.zw;
        color = vec4(textureSampleLevel(pictures, filtering, uv, i32(quad.data.z), 0.0).rgb, color.a);
    }
    if quad.kind == PAGE {
        let uv = (pixel - quad.rect.xy) / quad.rect.zw * quad.data.xy;
        color = vec4(textureSampleLevel(pages, filtering, uv, i32(quad.data.z), 0.0).rgb, color.a);
    }
    if quad.kind == MASK || quad.kind == WAVES && quad.data.y > 0.0 {
        let uv = (pixel - quad.rect.xy) / quad.rect.zw;
        color.a *= textureSampleLevel(mask, filtering, uv, 0.0).r;
    }
    if quad.kind == WAVES {
        let p = pixel / (116.0 * screen.density);
        let wave = p.y + 0.25 * p.x + 0.19 * sin(2.4 * p.x);
        let crest = 0.5 + 0.5 * cos(6.283185 * (wave - quad.data.x));
        color.a *= crest * crest * crest;
    }
    if quad.kind == RING {
        color.a *= clamp(side.x + quad.sizes.z + 0.5, 0.0, 1.0);
    }
    color.a *= inside;
    return vec4(color.rgb * color.a, color.a);
}
