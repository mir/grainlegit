// Prints a negative on paper, and looks at the print. The tables come from darkroom.rs.
//
// 1. expose:  the light of the enlarger passes the negative and reaches the layers of the paper
// 2. spread:  it blurs in the enlarger's lens and the emulsion
// 3. develop: each layer turns its light into density, with the grain of the paper
// 4. spread:  the light that shows the print scatters in the base between its two ways through
// 5. view:    the colour of the dyes on their base, under a textured surface
//
// Where the blurs are too small to show, `direct` does all of it in one pass.
//
// The module goes on in sheet.wgsl, or in early-sheet.wgsl for film models before 6. They have what
// depends on the paper as it was made: `beyond`, `coated` and `surface`. Then comes threads.wgsl or
// solid.wgsl, with `soaked` and `based`. Last is flat.wgsl, or mounted.wgsl for a sheet that is
// larger than its picture, with `held`, `scanned`, `finished` and `gone`.
struct Print {
    layers: array<vec4<f32>, 3>,
    tint: vec4<f32>,
    // How a scan reads the negative: its density range, knee and span.
    density_range: f32,
    knee: f32,
    exposure_span: f32,
    toe: f32,
    curve_start: f32,
    curve_scale: f32,
    dye_scale: f32,
    strength: f32,
    purity: f32,
    grain: f32,
    // Whether all layers form one image, of silver or iron.
    single: u32,
    room: f32,
    // Noise cells per pixel and slope, of two octaves.
    texture: vec4<f32>,
    roughness: f32,
    sheen: f32,
    glint: f32,
    shading: f32,
    origin: vec2<u32>,
    seed: vec2<u32>,
    // Density of the silver that stays in the paper, per density of its dyes.
    silver: f32,
    // Since film model 6: density of the film on its way to the table of `beyond`, or no table.
    film: f32,
    film_start: f32,
    film_scale: f32,
    // Strength of the texture, and how widely the room around the lamp is lit, as a slope squared.
    relief: f32,
    glow: f32,
    // How much wider the sheen is across the warp than along it, or zero.
    combed: f32,
    unused: f32,
    // Deviation of how far ink runs along a thread, and how far it runs to the middle per thread
    // away from it, for the warp and the weft, in pixels. Then the density of the colour in `lay`.
    // Zero for sheets without threads.
    wick: vec4<f32>,
    // For mounted.wgsl: where the negative begins in the image, what is exposed around the picture,
    // and the size of a pixel and of the picture in millimetres.
    inset: vec2<i32>,
    exposed: u32,
    pitch: f32,
    size: vec2<f32>,
    unused_too: vec2<f32>,
    // Light from what the sheet lies on, and from its inside.
    ground: vec4<f32>,
    core: vec4<f32>,
}

@group(0) @binding(0) var negative: texture_2d<f32>;
@group(0) @binding(1) var light: texture_2d<f32>;
@group(0) @binding(2) var scattered: texture_2d<f32>;
@group(0) @binding(3) var<uniform> info: Print;
@group(0) @binding(4) var<storage, read> curves: array<vec4<f32>, 512>;
@group(0) @binding(5) var dyes: texture_3d<f32>;
@group(0) @binding(6) var between: sampler;
@group(0) @binding(7) var output: texture_storage_2d<rgba16float, write>;
@group(0) @binding(8) var rgb: texture_storage_2d<rgba8unorm, write>;

const LOG_TEN = 2.302585093;

fn mix_bits(input: u32) -> u32 {
    var value = input;
    value = (value ^ (value >> 16u)) * 0x7feb352du;
    value = (value ^ (value >> 15u)) * 0x846ca68bu;
    return value ^ (value >> 16u);
}

fn site(at: vec2<i32>, layer: u32) -> u32 {
    return mix_bits(mix_bits(bitcast<u32>(at.x) + info.seed.x) ^ (bitcast<u32>(at.y) + info.seed.y + layer * 0x9e3779b9u));
}

// The light that made the negative, from its density above the fog.
fn scene(density: vec3<f32>) -> vec3<f32> {
    let curve = exp(density * info.exposure_span / info.density_range);
    return info.knee * 0.5 * (curve - 1.0 / curve);
}

// Log exposure that the negative keeps from each layer of the paper. The app's negative stores
// density for its scan, so this first finds the density that a film has for the same light.
fn withheld(density: vec3<f32>) -> vec3<f32> {
    let film = log(1.0 + max(scene(density), vec3(-0.5 * info.toe)) / info.toe) / LOG_TEN;
    return beyond(film, vec3(dot(info.layers[0].rgb, film), dot(info.layers[1].rgb, film), dot(info.layers[2].rgb, film)));
}

// Nearly normal, with a variance of one.
fn noise(seed: u32) -> f32 {
    let bytes = vec4((vec4(seed) >> vec4(0u, 8u, 16u, 24u)) & vec4(255u));
    return (dot(vec4<f32>(bytes), vec4(1.0)) - 510.0) / 147.8;
}

fn developed(log_exposure: vec3<f32>, at: vec2<i32>) -> vec3<f32> {
    let node = clamp((log_exposure - info.curve_start) * info.curve_scale, vec3(0.0), vec3(510.999));
    let low = vec3<u32>(node);
    var density = mix(vec3(curves[low.r].r, curves[low.g].g, curves[low.b].b),
        vec3(curves[low.r + 1u].r, curves[low.g + 1u].g, curves[low.b + 1u].b), fract(node));
    let mean = vec3((density.r + density.g + density.b) / 3.0);
    if info.single == 0u { density = max(mean + (density - mean) * info.purity, vec3(0.0)); }
    if info.grain > 0.0 {
        var grain = vec3(noise(site(at, 3u)));
        if info.single == 0u { grain = vec3(grain.r, noise(site(at, 4u)), noise(site(at, 5u))); }
        density = max(density + info.grain * sqrt(density) * grain, vec3(0.0));
    }
    // Silver is neutral, and lies wherever any of the dyes formed.
    return density + info.silver * (density.r + density.g + density.b) / 3.0;
}

// What the eye gets from a spot of the print, in sRGB. `density` is what its light passes on
// average on the way in and out.
fn view(point: vec2<i32>, density: vec3<f32>) -> vec3<f32> {
    let nodes = f32(textureDimensions(dyes).x);
    let at = (clamp(density * info.dye_scale, vec3(0.0), vec3(1.0)) * (nodes - 1.0) + 0.5) / nodes;
    let root = textureSampleLevel(dyes, between, at, 0.0).rgb;
    let picture = root * root * root * info.tint.rgb;

    let print = to_srgb(clamp(surface(point, based(point, picture)), vec3(0.0), vec3(1.0)));
    if info.strength == 1.0 { return finished(point, print); }
    return finished(point, scanned(point, print));
}

// A weaker print lets the scan through.
fn through(density: vec3<f32>, print: vec3<f32>) -> vec3<f32> {
    let scan = to_srgb(clamp(scene(density), vec3(0.0), vec3(1.0)));
    return clamp(mix(scan, print, info.strength), vec3(0.0), vec3(1.0));
}

fn to_srgb(v: vec3<f32>) -> vec3<f32> {
    return select(1.055 * pow(v, vec3(1.0 / 2.4)) - 0.055, v * 12.92, v <= vec3(0.0031308));
}

@compute @workgroup_size(8, 8)
fn direct(@builtin(global_invocation_id) at: vec3<u32>) {
    if any(at.xy >= textureDimensions(rgb)) { return; }
    let point = vec2<i32>(at.xy);
    if gone(point) {
        textureStore(rgb, point, vec4(finished(point, vec3(0.0)), 1.0));
        return;
    }
    let density = coated(point, developed(held(point), vec2<i32>(info.origin) + point));
    textureStore(rgb, point, vec4(view(point, density), 1.0));
}

@compute @workgroup_size(8, 8)
fn expose(@builtin(global_invocation_id) at: vec3<u32>) {
    if any(at.xy >= textureDimensions(output)) { return; }
    let point = vec2<i32>(at.xy);
    textureStore(output, point, vec4(exp(-LOG_TEN * held(point)), 1.0));
}

fn received(point: vec2<i32>) -> vec3<f32> {
    return -log(max(textureLoad(light, point, 0).rgb, vec3(1e-5))) / LOG_TEN;
}

@compute @workgroup_size(8, 8)
fn develop(@builtin(global_invocation_id) at: vec3<u32>) {
    if any(at.xy >= textureDimensions(light)) { return; }
    let point = vec2<i32>(at.xy);
    if gone(point) {
        textureStore(output, point, vec4(1.0));
        return;
    }
    let density = coated(point, developed(soaked(point), vec2<i32>(info.origin) + point));
    // Light after one of its two ways through the dye.
    textureStore(output, point, vec4(exp(-0.5 * LOG_TEN * density), 1.0));
}

@compute @workgroup_size(8, 8)
fn look(@builtin(global_invocation_id) at: vec3<u32>) {
    if any(at.xy >= textureDimensions(light)) { return; }
    let point = vec2<i32>(at.xy);
    if gone(point) {
        textureStore(rgb, point, vec4(finished(point, vec3(0.0)), 1.0));
        return;
    }
    let passed = textureLoad(light, point, 0).rgb * textureLoad(scattered, point, 0).rgb;
    textureStore(rgb, point, vec4(view(point, -log(max(passed, vec3(1e-6))) / LOG_TEN), 1.0));
}

struct Spread {
    axis: vec2<i32>,
    radius: i32,
    unused: i32,
}

@group(0) @binding(3) var<uniform> blur: Spread;
@group(0) @binding(4) var<storage, read> weights: array<f32>;

@compute @workgroup_size(8, 8)
fn spread(@builtin(global_invocation_id) at: vec3<u32>) {
    let size = vec2<i32>(textureDimensions(light));
    let point = vec2<i32>(at.xy);
    if any(point >= size) { return; }
    var sum = vec3(0.0);
    for (var i = -blur.radius; i <= blur.radius; i++) {
        let from_here = clamp(point + i * blur.axis, vec2(0), size - 1);
        sum += weights[i + blur.radius] * textureLoad(light, from_here, 0).rgb;
    }
    textureStore(output, point, vec4(sum, 1.0));
}
