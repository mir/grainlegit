// Makes the leather that a picture is printed on, for each pixel, like mill.wgsl does with paper.
// hide.rs has the steps and their numbers. Lengths are in millimetres.

// Creases between plates, as the borders of cells around random points.
struct Net {
    size: vec2<f32>,
    angle: f32,
    // Deviation of a crease, alone and with the pixel in it, in cells.
    width: f32,
    seen: f32,
    // Negative for veins, which stand out.
    depth: f32,
    // How many of the borders have none.
    gaps: f32,
    shade: f32,
}

struct Hide {
    nets: array<Net, 3>,
    pitch: f32,
    // Pores: millimetres between them, deviation alone and with the pixel in it, depth.
    pores: f32,
    pore: f32,
    pore_seen: f32,
    pore_depth: f32,
    pore_shade: f32,
    // Creases and pores hold less light and less dye, for each millimetre of their depth.
    dark: f32,
    coat: f32,
    // Patches that take the dye unevenly.
    patches: f32,
    scars: f32,
    scar_depth: f32,
    coat_mean: f32,
    // How unevenly the skin was stretched, and the slope of its shallow waves.
    strain: f32,
    pucker: f32,
    origin: vec2<u32>,
    seed: vec2<u32>,
    // Clouds in the tan, and how much looser the grain is in some parts than in others.
    tan: f32,
    loose: f32,
}

@group(0) @binding(0) var<uniform> info: Hide;
@group(0) @binding(1) var sheet: texture_storage_2d<rgba16float, write>;
// Its colour. The rest is for threads.
@group(0) @binding(2) var lay: texture_storage_2d<rgba8snorm, write>;

// How round the corners between plates are, in cells.
const ROUND = 0.07;

fn point_of(cell: vec2<i32>, layer: u32) -> vec2<f32> {
    return vec2<f32>(cell) + 0.1 + 0.8 * three(site(cell, layer)).xy;
}

// Slope and height.
fn creases(net: Net, place: vec2<f32>, layer: u32) -> vec3<f32> {
    if net.depth == 0.0 { return vec3(0.0); }
    let turn = turned(net.angle);
    let at = turn * place / net.size;
    let cell = vec2<i32>(floor(at));
    var nearest = cell;
    var here = vec2(0.0);
    var least = 1e9;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let other = point_of(cell + vec2(x, y), layer);
            let from_it = at - other;
            let far = dot(from_it, from_it);
            if far < least { least = far; here = other; nearest = cell + vec2(x, y); }
        }
    }
    let own = site(nearest, layer + 1u);
    let seen2 = net.seen * net.seen;
    // Weighted by how close a border is: ways out, depth, weights.
    var sum = vec4(0.0);
    for (var y = -2; y <= 2; y++) {
        for (var x = -2; x <= 2; x++) {
            if x == 0 && y == 0 { continue; }
            let there = nearest + vec2(x, y);
            let away = point_of(there, layer) - here;
            let apart = length(away);
            let out = away / apart;
            // Distance to the border between the two.
            let far = 0.5 * apart - dot(at - here, out);
            let weight = exp(-far / ROUND);
            if weight < 1e-4 { continue; }
            // The same from both sides.
            let random = three(mix_bits(own ^ site(there, layer + 1u)));
            let deep = smoothstep(net.gaps - 0.25, net.gaps + 0.25, random.x) * (0.5 + random.y);
            sum += weight * vec4(out, deep, 1.0);
        }
    }
    if sum.w == 0.0 { return vec3(0.0); }
    // Where borders meet, the crease goes around the corner.
    let far = max(-ROUND * log(sum.w), 0.0);
    let height = -net.depth * sum.z / sum.w * net.width / net.seen * exp(-0.5 * far * far / seen2);
    return vec3((height * far / seen2 * sum.xy / sum.w / net.size) * turn, height);
}

// Slope and height of the pores that the hair left, in loose rows.
fn pores_at(place: vec2<f32>) -> vec3<f32> {
    let bent = place + 0.25 * drift(place / 4.0, 20u);
    let at = turned(0.35) * bent / (info.pores * vec2(1.25, 0.8));
    let cell = vec2<i32>(floor(at));
    var sum = vec3(0.0);
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let here = cell + vec2(x, y);
            let random = three(site(here, 21u));
            let middle = vec2<f32>(here) + vec2(random.x, 0.3 + 0.4 * random.y);
            let from_it = ((at - middle) * info.pores * vec2(1.25, 0.8)) * turned(0.35);
            // Most are small, and a few are wide.
            let size = 0.6 + 1.6 * random.z * random.z * random.z;
            let own2 = info.pore * info.pore * size * size;
            let seen2 = own2 + info.pore_seen * info.pore_seen - info.pore * info.pore;
            let steep = 0.5 * dot(from_it, from_it) / seen2;
            if steep > 10.0 { continue; }
            let height = -info.pore_depth * size * own2 / seen2 * exp(-steep);
            sum += height * vec3(-from_it / seen2, 1.0);
        }
    }
    return sum;
}

// Slope, height, and how much of the pores is left: healed scratches are smooth.
fn scars_at(place: vec2<f32>) -> vec4<f32> {
    const APART = 55.0;
    let cell = vec2<i32>(floor(place / APART));
    var sum = vec4(0.0, 0.0, 0.0, 1.0);
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let here = cell + vec2(x, y);
            let random = three(site(here, 30u));
            if random.z >= info.scars { continue; }
            let shape = three(site(here, 31u));
            let turn = turned(TAU * shape.x);
            let from_it = turn * (place - (vec2<f32>(here) + random.xy) * APART);
            let t = from_it.x / (6.0 + 14.0 * shape.y);
            if abs(t) >= 1.0 { continue; }
            let end = (1.0 - t * t) * (1.0 - t * t);
            let n = from_it.y - 2.0 * (shape.z - 0.5) * t * t - 0.15 * sin(9.0 * t);
            let own = 0.14;
            let seen2 = own * own + 0.0833 * info.pitch * info.pitch;
            let line = end * own / sqrt(seen2) * exp(-0.5 * n * n / seen2);
            let height = info.scar_depth * line;
            sum += vec4(height * vec3(vec2(0.0, -n / seen2) * turn, 1.0), 0.0);
            sum.w *= 1.0 - end * exp(-0.5 * n * n / (seen2 * 4.0));
        }
    }
    return sum;
}

@compute @workgroup_size(8, 8)
fn make(@builtin(global_invocation_id) at: vec3<u32>) {
    if any(at.xy >= textureDimensions(sheet)) { return; }
    let place = (vec2<f32>(vec2<i32>(at.xy + info.origin)) + 0.5) * info.pitch;
    let scar = scars_at(place);
    var slope = scar.xy;
    var height = scar.z;
    var shade = info.nets[0].shade * dot(slope, LAMP);

    // Stretched more in some parts, so that pores and creases are longer there.
    let skin = place + pulled(place, info.strain);
    // Tight along the back, and loose at the belly, where creases are deeper and pores are shallower.
    let loose = clamp(info.loose * drift(place / 45.0, 95u).x, -0.8, 0.8);
    let pore = pores_at(skin) * scar.w * (1.0 - 0.5 * loose);
    slope += pore.xy;
    height += pore.z;
    shade += info.pore_shade * dot(pore.xy, LAMP);

    // Some parts of the skin were bent more than others.
    let bent = drift(place / 24.0, 32u);
    // The finest creases are nearly straight, and wrinkles meander.
    let folds = array(
        skin + 0.05 * drift(place / 0.9, 33u),
        skin + 0.9 * drift(turned(0.8) * place / 9.0, 52u) + 0.08 * drift(place / 0.9, 33u),
        skin + 4.0 * drift(place / 16.0, 53u),
    );
    for (var i = 0u; i < 3u; i++) {
        let net = info.nets[i];
        var crease = creases(net, folds[i], 34u + 4u * i);
        if i == 0u { crease *= 1.0 + loose; }
        if i == 1u { crease *= clamp(1.0 + 0.45 * bent.x, 0.2, 2.0); }
        slope += crease.xy;
        shade += net.shade * dot(crease.xy, LAMP);
        // Veins are too wide to hold dye.
        if i < 2u { height += crease.z; }
    }
    let pucker = info.pucker * drift(turned(0.6) * place / 24.0, 94u);
    slope += pucker;
    shade += info.nets[0].shade * dot(pucker, LAMP);
    // Pushed around, since the fields are made on a grid.
    let cloud = place + 3.0 * drift(turned(1.1) * place / 13.0, 98u);
    let patches = drift(turned(0.5) * cloud / 7.0, 50u).x + 0.6 * drift(turned(1.0) * place / 2.6, 51u).x;
    let coat = info.coat * height + info.patches * patches;
    let light = info.dark * height;
    let tan = info.tan * (drift(turned(0.3) * cloud / 19.0, 96u).x + 0.6 * drift(turned(0.9) * cloud / 5.0, 97u).x);
    textureStore(lay, at.xy, vec4(0.0, 0.0, 0.0, 2.0 * tan));
    textureStore(sheet, at.xy, vec4(slope, light - shade, exp(coat - info.coat_mean)));
}
