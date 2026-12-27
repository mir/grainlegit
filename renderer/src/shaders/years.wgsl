// What age.wgsl for paper and weather.wgsl for cloth share. It comes after wear.wgsl. age.rs has the
// physics, and works out once for a photo when what happens where. Both only compare that with the age
// of the print.
//
// They write three plates: the sheet as wear.wgsl has it, but with its new shape, what is left of the
// picture, and what is left of the surface. Lengths are in millimetres of the history, see age.rs.

struct Age {
    scale: vec2<f32>,
    pixel: f32,
    age: f32,
    // How far each soaking got, in depths of the damp, and how dark its line is.
    fronts: vec4<f32>,
    lines: vec4<f32>,
    reach: f32,
    aging: u32,
    salt: u32,
    // Cells in a row for paper, and the side that was in the sun for cloth.
    row: u32,
    // For cloth: how far the sun got while its cover lay in each place, and in the usual one, in
    // millimetres, and for how long.
    bands: vec4<f32>,
    suns: vec4<f32>,
}

@group(0) @binding(5) var<uniform> years: Age;
@group(0) @binding(6) var bent: texture_2d<f32>;
@group(0) @binding(7) var left_: texture_2d<f32>;
@group(0) @binding(8) var fields: texture_2d<f32>;
@group(0) @binding(12) var aged: texture_storage_2d<rgba16float, write>;
// What is left of the cyan, magenta and yellow dye, and the density of the yellowing.
@group(0) @binding(13) var picture: texture_storage_2d<rgba16float, write>;
// The slopes of the new surface, how much of it is new, dirt, and how much of the picture came off. On
// cloth: how wet it was, nothing, dirt, and how much of the colour of its fibres is gone.
@group(0) @binding(14) var skin: texture_storage_2d<rgba8unorm, write>;

const STEP = 2.0;

// What the years did to a pixel.
struct Aged {
    slope: vec2<f32>,
    // How much of the sheet's own texture is left.
    texture_: f32,
    dyes: vec3<f32>,
    stain: f32,
    surface: vec2<f32>,
    dirt: f32,
    bare: f32,
}

fn own(at: vec2<f32>, layer: u32) -> f32 { return rough(at, years.salt + layer); }

fn node(at: vec2<i32>) -> vec2<f32> {
    let last = vec2<i32>(textureDimensions(fields)) - 1;
    return textureLoad(fields, clamp(at, vec2(0), last), 0).xy;
}

// The two fields at a place, as a smooth surface through their nodes, and the slopes of both.
struct Field {
    value: vec2<f32>,
    dx: vec2<f32>,
    dy: vec2<f32>,
}

fn field(q: vec2<f32>) -> Field {
    // Quadratic splines have no corners, which would show as kinks in a thin line.
    let at = q / STEP;
    let middle = floor(at + 0.5);
    let t = at - middle;
    let i = vec2<i32>(middle);
    var x = array(0.5 * (0.5 - t.x) * (0.5 - t.x), 0.75 - t.x * t.x, 0.5 * (0.5 + t.x) * (0.5 + t.x));
    var y = array(0.5 * (0.5 - t.y) * (0.5 - t.y), 0.75 - t.y * t.y, 0.5 * (0.5 + t.y) * (0.5 + t.y));
    var ax = array(t.x - 0.5, -2.0 * t.x, t.x + 0.5);
    var ay = array(t.y - 0.5, -2.0 * t.y, t.y + 0.5);
    var sum = Field(vec2(0.0), vec2(0.0), vec2(0.0));
    for (var b = 0; b < 3; b++) {
        for (var a = 0; a < 3; a++) {
            let v = node(i + vec2(a - 1, b - 1));
            sum.value += x[a] * y[b] * v;
            sum.dx += ax[a] * y[b] / STEP * v;
            sum.dy += x[a] * ay[b] / STEP * v;
        }
    }
    return sum;
}

// How much of a pixel lies on the far side of a line, `d` behind it.
fn past(d: f32) -> f32 { return clamp(d / years.pixel + 0.5, 0.0, 1.0); }

fn unaged() -> Aged {
    return Aged(vec2(0.0), 1.0, vec3(1.0), 0.0, vec2(0.0), 0.0, 0.0);
}

// Colonies that begin where it was damp, and grow at their rim at an even pace.
fn mould(q: vec2<f32>, damp: f32) -> f32 {
    var cover = 0.0;
    for (var k = 0u; k < 2u; k++) {
        let size = select(2.6, 5.5, k == 1u);
        let axes = turned(0.7 + 1.9 * f32(k));
        let at = transpose(axes) * q;
        let id = vec2<i32>(floor(at / size));
        let salt = years.salt + 40u + 5u * k;
        if chance(id, salt) > 0.3 * damp * (0.5 + own(vec2<f32>(id) * size / 16.0, 52u)) { continue; }
        let r = vec3(chance(id, salt + 1u), chance(id, salt + 2u), chance(id, salt + 3u));
        let grown = max(years.age - 0.3 - 0.55 * r.z, 0.0);
        let radius = min(grown * select(0.7, 1.5, k == 1u) * (0.4 + r.x), 0.2 * size);
        if radius <= 0.0 { continue; }
        let d = at - (vec2<f32>(id) + 0.25 + 0.5 * r.xy) * size;
        let line = length(d) * (1.0 + 0.45 * own(q / 0.35, 50u) + 0.25 * own(q / 0.12, 51u));
        cover = max(cover, clamp((radius - line) / max(years.pixel, 0.8 * radius) + 0.5, 0.0, 1.0) * min(1.0, 2.0 * radius / years.pixel));
    }
    return cover;
}
