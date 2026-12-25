// Turns linear light into the density of each layer of a negative.
//
// Every layer first gets the same curve. The layers then develop next to each other: a layer
// releases inhibitor as it develops, which spreads a few micrometres and holds back the dye in
// itself and its neighbours. Uniform greys keep their density, because the published curves already
// include the effect. Colours gain separation, and edges gain contrast. The final table applies
// what differs between the layers.
struct Develop {
    gain: f32,
    knee: f32,
    contrast: f32,
    saturation: f32,
    interlayer: f32,
    intralayer: f32,
    // The part of interlayer that acts at edges. It stays at the real stock's strength when the
    // stock's colour is exaggerated.
    edges: f32,
    // Table nodes per unit of coupled density.
    nodes: f32,
    radius: u32,
    unused_a: u32,
    unused_b: u32,
    unused_c: u32,
    // The shares of the colours in the light of a black-and-white film, and whether it is one.
    spectrum: vec4<f32>,
}

@group(0) @binding(0) var input: texture_2d<f32>;
@group(0) @binding(1) var output: texture_storage_2d<rgba16float, write>;
@group(0) @binding(2) var<uniform> info: Develop;
@group(0) @binding(3) var<storage, read> weights: array<f32>;
@group(0) @binding(4) var blurred: texture_2d<f32>;
@group(0) @binding(5) var<storage, read> layers: array<vec4<f32>, 512>;

const LUMA = vec3(0.2126, 0.7152, 0.0722);

fn to_linear(v: vec3<f32>) -> vec3<f32> {
    return select(pow((v + 0.055) / 1.055, vec3(2.4)), v / 12.92, v <= vec3(0.04045));
}

fn to_srgb(v: vec3<f32>) -> vec3<f32> {
    return select(1.055 * pow(max(v, vec3(0.0)), vec3(1.0 / 2.4)) - 0.055,
        v * 12.92, v <= vec3(0.0031308));
}

@compute @workgroup_size(8, 8)
fn expose(@builtin(global_invocation_id) at: vec3<u32>) {
    if any(at.xy >= textureDimensions(input)) { return; }
    let point = vec2<i32>(at.xy);
    var light = textureLoad(input, point, 0).rgb;
    if info.spectrum.a != 0.0 { light = vec3(dot(light, info.spectrum.rgb)); }
    let code = to_srgb(light);
    let saturated = max(mix(vec3(dot(code, LUMA)), code, info.saturation), vec3(0.0));
    let x = to_linear(saturated) * info.gain / info.knee;
    textureStore(output, point, vec4(info.contrast * log(x + sqrt(x * x + 1.0)), 1.0));
}

@compute @workgroup_size(8, 8)
fn spread(@builtin(global_invocation_id) at: vec3<u32>) {
    let size = vec2<i32>(textureDimensions(input));
    let point = vec2<i32>(at.xy);
    if any(point >= size) { return; }
    var sum = vec3(0.0);
    for (var i = 0u; i <= 2u * info.radius; i++) {
        let x = clamp(point.x + i32(i) - i32(info.radius), 0, size.x - 1);
        sum += weights[i] * textureLoad(input, vec2(x, point.y), 0).rgb;
    }
    textureStore(output, point, vec4(sum, 1.0));
}

@compute @workgroup_size(8, 8)
fn couple(@builtin(global_invocation_id) at: vec3<u32>) {
    let size = vec2<i32>(textureDimensions(input));
    let point = vec2<i32>(at.xy);
    if any(point >= size) { return; }
    var density = textureLoad(input, point, 0).rgb;
    if info.interlayer > 0.0 || info.intralayer > 0.0 {
        var around = vec3(0.0);
        for (var i = 0u; i <= 2u * info.radius; i++) {
            let y = clamp(point.y + i32(i) - i32(info.radius), 0, size.y - 1);
            around += weights[i] * textureLoad(blurred, vec2(point.x, y), 0).rgb;
        }
        let others = 0.5 * (density.yxx + density.zzy);
        let others_around = 0.5 * (around.yxx + around.zzy);
        density += info.interlayer * (density - others) + info.edges * (others - others_around)
            + info.intralayer * (density - around);
    }
    let node = clamp(density * info.nodes, vec3(0.0), vec3(510.999));
    let first = vec3<u32>(node);
    let low = vec3(layers[first.r].r, layers[first.g].g, layers[first.b].b);
    let high = vec3(layers[first.r + 1u].r, layers[first.g + 1u].g, layers[first.b + 1u].b);
    textureStore(output, point, vec4(mix(low, high, fract(node)), 1.0));
}

@group(0) @binding(1) var rgb: texture_storage_2d<rgba8unorm, write>;

// The photo without film.
@compute @workgroup_size(8, 8)
fn encode(@builtin(global_invocation_id) at: vec3<u32>) {
    if any(at.xy >= textureDimensions(input)) { return; }
    let point = vec2<i32>(at.xy);
    textureStore(rgb, point, vec4(to_srgb(textureLoad(input, point, 0).rgb), 1.0));
}

@group(0) @binding(0) var full: texture_2d<f32>;

@compute @workgroup_size(8, 8)
fn halve(@builtin(global_invocation_id) at: vec3<u32>) {
    if any(at.xy >= textureDimensions(output)) { return; }
    let last = vec2<i32>(textureDimensions(full)) - 1;
    let corner = 2 * vec2<i32>(at.xy);
    var sum = vec4(0.0);
    for (var i = 0; i < 4; i++) {
        sum += textureLoad(full, min(corner + vec2(i & 1, i >> 1), last), 0);
    }
    textureStore(output, vec2<i32>(at.xy), 0.25 * sum);
}
