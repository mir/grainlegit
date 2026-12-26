// Generic direct scan, ported from the original Metal renderer.
//
// This module is compiled without bounds checks, so every index must stay in range by itself:
// - emulsion::padding rejects halos over 256, and no cloud radius exceeds the halo, so `sites`
//   holds each row and its halos.
// - Gpu::expose picks `rows` so that three layers of sample_rows() * pitch() fit in `scratch`.
// - Tones and density rows are clamped to the table size. Alias tables exist whenever `stochastic` is set.
// - Input textures are at least `width` by `height`, which clamp every coordinate.
struct Band {
    width: u32,
    height: u32,
    first_row: u32,
    rows: u32,
    origin: vec2<u32>,
    seed: vec2<u32>,
    halo: u32,
    tones: u32,
    stochastic: u32,
    quantize: u32,
    saturation: f32,
    base_light: f32,
    // Table rows per square root of density, or 0 for tables indexed by 8-bit tone.
    row_scale: f32,
    unused: u32,
}

const RATE_START = 18u;
// Sites that a workgroup of `form_rows` works on, as in plate.rs. It also samples the halos beside
// them, so a wide one repeats less work. 256 is the most that WebGPU promises.
const LANES = 256u;
// Slots of an alias table, as in emulsion.rs.
const ALIASES = 128u;
const LOG_TWO_OF_TEN = 3.3219280949;

@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var output: texture_storage_2d<rgba32float, write>;
@group(0) @binding(2) var<uniform> band: Band;
@group(0) @binding(3) var<storage, read_write> scratch: array<vec2<f32>>;
@group(0) @binding(4) var<storage, read> emulsion: array<u32>;
var<workgroup> sites: array<vec2<f32>, LANES + 512u>; // With two 256-site halos.

fn mix_bits(input: u32) -> u32 {
    var value = input;
    value = (value ^ (value >> 16u)) * 0x7feb352du;
    value = (value ^ (value >> 15u)) * 0x846ca68bu;
    return value ^ (value >> 16u);
}

fn next_word(state: ptr<function, u32>) -> u32 {
    *state = *state * 747796405u + 2891336453u;
    let word = ((*state >> ((*state >> 28u) + 4u)) ^ *state) * 277803737u;
    return (word >> 22u) ^ word;
}

fn open_uniform(state: ptr<function, u32>) -> f32 {
    return (f32(next_word(state) >> 9u) + 0.5) / 8388608.0;
}

fn log_poisson_mass(count: f32, rate: f32) -> f32 {
    if count < 8.0 {
        var factorial = 0.0;
        for (var n = 2u; n <= u32(count); n++) {
            factorial += log(f32(n));
        }
        return count * log(rate) - rate - factorial;
    }
    let delta = (rate - count) / count;
    var deviance = rate - count - count * log(rate / count);
    if abs(delta) < 0.0625 {
        let series = 0.5 + delta * (-1.0 / 3.0 + delta * (
            0.25 + delta * (-0.2 + delta * (1.0 / 6.0 - delta / 7.0))));
        deviance = count * delta * delta * series;
    }
    let inverse = 1.0 / count;
    let correction = inverse * (1.0 / 12.0 - inverse * inverse / 360.0);
    return -deviance - (1.8378770664 + log(count)) * 0.5 - correction;
}

fn poisson(row: u32, initial_state: u32) -> f32 {
    let rate = bitcast<f32>(emulsion[RATE_START + row]);
    if rate == 0.0 || band.stochastic == 0u {
        return rate;
    }
    var state = initial_state;
    if rate <= 64.0 {
        let random = next_word(&state);
        let slot = random & 127u;
        let entry = emulsion[RATE_START + 6u * band.tones + row * 128u + slot];
        return f32(select(entry & 127u, slot, (random >> 7u) < (entry >> 7u)));
    }
    if rate >= 1048576.0 {
        let radius = sqrt(-2.0 * log(open_uniform(&state)));
        let normal = radius * cos(6.2831853072 * open_uniform(&state));
        return round(fma(sqrt(rate), normal, rate));
    }

    // Hörmann transformed rejection, with a bounded retry for GPU work.
    let b = 0.931 + 2.53 * sqrt(rate);
    let a = -0.059 + 0.02483 * b;
    let inverse_alpha = 1.1239 + 1.1328 / (b - 3.4);
    let quick_accept = 0.9277 - 3.6224 / (b - 2.0);
    for (var attempt = 0u; attempt < 64u; attempt++) {
        let u = open_uniform(&state) - 0.5;
        let v = open_uniform(&state);
        let distance = 0.5 - abs(u);
        let count = floor(fma(2.0 * a / distance + b, u, rate) + 0.43);
        if distance >= 0.07 && v <= quick_accept {
            return count;
        }
        if count < 0.0 || (distance < 0.013 && v > distance) {
            continue;
        }
        let proposal = log(v * inverse_alpha / (a / (distance * distance) + b));
        if proposal <= log_poisson_mass(count, rate) {
            return count;
        }
    }
    return round(rate);
}

fn site_pixel(x: i32, y: i32) -> vec3<f32> {
    let source_x = clamp(x, 0, i32(2u * band.width - 1u)) >> 1u;
    let source_y = clamp(y, 0, i32(2u * band.height - 1u)) >> 1u;
    return textureLoad(source, vec2(source_x, source_y), 0).rgb;
}

// The emulsion table row with this site's event rate for the fine clouds.
fn site_row(x: i32, y: i32, layer: u32) -> u32 {
    let pixel = site_pixel(x, y);
    var tone: u32;
    if band.tones == 256u {
        let rgb = vec3<u32>(round(255.0 * pixel));
        let luminance = f32((54u * rgb.r + 183u * rgb.g + 19u * rgb.b + 128u) >> 8u);
        tone = u32(round(clamp(fma(f32(rgb[layer]) - luminance, band.saturation, luminance), 0.0, 255.0)));
    } else {
        tone = (u32(pixel[layer]) * (band.tones - 1u) + 32767u) / 65535u;
    }
    return 2u * layer * band.tones + tone;
}

fn site_seed(x: i32, y: i32, layer: u32) -> u32 {
    return mix_bits(bitcast<u32>(x) + 2u * band.origin.x + band.seed.x)
        ^ mix_bits(bitcast<u32>(y) + 2u * band.origin.y + band.seed.y + layer * 0x9e3779b9u);
}

fn sample_events(row: u32, x: i32, y: i32, layer: u32) -> vec2<f32> {
    let position = site_seed(x, y, layer);
    return vec2(poisson(row, mix_bits(position + 0x682f0161u)),
                poisson(row + band.tones, mix_bits(position + 0x963a412fu)));
}

// Where this site's density falls between the rows of the tables.
fn density_row(x: i32, y: i32, layer: u32) -> f32 {
    return min(sqrt(max(site_pixel(x, y)[layer], 0.0)) * band.row_scale, f32(band.tones - 1u));
}

// Dye at a site, from tables indexed by density, relative to the load of one cloud. The site picks
// one of the two nearest rows at random, so smooth tones do not step from row to row.
fn sample_dye(position: f32, x: i32, y: i32, layer: u32) -> vec2<f32> {
    let seed = site_seed(x, y, layer);
    let random = f32(mix_bits(seed + 0x3c6ef372u) >> 9u) / 8388608.0;
    let row = min(u32(position + random), band.tones - 1u);
    let first = 2u * layer * band.tones + row;
    let dye = bitcast<f32>(emulsion[RATE_START + 6u * band.tones * (1u + ALIASES) + layer * band.tones + row]);
    return dye * vec2(poisson(first, mix_bits(seed + 0x682f0161u)),
                      poisson(first + band.tones, mix_bits(seed + 0x963a412fu)));
}

fn sample_sites(x: i32, y: i32, layer: u32) -> vec2<f32> {
    if band.row_scale > 0.0 {
        let position = density_row(x, y, layer);
        if band.stochastic != 0u { return sample_dye(position, x, y, layer); }
        let row = u32(position);
        let first = RATE_START + 2u * layer * band.tones + row;
        let next = first + select(0u, 1u, row + 1u < band.tones);
        return mix(vec2(bitcast<f32>(emulsion[first]), bitcast<f32>(emulsion[first + band.tones])),
            vec2(bitcast<f32>(emulsion[next]), bitcast<f32>(emulsion[next + band.tones])), fract(position));
    }
    return sample_events(site_row(x, y, layer), x, y, layer);
}

fn pitch() -> u32 {
    return band.width * 2u;
}

fn sample_rows() -> u32 {
    return band.rows * 2u + 2u * band.halo;
}

@compute @workgroup_size(LANES)
fn form_rows(@builtin(global_invocation_id) at: vec3<u32>,
             @builtin(local_invocation_id) lane: vec3<u32>) {
    let start = i32(at.x - lane.x) - i32(band.halo);
    let y = i32(2u * band.first_row + at.y) - i32(band.halo);
    for (var offset = lane.x; offset < LANES + 2u * band.halo; offset += LANES) {
        sites[offset] = sample_sites(start + i32(offset), y, at.z);
    }
    workgroupBarrier();
    if at.x >= pitch() {
        return;
    }

    let center = lane.x + band.halo;
    var horizontal = vec2(0.0);
    for (var population = 0u; population < 2u; population++) {
        let cloud = 3u * (2u * at.z + population);
        let radius = emulsion[cloud];
        let weight_offset = emulsion[cloud + 1u];
        var sum = 0.0;
        for (var i = 0u; i <= 2u * radius; i++) {
            sum = fma(sites[center - radius + i][population],
                      bitcast<f32>(emulsion[weight_offset + i]), sum);
        }
        horizontal[population] = sum * bitcast<f32>(emulsion[cloud + 2u]);
    }
    scratch[(at.z * sample_rows() + at.y) * pitch() + at.x] = horizontal;
}

fn scan_layer(at: vec2<u32>, layer: u32) -> f32 {
    let center = layer * sample_rows() + 2u * at.y + band.halo;
    let x = at.x * 2u;
    var density = vec4(0.0);
    for (var population = 0u; population < 2u; population++) {
        let cloud = 3u * (2u * layer + population);
        let radius = emulsion[cloud];
        let weight_offset = emulsion[cloud + 1u];
        for (var i = 0u; i <= 2u * radius; i++) {
            let index = (center - radius + i) * pitch() + x;
            let values = vec4(scratch[index][population], scratch[index + 1u][population],
                 scratch[index + pitch()][population], scratch[index + pitch() + 1u][population]);
            density = fma(values, vec4(bitcast<f32>(emulsion[weight_offset + i])), density);
        }
    }
    let light = dot(exp2(-LOG_TWO_OF_TEN * density), vec4(0.25)) * band.base_light;
    return select(light, round(65535.0 * clamp(light, 0.0, 1.0)), band.quantize != 0u);
}

@compute @workgroup_size(8, 8)
fn scan(@builtin(global_invocation_id) at: vec3<u32>) {
    if at.x >= band.width || at.y >= band.rows {
        return;
    }
    let rgb = vec3(scan_layer(at.xy, 0u), scan_layer(at.xy, 1u), scan_layer(at.xy, 2u));
    textureStore(output, vec2<i32>(vec2(at.x, at.y + band.first_row)), vec4(rgb, 1.0));
}

// The entries below form the plate and its grain-free mean together. Both use the same tones and
// cloud shapes, so one pass shares the photo reads, the convolution loops and the scratch traffic.
// Values hold the plate's two populations, then the mean's. The scratch packs them as half floats:
// memory traffic limits this pass, and the rounding moves the result by at most one 8-bit level.
@group(0) @binding(3) var<storage, read_write> scratch_pair: array<vec2<u32>>;
@group(0) @binding(5) var<storage, read> mean_emulsion: array<u32>;
@group(0) @binding(6) var mean_output: texture_storage_2d<rgba32float, write>;
var<workgroup> pair_sites: array<vec4<f32>, LANES + 512u>;

@compute @workgroup_size(LANES)
fn form_pair_rows(@builtin(global_invocation_id) at: vec3<u32>,
                  @builtin(local_invocation_id) lane: vec3<u32>) {
    let start = i32(at.x - lane.x) - i32(band.halo);
    let y = i32(2u * band.first_row + at.y) - i32(band.halo);
    for (var offset = lane.x; offset < LANES + 2u * band.halo; offset += LANES) {
        let x = start + i32(offset);
        if band.row_scale > 0.0 {
            let position = density_row(x, y, at.z);
            let row = u32(position);
            let first = RATE_START + 2u * at.z * band.tones + row;
            let next = first + select(0u, 1u, row + 1u < band.tones);
            let mean = mix(
                vec2(bitcast<f32>(mean_emulsion[first]), bitcast<f32>(mean_emulsion[first + band.tones])),
                vec2(bitcast<f32>(mean_emulsion[next]), bitcast<f32>(mean_emulsion[next + band.tones])),
                fract(position));
            pair_sites[offset] = vec4(sample_dye(position, x, y, at.z), mean);
            continue;
        }
        let row = site_row(x, y, at.z);
        pair_sites[offset] = vec4(sample_events(row, x, y, at.z),
            bitcast<f32>(mean_emulsion[RATE_START + row]),
            bitcast<f32>(mean_emulsion[RATE_START + row + band.tones]));
    }
    workgroupBarrier();
    if at.x >= pitch() {
        return;
    }

    let center = lane.x + band.halo;
    var horizontal = vec4(0.0);
    for (var population = 0u; population < 2u; population++) {
        let cloud = 3u * (2u * at.z + population);
        let radius = emulsion[cloud];
        let weight_offset = emulsion[cloud + 1u];
        var sum = vec2(0.0);
        for (var i = 0u; i <= 2u * radius; i++) {
            let site = pair_sites[center - radius + i];
            sum = fma(vec2(site[population], site[population + 2u]),
                      vec2(bitcast<f32>(emulsion[weight_offset + i])), sum);
        }
        sum *= bitcast<f32>(emulsion[cloud + 2u]);
        horizontal[population] = sum.x;
        horizontal[population + 2u] = sum.y;
    }
    scratch_pair[(at.z * sample_rows() + at.y) * pitch() + at.x] =
        vec2(pack2x16float(horizontal.xy), pack2x16float(horizontal.zw));
}

fn load_pair(index: u32) -> vec4<f32> {
    let packed = scratch_pair[index];
    return vec4(unpack2x16float(packed.x), unpack2x16float(packed.y));
}

fn transmitted(density: vec4<f32>, quantize: bool) -> f32 {
    let light = dot(exp2(-LOG_TWO_OF_TEN * density), vec4(0.25)) * band.base_light;
    return select(light, round(65535.0 * clamp(light, 0.0, 1.0)), quantize);
}

fn scan_pair_layer(at: vec2<u32>, layer: u32) -> vec2<f32> {
    let center = layer * sample_rows() + 2u * at.y + band.halo;
    let x = at.x * 2u;
    var density = vec4(0.0);
    var mean_density = vec4(0.0);
    for (var population = 0u; population < 2u; population++) {
        let cloud = 3u * (2u * layer + population);
        let radius = emulsion[cloud];
        let weight_offset = emulsion[cloud + 1u];
        let first = (center - radius) * pitch() + x;
        var upper = mat2x4(load_pair(first), load_pair(first + 1u));
        for (var i = 0u; i <= 2u * radius; i++) {
            let index = first + (i + 1u) * pitch();
            let lower = mat2x4(load_pair(index), load_pair(index + 1u));
            let weight = vec4(bitcast<f32>(emulsion[weight_offset + i]));
            let mean = population + 2u;
            density = fma(vec4(upper[0][population], upper[1][population],
                lower[0][population], lower[1][population]), weight, density);
            mean_density = fma(vec4(upper[0][mean], upper[1][mean],
                lower[0][mean], lower[1][mean]), weight, mean_density);
            upper = lower;
        }
    }
    return vec2(transmitted(density, band.quantize != 0u), transmitted(mean_density, true));
}

@compute @workgroup_size(8, 8)
fn scan_pair(@builtin(global_invocation_id) at: vec3<u32>) {
    if at.x >= band.width || at.y >= band.rows {
        return;
    }
    let r = scan_pair_layer(at.xy, 0u);
    let g = scan_pair_layer(at.xy, 1u);
    let b = scan_pair_layer(at.xy, 2u);
    let point = vec2<i32>(vec2(at.x, at.y + band.first_row));
    textureStore(output, point, vec4(r.x, g.x, b.x, 1.0));
    textureStore(mean_output, point, vec4(r.y, g.y, b.y, 1.0));
}
