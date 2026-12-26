// What cloth.wgsl and wear.wgsl share. Each of them has a uniform `info` with `seed` and `origin`.

const TAU = 6.283185307;
const LAMP = vec2(-0.7071068);

fn mix_bits(input: u32) -> u32 {
    var value = input;
    value = (value ^ (value >> 16u)) * 0x7feb352du;
    value = (value ^ (value >> 15u)) * 0x846ca68bu;
    return value ^ (value >> 16u);
}

fn site(at: vec2<i32>, layer: u32) -> u32 {
    return mix_bits(mix_bits(bitcast<u32>(at.x) + info.seed.x) ^ (bitcast<u32>(at.y) + info.seed.y + layer * 0x9e3779b9u));
}

// Three numbers from 0 to 1.
fn three(bits: u32) -> vec3<f32> {
    return vec3<f32>(vec3(bits, bits >> 11u, bits >> 22u) & vec3(2047u, 2047u, 1023u)) / vec3(2048.0, 2048.0, 1024.0);
}

// Two smooth random fields with a mean of zero and an RMS of about one, one feature per unit.
fn drift(at: vec2<f32>, layer: u32) -> vec2<f32> {
    let cell = vec2<i32>(floor(at));
    let t = fract(at);
    let s = t * t * (3.0 - 2.0 * t);
    let a = three(site(cell, layer)).xy;
    let b = three(site(cell + vec2(1, 0), layer)).xy;
    let c = three(site(cell + vec2(0, 1), layer)).xy;
    let d = three(site(cell + vec2(1, 1), layer)).xy;
    return (mix(mix(a, b, s.x), mix(c, d, s.x), s.y) - 0.5) * 4.66;
}

// How far a sheet was pulled out of shape at a place, in millimetres. `strain` is how much closer
// or further apart things typically are for it.
fn pulled(place: vec2<f32>, strain: f32) -> vec2<f32> {
    return 15.0 * strain * drift(place / 35.0, 90u);
}

// A smooth random field between about -1 and 1, one feature per unit, and its slope. Unlike those
// of drift, its features do not line up with the axes.
fn swell(at: vec2<f32>, layer: u32) -> vec3<f32> {
    let cell = vec2<i32>(floor(at));
    let t = fract(at);
    let s = t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let ds = 30.0 * t * t * (t - 1.0) * (t - 1.0);
    var v: array<f32, 4>;
    var g: array<vec2<f32>, 4>;
    for (var i = 0; i < 4; i++) {
        let corner = vec2(i % 2, i / 2);
        // As long as a unit vector on average.
        g[i] = 2.4495 * (three(site(cell + corner, layer)).xy - 0.5);
        v[i] = dot(g[i], t - vec2<f32>(corner));
    }
    let top = mix(v[0], v[1], s.x);
    let low = mix(v[2], v[3], s.x);
    let slope = mix(mix(g[0], g[1], s.x), mix(g[2], g[3], s.x), s.y);
    return 1.5 * vec3(mix(top, low, s.y), slope + ds * vec2(mix(v[1] - v[0], v[3] - v[2], s.y), low - top));
}

fn turned(angle: f32) -> mat2x2<f32> {
    let c = cos(angle);
    let s = sin(angle);
    return mat2x2(c, s, -s, c);
}
