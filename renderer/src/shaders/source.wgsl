struct Warp {
    rows: array<vec4<f32>, 3>,
}

struct Composite {
    destination: vec4<f32>,
    area: vec4<u32>,
    grid: vec4<f32>,
    noise: vec4<f32>,
    options: vec4<u32>,
    tone: vec4<f32>,
    amplitudes: array<vec4<f32>, 4>,
    mixes: array<vec4<f32>, 3>,
    normalization: vec4<f32>,
    bands: array<vec4<i32>, 3>,
}

@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var output: texture_storage_2d<rgba8unorm, write>;
@group(0) @binding(2) var linear: sampler;
@group(0) @binding(3) var<uniform> transform: Warp;
@group(0) @binding(4) var<uniform> composite_settings: Composite;
@group(0) @binding(5) var fill: texture_2d<f32>;
@group(0) @binding(6) var detail: texture_2d<f32>;
@group(0) @binding(7) var lattice: texture_2d_array<f32>;
@group(0) @binding(8) var smoothed: texture_storage_2d_array<rgba32float, write>;
@group(0) @binding(9) var clean: texture_2d<f32>;
@group(0) @binding(10) var<uniform> residual_origin: vec4<u32>;

@compute @workgroup_size(8, 8)
fn warp(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= textureDimensions(output)) {
        return;
    }
    let point = vec3(vec2<f32>(id.xy) + 0.5, 1.0);
    let mapped = vec3(dot(transform.rows[0].xyz, point),
                      dot(transform.rows[1].xyz, point),
                      dot(transform.rows[2].xyz, point));
    let size = vec2<f32>(textureDimensions(source));
    var rgb = vec3(0.0);
    if abs(mapped.z) >= 1e-6 {
        let position = mapped.xy / mapped.z;
        if transform.rows[0].w != 0.0 || (all(position >= vec2(0.0)) && all(position < size)) {
            rgb = textureSampleLevel(source, linear, position / size, 0.0).rgb;
        }
    }
    textureStore(output, id.xy, vec4(rgb, 1.0));
}

// Grain and the original white-noise patches use the same coordinate hash.
fn gaussian(point: vec2<i32>, seed: u32, salt: u32) -> f32 {
    var h = bitcast<u32>(point.x) * 0x27d4eb2du ^ bitcast<u32>(point.y) * 0x165667b1u
            ^ seed ^ (salt * 0x9e3779b9u);
    h = (h ^ (h >> 15u)) * 0x2c1b3c6du;
    h = (h ^ (h >> 12u)) * 0x297a2d39u;
    h = h ^ (h >> 15u);
    let sum = (h & 255u) + ((h >> 8u) & 255u) + ((h >> 16u) & 255u) + (h >> 24u);
    return (f32(sum) / 255.0 - 2.0) * 1.7320508;
}

fn legacy_noise(rgb: vec3<f32>, point: vec2<f32>) -> vec3<f32> {
    let tone = dot(rgb, vec3(0.299, 0.587, 0.114));
    let t = clamp((tone - 42.5) / 85.0, 0.0, 2.0);
    let luma = select(mix(composite_settings.noise.x, composite_settings.noise.y, t),
        mix(composite_settings.noise.y, composite_settings.noise.z, t - 1.0), t > 1.0);
    let pixel = vec2<i32>(floor(point));
    let seed = composite_settings.options.x;
    let color = vec3(gaussian(pixel, seed, 1u), gaussian(pixel, seed, 2u), gaussian(pixel, seed, 3u));
    let strength = min(1.0, inverseSqrt(composite_settings.grid.z * composite_settings.grid.w));
    return (vec3(luma * gaussian(pixel, seed, 0u)) + composite_settings.noise.w * color) * strength;
}

const WEIGHTS = array(0.00044074337, 0.021910315, 0.22831072, 0.49867645,
    0.22831072, 0.021910315, 0.00044074337);

fn grain_hash(point: vec2<i32>, band: u32) -> vec3<f32> {
    let seed = composite_settings.options.x;
    return vec3(gaussian(point, seed, band),
                gaussian(point, seed, band + 8u),
                gaussian(point, seed, band + 16u));
}

@compute @workgroup_size(8, 8)
fn lattice_horizontal(@builtin(global_invocation_id) id: vec3<u32>) {
    let band = composite_settings.bands[id.z];
    if any(vec2<i32>(id.xy) >= band.zw) {
        return;
    }
    var total = vec3(0.0);
    for (var i = 0; i < 7; i++) {
        let x = clamp(i32(id.x) + i - 3, 0, band.z - 1);
        total += WEIGHTS[i] * grain_hash(band.xy + vec2(x, i32(id.y)), id.z + 1u);
    }
    textureStore(smoothed, id.xy, id.z, vec4(total, 0.0));
}

@compute @workgroup_size(8, 8)
fn lattice_vertical(@builtin(global_invocation_id) id: vec3<u32>) {
    let band = composite_settings.bands[id.z];
    if any(vec2<i32>(id.xy) >= band.zw) {
        return;
    }
    var total = vec3(0.0);
    for (var i = 0; i < 7; i++) {
        let y = clamp(i32(id.y) + i - 3, 0, band.w - 1);
        total += WEIGHTS[i] * textureLoad(lattice, vec2(i32(id.x), y), id.z, 0).rgb;
    }
    textureStore(smoothed, id.xy, id.z, vec4(total, 0.0));
}

fn lattice_sample(point: vec2<f32>, layer: u32) -> vec3<f32> {
    let bounds = composite_settings.bands[layer];
    let p = clamp(point - vec2<f32>(bounds.xy) - 0.5, vec2(0.0), vec2<f32>(bounds.zw - 1));
    let lower = vec2<i32>(floor(p));
    let upper = min(lower + 1, bounds.zw - 1);
    let f = fract(p);
    let tl = textureLoad(lattice, lower, layer, 0).rgb;
    let tr = textureLoad(lattice, vec2(upper.x, lower.y), layer, 0).rgb;
    let bl = textureLoad(lattice, vec2(lower.x, upper.y), layer, 0).rgb;
    let br = textureLoad(lattice, upper, layer, 0).rgb;
    return mix(mix(tl, tr, f.x), mix(bl, br, f.x), f.y);
}

fn patch_grain(tone: vec3<f32>, point: vec2<f32>) -> vec3<f32> {
    var noise = vec3(0.0);
    for (var band = 0u; band < 4u; band++) {
        let amplitude = composite_settings.amplitudes[band].rgb;
        if all(amplitude < vec3(0.05)) {
            continue;
        }
        let spacing = f32(1u << band) * composite_settings.tone.x;
        let p = point / spacing;
        let per_pixel = spacing / composite_settings.grid.z;
        var n: vec3<f32>;
        if band == 0u || per_pixel < 1.0 || composite_settings.bands[band - 1u].z == 0 {
            n = grain_hash(vec2<i32>(floor(p)), band) * min(1.0, per_pixel);
        } else {
            n = lattice_sample(p, band - 1u) * composite_settings.normalization[band];
        }
        let channels = vec3(dot(composite_settings.mixes[0].rgb, n),
            dot(composite_settings.mixes[1].rgb, n), dot(composite_settings.mixes[2].rgb, n));
        noise += amplitude * channels;
    }
    let brightness = dot(tone, vec3(0.299, 0.587, 0.114));
    return noise * clamp(exp(composite_settings.tone.z * (brightness - composite_settings.tone.y)), 0.5, 2.0);
}

@compute @workgroup_size(8, 8)
fn composite(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= composite_settings.area.zw) {
        return;
    }
    let coord = id.xy + composite_settings.area.xy;
    let base = textureLoad(source, coord, 0);
    let point = vec2<f32>(coord) + 0.5;
    let uv = (point - composite_settings.destination.xy) / (composite_settings.destination.zw - composite_settings.destination.xy);
    if any(uv < vec2(0.0)) || any(uv >= vec2(1.0)) {
        textureStore(output, id.xy, base);
        return;
    }
    var layer = textureSampleLevel(fill, linear, uv, 0.0);
    let has_grain = composite_settings.tone.x > 0.0;
    let has_noise = any(composite_settings.noise > vec4(0.0));
    if (composite_settings.options.y != 0u || has_noise || has_grain) && layer.a >= (0.5 / 255.0) {
        // Bitmap layers are premultiplied. Work on byte RGB before restoring premultiplication.
        layer = round(layer * 255.0) / 255.0;
        let tone = round(layer.rgb / layer.a * 255.0);
        var color = tone;
        let source_point = composite_settings.grid.xy + point * composite_settings.grid.zw;
        if composite_settings.options.y != 0u {
            let d = round(textureSampleLevel(detail, linear, uv, 0.0).rgb * 255.0);
            color = clamp(color + d - 128.0, vec3(0.0), vec3(255.0));
        }
        if has_grain {
            color += patch_grain(tone, source_point);
        } else if has_noise {
            color += legacy_noise(color, source_point);
        }
        layer = vec4(round(clamp(color, vec3(0.0), vec3(255.0))) * layer.a / 255.0, layer.a);
    }
    textureStore(output, id.xy, layer + base * (1.0 - layer.a));
}

@compute @workgroup_size(8, 8)
fn grain_residual(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= textureDimensions(output)) {
        return;
    }
    let p = id.xy + residual_origin.xy;
    let residual = textureLoad(source, p, 0).rgb - textureLoad(clean, p, 0).rgb;
    textureStore(output, id.xy, vec4(clamp(residual + 128.0 / 255.0, vec3(0.0), vec3(1.0)), 1.0));
}
