// One direction of a Gaussian blur.

struct Blur {
    // From one sample to the next, in texture coordinates.
    step: vec2<f32>,
    // In samples.
    sigma: f32,
    radius: i32,
}

@group(0) @binding(0) var<uniform> blur: Blur;
@group(0) @binding(1) var source: texture_2d<f32>;
@group(0) @binding(2) var filtering: sampler;

struct Point {
    @builtin(position) pixel: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn triangle(@builtin(vertex_index) i: u32) -> Point {
    let corner = vec2(f32(i & 1u), f32(i >> 1u)) * 2.0;
    return Point(vec4(corner * vec2(2.0, -2.0) + vec2(-1.0, 1.0), 0.0, 1.0), corner);
}

@fragment
fn spread(point: Point) -> @location(0) vec4<f32> {
    var sum = vec4(0.0);
    for (var i = -blur.radius; i <= blur.radius; i++) {
        let x = f32(i) / blur.sigma;
        let color = textureSampleLevel(source, filtering, point.uv + f32(i) * blur.step, 0.0).rgb;
        sum += vec4(color, 1.0) * exp(-0.5 * x * x);
    }
    return vec4(sum.rgb / sum.a, 1.0);
}
