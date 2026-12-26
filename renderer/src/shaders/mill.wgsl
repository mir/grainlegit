// Makes the sheet that a picture is printed on, for each pixel: how its surface leans, how that
// shades it, and how much of a coating it took up. mill.rs has the steps and their numbers.
//
// Everything is random but fixed to its place on the sheet, so all views and tiles of a print show
// the same one.

// Smooth bumps, one for each cell: what felt, rollers, drying or a brush leave.
struct Bumps {
    cells: vec2<f32>, // per pixel
    // Slope for a height that changes by one unit per pixel.
    slope: f32,
    unused: f32,
    shade: f32,
    coat: f32,
    // Light that the sheet scatters more where it is thicker.
    cloud: f32,
    // Bumps from the pattern of a roller (1) are all alike. Others (0) go up or down at random.
    regular: f32,
    // In RMS heights of all that is pressed.
    height: f32,
    unused_a: f32,
    unused_b: f32,
    unused_c: f32,
}

struct Mill {
    bumps: array<Bumps, 4>,
    // Fibres: cells per pixel (half a fibre is one cell long), width, slope and shade.
    cells: f32,
    width: f32,
    slope: f32,
    shade: f32,
    coat: f32,
    height: f32,
    // Mean height of the fibres, in the units of their profile.
    level: f32,
    // How far the press flattens what stands out.
    press: f32,
    // Log of the mean of the coating, which the pattern must not change.
    coat_mean: f32,
    fibres: u32,
    origin: vec2<u32>,
    seed: vec2<u32>,
    unused: vec2<u32>,
}

@group(0) @binding(0) var<uniform> mill: Mill;
@group(0) @binding(1) var sheet: texture_storage_2d<rgba16float, write>;

const TAU = 6.283185307;
const LAMP = vec2(-0.7071068);

fn mix_bits(input: u32) -> u32 {
    var value = input;
    value = (value ^ (value >> 16u)) * 0x7feb352du;
    value = (value ^ (value >> 15u)) * 0x846ca68bu;
    return value ^ (value >> 16u);
}

fn site(at: vec2<i32>, layer: u32) -> u32 {
    return mix_bits(mix_bits(bitcast<u32>(at.x) + mill.seed.x) ^ (bitcast<u32>(at.y) + mill.seed.y + layer * 0x9e3779b9u));
}

// Three numbers from 0 to 1.
fn three(bits: u32) -> vec3<f32> {
    return vec3<f32>(vec3(bits, bits >> 11u, bits >> 22u) & vec3(2047u, 2047u, 1023u)) / vec3(2048.0, 2048.0, 1024.0);
}

// Slope and height. The bump of a cell reaches one cell far, so those around it are enough.
fn bumps_at(place: vec2<f32>, cells: vec2<f32>, layer: u32, regular: f32) -> vec3<f32> {
    // Turned a little, so that no row of cells lines up with the picture.
    let turn = mat2x2(0.8290376, 0.5591929, -0.5591929, 0.8290376);
    let at = turn * place * cells;
    let cell = vec2<i32>(floor(at));
    let within = fract(at);
    var sum = vec3(0.0);
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let random = three(site(cell + vec2(x, y), layer));
            let from_it = within - vec2(f32(x), f32(y)) - random.xy;
            let inside = max(1.0 - dot(from_it, from_it), 0.0);
            // With an RMS of one.
            let either = (random.z - 0.5) * 3.4641016;
            let height = mix(either, 1.0 + 0.25 * either, regular) * inside * inside;
            sum += height * vec3(-6.0 * from_it, inside);
        }
    }
    // The gradient, back in the directions of the picture.
    return vec3((sum.xy * cells) * turn, sum.z);
}

// Slope and height of the fibres on top of the sheet. Each is bent a little, and fades at its ends.
fn fibres_at(at: vec2<f32>) -> vec3<f32> {
    let cell = vec2<i32>(floor(at));
    let within = fract(at);
    let sharpness = 1.0 / (mill.width * mill.width);
    var sum = vec3(0.0);
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            var bits = site(cell + vec2(x, y), 20u);
            for (var i = 0u; i < mill.fibres; i++) {
                let here = bits;
                bits = mix_bits(bits + 0x9e3779b9u);
                let place = three(here);
                let from_it = within - vec2(f32(x), f32(y)) - place.xy;
                // Most are out of reach.
                if dot(from_it, from_it) >= 1.0 { continue; }
                let shape = three(mix_bits(here ^ 0x5bd1e995u));
                let angle = TAU * place.z;
                let along = vec2(cos(angle), sin(angle));
                let across = vec2(-along.y, along.x);
                let t = dot(from_it, along);
                let end = 1.0 - t * t;
                if end <= 0.0 { continue; }
                let bend = 0.4 * (shape.x - 0.5);
                let n = dot(from_it, across) - bend * t * t;
                let depth = 0.5 * n * n * sharpness;
                if depth > 12.0 { continue; }
                let height = (0.6 + 0.8 * shape.y) * exp(-depth);
                let steep = -n * sharpness * end * end;
                sum += height * vec3(across * steep + along * (-2.0 * bend * t * steep - 4.0 * t * end), end * end);
            }
        }
    }
    return sum;
}

@compute @workgroup_size(8, 8)
fn make(@builtin(global_invocation_id) at: vec3<u32>) {
    if any(at.xy >= textureDimensions(sheet)) { return; }
    let place = vec2<f32>(vec2<i32>(at.xy + mill.origin)) + 0.5;
    var slope = vec2(0.0);
    var shade = 0.0;
    var coat = 0.0;
    var height = 0.0;
    var cloud = 0.0;
    if mill.fibres > 0u {
        let fibre = fibres_at(place * mill.cells);
        slope = fibre.xy * mill.slope;
        shade = mill.shade * dot(slope, LAMP);
        let above = fibre.z - mill.level;
        coat = mill.coat * above;
        height = mill.height * above;
    }
    // The felt comes before the press, and the rest after it.
    for (var i = 0u; i < 4u; i++) {
        let bumps = mill.bumps[i];
        if i == 1u {
            let left = 1.0 - mill.press * smoothstep(-1.5, 1.5, height);
            slope *= left;
            shade *= left;
        }
        if bumps.cells.x <= 0.0 { continue; }
        let bump = bumps_at(place, bumps.cells, i, bumps.regular);
        let lean = bump.xy * bumps.slope;
        slope += lean;
        shade += bumps.shade * dot(lean, LAMP);
        coat += bumps.coat * bump.z;
        cloud += bumps.cloud * bump.z;
        height += bumps.height * bump.z;
    }
    textureStore(sheet, at.xy, vec4(slope, cloud - shade, exp(coat - mill.coat_mean)));
}
