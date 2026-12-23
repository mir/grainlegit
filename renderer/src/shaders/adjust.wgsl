struct Adjust {
    light: vec4<f32>,
    tones: vec4<f32>,
    colour: vec4<f32>,
    balance: vec4<f32>,
    curves: array<vec4<f32>, 5>,
}

@group(0) @binding(0) var input: texture_2d<f32>;
@group(0) @binding(1) var output: texture_storage_2d<rgba8unorm, write>;
@group(0) @binding(2) var<uniform> adjust: Adjust;

const LUMINANCE = vec3(0.2126, 0.7152, 0.0722);

fn srgb_to_linear(v: vec3<f32>) -> vec3<f32> {
    return select(pow((v + 0.055) / 1.055, vec3(2.4)), v / 12.92, v <= vec3(0.04045));
}

fn linear_to_srgb(v: vec3<f32>) -> vec3<f32> {
    return select(fma(vec3(1.055), pow(max(v, vec3(0.0)), vec3(1.0 / 2.4)), vec3(-0.055)),
        v * 12.92, v <= vec3(0.0031308));
}

// Match curveTangents in EditorControls.kt. Limit each slope to avoid overshooting the knots.
fn curve_tangent(before: f32, after: f32) -> f32 {
    return max(0.0, min(before, after)) + min(0.0, max(before, after));
}

fn curve(input: f32, channel: u32) -> f32 {
    let x = 4.0 * clamp(input, 0.0, 1.0);
    let index = min(u32(x), 3u);
    let a = adjust.curves[index][channel];
    let b = adjust.curves[index + 1u][channel];
    let delta = b - a;
    let before = a - adjust.curves[max(index, 1u) - 1u][channel];
    let after = adjust.curves[min(index + 2u, 4u)][channel] - b;
    let start = select(curve_tangent(before, delta), delta, index == 0u);
    let end = select(curve_tangent(delta, after), delta, index == 3u);
    let t = x - f32(index);
    return mix(a, b, t) + t * (1.0 - t) * mix(start - delta, delta - end, t);
}

// White balance, exposure and sharpening, in linear light.
fn expose(point: vec2<i32>, size: vec2<u32>) -> vec3<f32> {
    var color = srgb_to_linear(textureLoad(input, point, 0).rgb);
    if adjust.tones.w > 0.0 {
        let last = vec2<i32>(size) - 1;
        let left = srgb_to_linear(textureLoad(input, max(point - vec2(1, 0), vec2(0)), 0).rgb);
        let right = srgb_to_linear(textureLoad(input, min(point + vec2(1, 0), last), 0).rgb);
        let top = srgb_to_linear(textureLoad(input, max(point - vec2(0, 1), vec2(0)), 0).rgb);
        let bottom = srgb_to_linear(textureLoad(input, min(point + vec2(0, 1), last), 0).rgb);
        color = max(color + adjust.tones.w * (color - 0.25 * (left + right + top + bottom)), vec3(0.0));
    }

    let white_balance = vec3(0.4 * adjust.colour.x, 0.25 * adjust.colour.y, -0.4 * adjust.colour.x);
    return color * adjust.balance.rgb * exp2(white_balance + adjust.light.x);
}

// Tone and colour, in sRGB code values.
fn shade(input: vec3<f32>) -> vec3<f32> {
    var color = input;
    let luminance = clamp(dot(color, LUMINANCE), 0.0, 1.0);
    let shift = 0.24 * (adjust.light.y * (4.0 * luminance * (1.0 - luminance))
        + adjust.light.z * smoothstep(0.40, 0.95, luminance)
        + adjust.light.w * (1.0 - smoothstep(0.05, 0.60, luminance))
        + adjust.tones.y * pow(luminance, 4.0)
        + adjust.tones.z * pow(1.0 - luminance, 4.0));
    color = (color + shift - 0.5) * exp2(adjust.tones.x) + 0.5;
    let grey = vec3(dot(color, LUMINANCE));
    let chroma = clamp(max(color.r, max(color.g, color.b)) - min(color.r, min(color.g, color.b)), 0.0, 1.0);
    return grey + (color - grey) * max(0.0, 1.0 + adjust.colour.z + adjust.colour.w * (1.0 - chroma) * 0.75);
}

@compute @workgroup_size(8, 8)
fn grade(@builtin(global_invocation_id) at: vec3<u32>) {
    let size = textureDimensions(input);
    if any(at.xy >= size) { return; }
    let point = vec2<i32>(at.xy);
    var color = shade(linear_to_srgb(expose(point, size)));
    color = vec3(curve(curve(color.r, 0u), 1u), curve(curve(color.g, 0u), 2u), curve(curve(color.b, 0u), 3u));
    textureStore(output, point, vec4(color, 1.0));
}

// The photo's HDR gain map: how much brighter than its 8-bit pixels the scene was.
struct Gain {
    // Projective map from pixels of this image to positions in the gain map, from 0 to 1.
    to_map: array<vec4<f32>, 3>,
    // Stops of gain for map values 0 and 1, and the exponent of the map values.
    low: vec4<f32>,
    high: vec4<f32>,
    exponent: vec4<f32>,
    // Stops of gain to restore; 0 without a gain map.
    headroom: vec4<f32>,
}

@group(0) @binding(1) var linear_output: texture_storage_2d<rgba16float, write>;
@group(0) @binding(3) var<uniform> gain: Gain;
@group(0) @binding(4) var gain_map: texture_2d<f32>;
@group(0) @binding(5) var gain_sampler: sampler;

// The phone already fitted the scene's highlights into the 8-bit photo, so the default exposure
// keeps its rendition. Each stop of lower exposure restores up to one stop of what was above white,
// as pulling a raw file would.
fn restored(point: vec2<i32>) -> vec3<f32> {
    let limit = gain.headroom.x;
    if limit <= 0.0 { return vec3(1.0); }
    let at = vec3(vec2<f32>(point) + 0.5, 1.0);
    let mapped = vec3(dot(gain.to_map[0].xyz, at), dot(gain.to_map[1].xyz, at), dot(gain.to_map[2].xyz, at));
    let value = textureSampleLevel(gain_map, gain_sampler, mapped.xy / mapped.z, 0.0).rgb;
    let stops = max(mix(gain.low.rgb, gain.high.rgb, pow(value, gain.exponent.rgb)), vec3(0.0));
    let ratio = stops / limit;
    return exp2(stops / sqrt(sqrt(1.0 + ratio * ratio * ratio * ratio)));
}

// Extends the curve past white with the slope of its last segment.
fn open_curve(input: f32, channel: u32) -> f32 {
    let slope = 4.0 * (adjust.curves[4][channel] - adjust.curves[3][channel]);
    return curve(input, channel) + max(input - 1.0, 0.0) * max(slope, 0.0);
}

// Like grade, but keeps linear light above white for the lens and the film.
@compute @workgroup_size(8, 8)
fn grade_linear(@builtin(global_invocation_id) at: vec3<u32>) {
    let size = textureDimensions(input);
    if any(at.xy >= size) { return; }
    let point = vec2<i32>(at.xy);
    var color = shade(linear_to_srgb(expose(point, size) * restored(point)));
    color = vec3(open_curve(open_curve(color.r, 0u), 1u), open_curve(open_curve(color.g, 0u), 2u),
        open_curve(open_curve(color.b, 0u), 3u));
    textureStore(linear_output, point, vec4(srgb_to_linear(max(color, vec3(0.0))), 1.0));
}
