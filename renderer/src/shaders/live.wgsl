// Re-develops the grain of the last exact render for a new exposure of the same photo.
//
// The exact render counts dye clouds at every site, which is too slow to follow a finger. While a
// slider moves, this pass keeps the clouds where they are: it shifts the mean density by the
// change in each pixel's tone, and scales the grain around it like the count noise it is, with
// the square root of density. For unchanged settings it reproduces the exact render.
//
// Settings that change the clouds themselves use a draft plate instead, formed at half size for
// the current settings. Only its grain is used, so the photo keeps its full resolution.
struct Live {
    density_range: f32,
    knee: f32,
    exposure_span: f32,
    grain_colour: f32,
    grain_strength: f32,
    grain_tone: f32,
    // Square root of the change in dye per cloud, or for a draft the contrast its larger pixels lose.
    dye_contrast: f32,
    saturation: f32,
    saturation_before: f32,
    // Flags: the exact render of these settings goes through the grain balance; the cached plate
    // is stored in 16-bit counts; the cache holds a grain-free plate.
    balanced: u32,
    counts: u32,
    has_mean: u32,
    draft: u32,
    // Density of the negative's random fog, which the scan subtracts.
    fog: f32,
    // Rows of the grain tables per square root of density.
    row_scale: f32,
    // Whether the scan is printed, and how much of its colour that keeps.
    prints: u32,
    print_saturation: f32,
    unused_a: u32,
    unused_b: u32,
    unused_c: u32,
}

@group(0) @binding(0) var exposed: texture_2d<f32>;
@group(0) @binding(1) var exposed_before: texture_2d<f32>;
@group(0) @binding(2) var formed: texture_2d<f32>;
@group(0) @binding(3) var mean: texture_2d<f32>;
@group(0) @binding(4) var<uniform> info: Live;
// Density by tone: the new settings, then the settings of the cached plate.
@group(0) @binding(5) var<storage, read> densities: array<vec4<f32>, 512>;
@group(0) @binding(6) var rgb: texture_storage_2d<rgba8unorm, write>;
@group(0) @binding(7) var<storage, read> print_curves: array<vec4<f32>, 256>;

// Matches print_tone in optics.wgsl.
fn print_tone(scan: vec3<f32>) -> vec3<f32> {
    if info.prints == 0u { return scan; }
    let luma = dot(scan, vec3(0.2126, 0.7152, 0.0722));
    let node = 255.0 * clamp(mix(vec3(luma), scan, info.print_saturation), vec3(0.0), vec3(1.0));
    let low = vec3<u32>(min(node, vec3(254.0)));
    let from_low = node - vec3<f32>(low);
    return mix(vec3(print_curves[low.r].r, print_curves[low.g].g, print_curves[low.b].b),
        vec3(print_curves[low.r + 1u].r, print_curves[low.g + 1u].g, print_curves[low.b + 1u].b), from_low);
}

const LOG_TWO_OF_TEN = 3.3219280949;

// Matches sample_sites in negative.wgsl.
fn density(pixel: vec3<f32>, saturation: f32, table: u32) -> vec3<f32> {
    let counts = round(255.0 * pixel);
    let luminance = floor((54.0 * counts.r + 183.0 * counts.g + 19.0 * counts.b + 128.0) / 256.0);
    let tone = vec3<u32>(round(clamp(fma(counts - luminance, vec3(saturation), vec3(luminance)),
        vec3(0.0), vec3(255.0))));
    return vec3(densities[table + tone.r].r, densities[table + tone.g].g, densities[table + tone.b].b);
}

@compute @workgroup_size(8, 8)
fn redevelop(@builtin(global_invocation_id) at: vec3<u32>) {
    if any(at.xy >= textureDimensions(exposed)) { return; }
    let point = vec2<i32>(at.xy);
    let after = density(textureLoad(exposed, point, 0).rgb, info.saturation, 0u);
    let before = density(textureLoad(exposed_before, point, 0).rgb, info.saturation_before, 256u);
    let contrast = clamp(info.dye_contrast * sqrt(after / max(before, vec3(1e-4))),
        vec3(0.0), vec3(3.0));
    scan(point, before, after, contrast, vec3(0.0));
}

// The light through the re-developed negative, in 16-bit counts.
fn transmitted(point: vec2<i32>, before: vec3<f32>, after: vec3<f32>, contrast: vec3<f32>) -> vec3<f32> {
    // Work in the 16-bit counts of the exact render.
    let unit = select(65535.0, 1.0, info.counts != 0u);
    let site = point / select(1, 2, info.draft != 0u);
    let plate = max(textureLoad(formed, site, 0).rgb * unit, vec3(1.0));
    var base = max(65535.0 * exp2(-LOG_TWO_OF_TEN * (before + info.fog)), vec3(1.0));
    let sharp_base = base;
    if info.has_mean != 0u { base = max(textureLoad(mean, site, 0).rgb, vec3(1.0)); }
    let shift = log2(plate / base) * contrast;
    if info.draft != 0u { base = sharp_base; }
    base *= exp2(LOG_TWO_OF_TEN * (before - after));

    if info.balanced != 0u {
        // Matches balance in optics.wgsl.
        let neutral = dot(shift, vec3(0.2126, 0.7152, 0.0722));
        let mixed = base * exp2(mix(vec3(neutral), shift, info.grain_colour));
        let depth = clamp(-log2(max(base, vec3(1.0)) / 65535.0) / (LOG_TWO_OF_TEN * info.density_range)
                - info.fog / info.density_range,
            vec3(0.0), vec3(1.0));
        let weight = info.grain_strength * exp2(info.grain_tone * (2.0 * depth - 1.0));
        return max(round(clamp(base + (mixed - base) * weight, vec3(0.0), vec3(65535.0))), vec3(1.0));
    }
    return clamp(base * exp2(shift), vec3(1e-3), vec3(65535.0));
}

fn scan(point: vec2<i32>, before: vec3<f32>, after: vec3<f32>, contrast: vec3<f32>, offset: vec3<f32>) {
    let light = transmitted(point, before, after, contrast);
    // Matches read_scan in optics.wgsl.
    let fraction = clamp(-log2(light / 65535.0) / (LOG_TWO_OF_TEN * info.density_range) - (info.fog + offset) / info.density_range,
        vec3(0.0), vec3(1.0));
    let curve = exp(fraction * info.exposure_span);
    let linear = info.knee * 0.5 * (curve - 1.0 / curve);
    let srgb = select(fma(vec3(1.055), pow(linear, vec3(1.0 / 2.4)), vec3(-0.055)),
        linear * 12.92, linear <= vec3(0.0031308));
    textureStore(rgb, point, vec4(print_tone(srgb), 1.0));
}

// The current film model exposes the photo to density beforehand, and lists its grain by density:
// the RMS for the new settings, their black offsets, then the RMS for the cached plate.
@group(0) @binding(5) var<storage, read> grain: array<vec4<f32>, 768>;

fn grain_at(density: vec3<f32>, table: u32) -> vec3<f32> {
    let row = table + vec3<u32>(min(sqrt(density) * info.row_scale + 0.5, vec3(255.0)));
    return vec3(grain[row.r].r, grain[row.g].g, grain[row.b].b);
}

@compute @workgroup_size(8, 8)
fn redevelop_density(@builtin(global_invocation_id) at: vec3<u32>) {
    if any(at.xy >= textureDimensions(exposed)) { return; }
    let point = vec2<i32>(at.xy);
    let after = textureLoad(exposed, point, 0).rgb;
    let before = textureLoad(exposed_before, point, 0).rgb;
    let contrast = clamp(info.dye_contrast * grain_at(after, 0u) / max(grain_at(before, 512u), vec3(1e-6)),
        vec3(0.0), vec3(8.0));
    scan(point, before, after, contrast, grain_at(after, 256u));
}

@group(0) @binding(8) var net_density: texture_storage_2d<rgba16float, write>;

// The same, but leaves the negative for a print. Matches read_density in optics.wgsl.
@compute @workgroup_size(8, 8)
fn redevelop_negative(@builtin(global_invocation_id) at: vec3<u32>) {
    if any(at.xy >= textureDimensions(exposed)) { return; }
    let point = vec2<i32>(at.xy);
    let after = textureLoad(exposed, point, 0).rgb;
    let before = textureLoad(exposed_before, point, 0).rgb;
    let contrast = clamp(info.dye_contrast * grain_at(after, 0u) / max(grain_at(before, 512u), vec3(1e-6)),
        vec3(0.0), vec3(8.0));
    let light = transmitted(point, before, after, contrast);
    let above = -log2(light / 65535.0) / LOG_TWO_OF_TEN - info.fog - grain_at(after, 256u);
    textureStore(net_density, point, vec4(above, 1.0));
}

@group(0) @binding(0) var full: texture_2d<f32>;
@group(0) @binding(1) var half_size: texture_storage_2d<rgba8unorm, write>;

@compute @workgroup_size(8, 8)
fn halve(@builtin(global_invocation_id) at: vec3<u32>) {
    if any(at.xy >= textureDimensions(half_size)) { return; }
    let last = vec2<i32>(textureDimensions(full)) - 1;
    let corner = 2 * vec2<i32>(at.xy);
    var sum = vec4(0.0);
    for (var i = 0; i < 4; i++) {
        sum += textureLoad(full, min(corner + vec2(i & 1, i >> 1), last), 0);
    }
    textureStore(half_size, vec2<i32>(at.xy), 0.25 * sum);
}
