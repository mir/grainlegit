// Weaves the cloth that a picture is printed on, for each pixel, like mill.wgsl does with paper.
// cloth.rs has the steps and their numbers. Lengths are in millimetres, or in threads.
//
// limp.wgsl or stiff.wgsl says which of the two kinds of cloth it is.
//
// The warp runs down the picture and the weft across it. A thread is a ridge that shows where it
// lies on top. Both the ridge and the edges of where it shows have their mean over a pixel, so a
// weave that is finer than the pixels fades away instead of turning into moire.

struct Thread {
    // Millimetres from one to the next.
    spacing: f32,
    // Deviation of the ridge and of the edge where it dives, in threads, with the pixel in them.
    width: f32,
    seen: f32,
    edge: f32,
    height: f32,
    // Mean of what shows of the ridge, which the light and the dye are relative to.
    mean: f32,
    // How much of the pattern is left.
    fade: f32,
    // Deviation of its thickness and of its dye.
    vary: f32,
    tone: f32,
    // Slubs: how likely one is in a stretch of the thread, how much thicker, and how long.
    slubs: f32,
    slub: f32,
    slub_length: f32,
}

struct Cloth {
    threads: array<Thread, 2>,
    // The weave repeats after `repeat` threads. The warp is on top for `over` of them, and the
    // next thread does the same `step` later.
    repeat: i32,
    step: i32,
    over: i32,
    pitch: f32,
    // Millimetres in a stretch of thread, and by how much the threads wander.
    stretch: f32,
    wander: f32,
    shade: f32,
    coat: f32,
    coat_mean: f32,
    // Light that is lost between the threads.
    gap: f32,
    // Knots: millimetres between places for one, how many of these have one, radius and height.
    knots: f32,
    knot_chance: f32,
    knot: f32,
    knot_height: f32,
    knot_coat: f32,
    // Nap: half the length of a fibre, its width in these lengths and with the pixel in it.
    nap: f32,
    nap_width: f32,
    nap_height: f32,
    nap_shade: f32,
    nap_light: f32,
    nap_level: f32,
    locks: f32,
    // How much of the weave it hides, and how far fibres stray from the way it was brushed.
    nap_cover: f32,
    nap_spread: f32,
    fibres: u32,
    // How wavy they are, how much tighter than usual they crimp, and how far they gather in ringlets.
    curl: f32,
    crimp: f32,
    ringlets: f32,
    // How unevenly the cloth is stretched, how far each thread strays by itself, in threads, and
    // the slope of its puckers.
    strain: f32,
    roam: f32,
    pucker: f32,
    // Light lost where no thread covers the cloth, and in the shadow of a thread that is `reach`
    // millimetres closer to the lamp. `level` is the mean of both.
    deep: f32,
    umbra: f32,
    level: f32,
    reach: f32,
    // Twisted fibres in a thread: how much they roughen it, and the light and dye they differ by.
    fibre: f32,
    fibre_light: f32,
    // Natural colour of the threads, and how many places have a fleck of straw.
    stain: f32,
    fleck_chance: f32,
    // How much single fibres differ in colour, in a thread and in the nap.
    fibre_stain: f32,
    nap_stain: f32,
    // How much the threads differ from one crossing to the next.
    tight: f32,
    // Dye that differs between lots of thread, in bands along the warp and the weft.
    bands: vec2<f32>,
    origin: vec2<u32>,
    seed: vec2<u32>,
    // How much the clouds of felted wool, from large to small, and its flecks show.
    clouds: vec4<f32>,
    // How open the holes between threads are, or 0 if loose fibres close none of them.
    open: f32,
    // How steep its soft wrinkles are.
    wrinkles: f32,
}

@group(0) @binding(0) var<uniform> info: Cloth;
@group(0) @binding(1) var sheet: texture_storage_2d<rgba16float, write>;
// How much of the warp is on top, threads to the middle of the nearest warp and weft, and colour.
@group(0) @binding(2) var lay: texture_storage_2d<rgba8snorm, write>;

// Millimetres between fibres that show in a thread, the length of what shows of one, and how far
// the twist takes it sideways.
const FIBRE = 0.07;
const FIBRE_LENGTH = 0.7;
const TWIST = 0.22;
const FLECKS = 3.0;
const SLUB_LIGHT = 0.1;
const DARKEST = 0.45;
const WRINKLE_SHEEN = 0.35;

// A smooth random field with a mean of zero and an RMS of about one, and its slope. Then another
// field with the same features.
fn streaks(at: vec2<f32>, layer: u32) -> vec4<f32> {
    let cell = vec2<i32>(floor(at));
    let t = fract(at);
    let s = t * t * (3.0 - 2.0 * t);
    let ds = 6.0 * t * (1.0 - t);
    let a = three(site(cell, layer)).xy;
    let b = three(site(cell + vec2(1, 0), layer)).xy;
    let c = three(site(cell + vec2(0, 1), layer)).xy;
    let d = three(site(cell + vec2(1, 1), layer)).xy;
    let top = mix(a, b, s.x);
    let low = mix(c, d, s.x);
    let field = mix(top, low, s.y) - 0.5;
    return 4.66 * vec4(field.x, ds.x * mix(b.x - a.x, d.x - c.x, s.y), ds.y * (low.x - top.x), field.y);
}

// What drift gives along one thread, whose number has no fraction. This takes half as long.
fn along_thread(at: f32, index: i32, layer: u32) -> vec2<f32> {
    let cell = i32(floor(at));
    let t = fract(at);
    let a = three(site(vec2(cell, index), layer)).xy;
    let b = three(site(vec2(cell + 1, index), layer)).xy;
    return (mix(a, b, t * t * (3.0 - 2.0 * t)) - 0.5) * 4.66;
}

// Thickness and dye of a thread, relative to the mean, how far it strays, and its natural colour.
fn yarn(kind: u32, index: i32, beside: f32) -> vec4<f32> {
    let thread = info.threads[kind];
    let layer = 40u + 8u * kind;
    let dye = three(site(vec2(index, 7), layer + 3u));
    // From another place on each thread. Otherwise they would all change at once, in square patches.
    let along = beside * info.threads[1u - kind].spacing / info.stretch + 9.0 * dye.z;
    let stretch = i32(floor(along));
    // Uneven over a whole stretch, and over a quarter of one.
    let slow = along_thread(along, index, layer);
    let fast = along_thread(along * 4.3, index, layer + 1u);
    // And from one crossing to the next, as no two are pulled equally tight.
    let tight = along_thread(beside / 1.7 + 5.0 * dye.y, index, layer + 4u);
    var thick = 1.0 + thread.vary * (0.87 * slow.x + 0.5 * fast.x) + info.tight * tight.x;
    if thread.slubs > 0.0 {
        for (var i = -1; i <= 1; i++) {
            let random = three(site(vec2(stretch + i, index), layer + 2u));
            if random.x >= thread.slubs { continue; }
            let size = fract(random.x / thread.slubs * 7.0);
            let from_it = (along - f32(stretch + i) - random.y) / (thread.slub_length * (0.5 + random.z));
            thick += thread.slub * (0.6 + 0.8 * size) * exp(-0.5 * from_it * from_it);
        }
    }
    let strays = info.roam * clamp(0.8 * slow.y + 0.6 * fast.y, -2.5, 2.5);
    // Most threads are bleached alike, and a few are much darker.
    let raw = dye.z * dye.z * dye.z;
    let stain = info.stain * (3.5 * (raw - 0.25) + 0.5 * slow.y);
    return vec4(clamp(thick, 0.5, 2.2), thread.tone * (dye.x + dye.y - 1.0) * 2.45, strays, stain);
}

// Whether the warp is on top.
fn above(warp: i32, weft: i32) -> bool {
    let n = info.repeat;
    return (((weft - info.step * warp) % n) + n) % n < info.over;
}

// Share of a pixel within one thread around `from_it`, and its change. These add up to one.
fn within(from_it: f32, edge: f32) -> vec2<f32> {
    let steep = 0.907 / edge;
    let a = tanh(steep * (from_it + 0.5));
    let b = tanh(steep * (from_it - 0.5));
    return vec2(0.5 * (a - b), 0.5 * steep * (b * b - a * a));
}

struct Woven {
    slope: vec2<f32>,
    // Relative to the mean, in heights of a thread.
    height: f32,
    tone: f32,
    // The height a little closer to the lamp.
    before: f32,
    // How much of the threads shows, how far the middle of one is, and their colour.
    shows: f32,
    middle: f32,
    stain: f32,
    // How much of the cloth they cover, whether they are on top or not.
    cover: f32,
    // Light that the fibres add.
    light: f32,
}

// The threads of one kind. `across` counts them, and `beside` counts those they cross.
fn threads(kind: u32, across: f32, beside: f32) -> Woven {
    let thread = info.threads[kind];
    let other = info.threads[1u - kind];
    var woven: Woven;
    if thread.fade <= 0.0 { return woven; }
    let first = i32(floor(across)) - 3;
    let row = i32(floor(beside)) - 2;
    var yarns: array<vec4<f32>, 7>;
    // Further threads only matter if they stray, or if a pixel is about as wide as one.
    let near = i32(thread.seen < 0.45 && info.roam < 0.2);
    for (var i = near; i < 7 - near; i++) { yarns[i] = yarn(kind, first + i, beside); }
    var rows: array<vec2<f32>, 5>;
    for (var j = 0; j < 5; j++) { rows[j] = within(beside - f32(row + j) - 0.5, thread.edge); }
    let shift = info.reach * LAMP / vec2(thread.spacing, other.spacing);
    var lit: array<f32, 5>;
    if info.umbra > 0.0 {
        for (var j = 0; j < 5; j++) { lit[j] = within(beside + shift.y - f32(row + j) - 0.5, thread.edge).x; }
    }
    var middle = vec2(0.0, 1e-4);
    var before = 0.0;
    var stain = 0.0;
    // Slope across and along, height, dye.
    var sum = vec4(0.0);
    for (var i = 1 + near; i < 6 - near; i++) {
        let index = first + i;
        let thick = yarns[i].x;
        // A thick thread pushes those beside it away.
        let pushed = 0.35 * (yarns[i - 1].x - yarns[i + 1].x);
        let from_it = across - f32(index) - 0.5 - pushed - yarns[i].z;
        let own = thread.width * thick;
        let pixel = thread.seen * thread.seen - thread.width * thread.width;
        let seen2 = own * own + pixel;
        let ridge = thick * own / sqrt(seen2) * exp(-0.5 * from_it * from_it / seen2);
        // A slub lifts the threads that cover it, and catches the light.
        let bulge = 0.25 + pixel;
        woven.light += SLUB_LIGHT * thread.fade * max(thick - 1.35, 0.0) * 0.5 / sqrt(bulge) * exp(-0.5 * from_it * from_it / bulge);
        var shows = vec2(0.0);
        var shows_before = 0.0;
        for (var j = 0; j < 5; j++) {
            let up = select(above(row + j, index), above(index, row + j), kind == 0u);
            if up == (kind == 0u) {
                shows += rows[j];
                shows_before += lit[j];
            }
        }
        woven.cover += ridge;
        middle += ridge * vec2(-from_it, 1.0);
        stain += ridge * shows.x * yarns[i].w;
        if info.umbra > 0.0 {
            let there = from_it + shift.x;
            before += thick * own / sqrt(seen2) * exp(-0.5 * there * there / seen2) * shows_before;
        }
        // Fibres are far finer than a thread, so only those of the thread below the pixel count.
        if info.fibre > 0.0 && abs(from_it) < 0.5 {
            let x = from_it * thread.spacing;
            let v = beside * other.spacing;
            // The thread was not twisted evenly, so its fibres are not parallel.
            let twist = TWIST * v + 0.07 * sin(2.3 * v + f32(index) * 1.9) + 0.01 * sin(7.1 * v + f32(index) * 4.7);
            let turn = TWIST + 0.161 * cos(2.3 * v + f32(index) * 1.9) + 0.071 * cos(7.1 * v + f32(index) * 4.7);
            let field = streaks(vec2((x + twist) / FIBRE, v / FIBRE_LENGTH + 31.7 * f32(index)), 50u + kind);
            // They are loose at the sides of the thread.
            let loose = info.fibre * ridge * shows.x * (1.0 + 4.0 * from_it * from_it);
            // In the units of the sum, which are threads.
            // Each fibre has its own colour, and takes its own amount of dye.
            let own_stain = info.fibre_stain * field.w * ridge * shows.x;
            stain += own_stain;
            sum.w += own_stain;
            sum += loose * vec4(field.y / FIBRE * thread.spacing, (turn * field.y / FIBRE + field.z / FIBRE_LENGTH) * other.spacing, field.x, 0.0);
            woven.light += info.fibre_light * ridge * shows.x * field.x;
        }
        sum += ridge * vec4(-from_it / seen2 * shows.x, shows.y, shows.x, yarns[i].y * shows.x);
    }
    let lean = thread.height * thread.fade * vec2(sum.x / thread.spacing, sum.y / other.spacing);
    woven.slope = select(lean.yx, lean, kind == 0u);
    woven.height = (sum.z - thread.mean) * thread.fade;
    woven.tone = sum.w * thread.fade;
    woven.before = (before - thread.mean) * thread.fade;
    woven.shows = sum.z * thread.fade;
    // Where a pixel is as wide as a thread, it has no middle.
    woven.middle = middle.x / middle.y * thread.fade * thread.width * thread.width / (thread.seen * thread.seen);
    woven.stain = stain * thread.fade;
    woven.cover *= thread.fade;
    return woven;
}

// Colour of the bits of straw that are left in linen, in the warp and in the weft.
fn flecks_at(place: vec2<f32>) -> vec2<f32> {
    let cell = vec2<i32>(floor(place / FLECKS));
    var sum = vec2(0.0);
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let here = cell + vec2(x, y);
            let random = three(site(here, 72u));
            if random.z >= info.fleck_chance { continue; }
            let shape = three(site(here, 73u));
            let down = shape.x < 0.5;
            let from_it = place - (vec2<f32>(here) + random.xy) * FLECKS;
            let own = vec2(0.05 + 0.05 * shape.y, 0.15 + 0.35 * shape.z);
            let seen = own * own + 0.0833 * info.pitch * info.pitch;
            let d = select(from_it.yx, from_it, down);
            let stain = 0.3 * own.x * own.y / sqrt(seen.x * seen.y) * exp(-0.5 * dot(d, d / seen));
            sum += select(vec2(0.0, stain), vec2(stain, 0.0), down);
        }
    }
    return sum;
}

// Millimetres between ringlets, and turns of one from its middle to its edge.
const RINGLET = 3.2;
const COILS = 2.6;

struct Ringlet {
    // From its middle, in distances between ringlets.
    from_it: vec2<f32>,
    // Which way it winds, 1 or -1, and where its coil begins.
    winds: f32,
    start: f32,
    // How much further away the next one is.
    gap: f32,
}

fn ringlet_at(place: vec2<f32>) -> Ringlet {
    let at = place / RINGLET;
    let cell = vec2<i32>(floor(at));
    var nearest = Ringlet(vec2(0.0), 1.0, 0.0, 0.0);
    var first = 9.0;
    var second = 9.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let here = cell + vec2(x, y);
            let random = three(site(here, 88u));
            let from_it = at - vec2<f32>(here) - 0.15 - 0.7 * random.xy;
            let far = length(from_it);
            if far < first {
                second = first;
                first = far;
                nearest = Ringlet(from_it, select(-1.0, 1.0, random.z < 0.5), fract(16.0 * random.z), 0.0);
            } else {
                second = min(second, far);
            }
        }
    }
    nearest.gap = second - first;
    return nearest;
}

// Light on the coils of a ringlet, with a mean near zero.
fn coils_at(place: vec2<f32>) -> f32 {
    let own = ringlet_at(place + 0.25 * drift(place / 1.6, 89u));
    let far = length(own.from_it);
    let phase = TAU * (COILS * far + own.start) - own.winds * atan2(own.from_it.y, own.from_it.x + 1e-6);
    // Lit from above, and in the shadow of the next one at its border.
    let lit = cos(phase) * smoothstep(0.0, 0.12, far) + 0.8 * dot(own.from_it, LAMP) + 0.25;
    return mix(-0.8, lit, smoothstep(0.0, 0.3, own.gap));
}

// Slope, height and colour of the brushed fibres on top.
fn nap_at(place: vec2<f32>) -> vec4<f32> {
    let at = place / info.nap;
    let cell = vec2<i32>(floor(at));
    let inside = fract(at);
    let sharpness = 1.0 / (info.nap_width * info.nap_width);
    var sum = vec4(0.0);
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let here = cell + vec2(x, y);
            // The brush swirls a little.
            var brushed = 0.35 * drift((vec2<f32>(here) + 0.5) * info.nap / 11.0, 80u).x;
            if info.ringlets > 0.0 {
                // Around the middle of its ringlet. A fibre has no front, so half a turn is enough.
                let own = ringlet_at((vec2<f32>(here) + 0.5) * info.nap);
                let around = atan2(own.from_it.y, own.from_it.x + 1e-6) + own.winds * 1.25;
                let turn = (around - brushed) / (0.5 * TAU);
                brushed += info.ringlets * 0.5 * TAU * (turn - round(turn));
            }
            var bits = site(here, 81u);
            for (var i = 0u; i < info.fibres; i++) {
                let own = bits;
                bits = mix_bits(bits + 0x9e3779b9u);
                let random = three(own);
                let from_it = inside - vec2(f32(x), f32(y)) - random.xy;
                let far2 = dot(from_it, from_it);
                if far2 >= 1.0 { continue; }
                // Some are cut short, and others go on below the rest.
                let more = three(mix_bits(own ^ 0x27d4eb2fu));
                let share = 0.35 + 0.65 * more.x;
                if far2 >= share * share { continue; }
                let shape = three(mix_bits(own ^ 0x5bd1e995u));
                let angle = brushed + info.nap_spread * (1.0 - 0.4 * info.ringlets) * (random.z + shape.z - 1.0);
                let along = vec2(cos(angle), sin(angle));
                let across = vec2(-along.y, along.x);
                let t = dot(from_it, along) / share;
                let end = 1.0 - t * t;
                if end <= 0.0 { continue; }
                // Bent, and crimped by its own amount: many are nearly straight. With the same crimp
                // in all of them, those side by side would join into zigzags.
                let bend = info.curl * share * 0.8 * (shape.x - 0.5);
                let wave = 1.5 + 7.0 * more.y;
                var crimp = info.curl * share * 0.3 * more.z * more.z / wave;
                // Tighter, hardly any stay straight, but none may leave the reach of this loop.
                crimp += info.crimp * share * min((0.35 + more.z) / wave, 0.2);
                let phase = wave * t + TAU * shape.y;
                let line = bend * t * t + crimp * sin(phase);
                let turn = (2.0 * bend * t + crimp * wave * cos(phase)) / share;
                // The nearest place on it is closer than the one straight across.
                let n = (dot(from_it, across) - line) / sqrt(1.0 + turn * turn);
                let depth = 0.5 * n * n * sharpness;
                if depth > 12.0 { continue; }
                let height = (0.4 + 1.2 * shape.y) * exp(-depth);
                let steep = -n * sharpness * end * end;
                // No two have quite the same colour.
                // Most are pale, and a few are brown.
                let raw = fract(32.0 * shape.z);
                let hue = 3.35 * (raw * raw - 0.333);
                sum += height * vec4(across * steep + along * (-turn * steep - 4.0 * t * end / share), end * end * vec2(1.0, hue));
            }
        }
    }
    return sum;
}

// Slope and height of tangled fibres: neps in cotton, pills on wool.
fn knots_at(place: vec2<f32>) -> vec3<f32> {
    let at = place / info.knots;
    let cell = vec2<i32>(floor(at));
    var sum = vec3(0.0);
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let here = cell + vec2(x, y);
            let random = three(site(here, 70u));
            if random.z >= info.knot_chance { continue; }
            let shape = three(site(here, 71u));
            let from_it = turned(TAU * shape.x) * (place - (vec2<f32>(here) + random.xy) * info.knots);
            let own = info.knot * (0.6 + 0.8 * shape.y) * vec2(1.0 + shape.z, 1.0);
            let pixel = 0.0833 * info.pitch * info.pitch;
            let seen = own * own + pixel;
            let height = info.knot_height * own.x * own.y / sqrt(seen.x * seen.y) * exp(-0.5 * dot(from_it, from_it / seen));
            sum += height * vec3((-from_it / seen) * turned(TAU * shape.x), 1.0);
        }
    }
    return sum;
}

// Swells of a field that is turned and drawn out, and their slope.
fn swells(q: vec2<f32>, angle: f32, size: vec2<f32>, layer: u32) -> vec3<f32> {
    let turn = turned(angle);
    let field = swell(turn * q / size, layer);
    return vec3(field.x, (field.yz / size) * turn);
}

// The slope of a ridge along the zero line of a field, where another field is above `low`.
fn ridge(line: vec3<f32>, wide: f32, where_it_is: vec3<f32>, low: f32, high: f32) -> vec2<f32> {
    let t = clamp((where_it_is.x - low) / (high - low), 0.0, 1.0);
    let rise = exp(-line.x * line.x / wide);
    let there = t * t * (3.0 - 2.0 * t);
    return rise * (6.0 * t * (1.0 - t) / (high - low) * where_it_is.yz - 2.0 * line.x / wide * there * line.yz);
}

// The slope of the soft wrinkles of a sheet that nobody ironed: broad waves, ridges that wander
// between them, and smaller creases that thick wool does not have.
fn wrinkled(p: vec2<f32>) -> vec2<f32> {
    // Wool has a nap.
    let wool = info.nap_cover > 0.0;
    let size = select(1.0, 1.35, wool);
    // Bent, so that no wrinkle is straight for long.
    let bend_x = swell(p / 70.0, 200u);
    let bend_y = swell(p / 70.0, 201u);
    let q = p / size + 9.0 * vec2(bend_x.x, bend_y.x);
    var slope = 1.9 * swells(q, 0.5, vec2(75.0, 42.0), 202u).yz;
    slope += 1.15 * ridge(swells(q, 0.9, vec2(95.0, 38.0), 203u), 0.016, swells(q, 0.0, vec2(55.0), 204u), -0.25, 0.45);
    slope += 0.55 * ridge(swells(q, -0.6, vec2(70.0, 24.0), 205u), 0.014, swells(q, 0.0, vec2(40.0), 206u), -0.05, 0.5);
    if !wool { slope += 0.16 * swells(q, 0.3, vec2(16.0, 7.5), 207u).yz; }
    return slope / size + 9.0 / 70.0 * (slope.x * bend_x.yz + slope.y * bend_y.yz);
}

// Dye and light of felted wool: fibres of many colours were mixed, but never quite evenly, and a few
// lie on top in pale flecks. The mean of both is zero. cloth.rs has their sizes and mean squares.
fn clouds_at(place: vec2<f32>) -> vec2<f32> {
    let bent = place + 0.9 * vec2(swell(place / 2.2, 120u).x, swell(place / 2.2, 121u).x);
    let cloud = dot(info.clouds.xyz, vec3(0.55, 0.7, 0.6) * vec3(
        swell(turned(0.4) * bent / vec2(5.2, 3.6), 122u).x,
        swell(bent / 1.7, 123u).x,
        swell(turned(1.1) * bent / 0.75, 124u).x));
    let thin = vec2(0.8, 0.3);
    let lies = max(swell(turned(0.8) * bent / thin, 125u).x, swell(turned(-0.7) * bent / thin, 126u).x);
    let fleck = info.clouds.w * (smoothstep(0.25, 0.85, lies) - 0.114);
    return vec2(-0.17 * cloud - 0.24 * fleck, 0.1 * cloud + 0.055 * fleck);
}

@compute @workgroup_size(8, 8)
fn weave(@builtin(global_invocation_id) at: vec3<u32>) {
    if any(at.xy >= textureDimensions(sheet)) { return; }
    let place = (vec2<f32>(vec2<i32>(at.xy + info.origin)) + 0.5) * info.pitch;
    // Never quite straight. The loom and the finishing leave the cloth askew, its weft in a bow, and
    // some parts more stretched than others. Its threads also wander together.
    let askew = info.strain * (three(site(vec2(0, 0), 91u)).xy - 0.5);
    let bow = 30.0 * info.strain * vec2(0.3, 1.0) * vec2(drift(place.yx / vec2(130.0, 400.0), 92u).x, drift(place / vec2(130.0, 400.0), 93u).x);
    let hung = place + askew * place.yx + bow + pulled(place, info.strain) + info.wander * drift(place / 11.0, 60u);
    let across = hung.x / info.threads[0].spacing;
    let down = hung.y / info.threads[1].spacing;
    let warp = threads(0u, across, down);
    let weft = threads(1u, down, across);

    var slope = warp.slope + weft.slope;
    var height = warp.height + weft.height;
    var coat = info.coat * height + warp.tone + weft.tone;
    var light = info.gap * height + warp.light + weft.light;
    if info.umbra > 0.0 {
        // A hole is only where four threads meet. Beside a thread that dives, another one comes up.
        var hole = max(1.0 - warp.cover, 0.0) * max(1.0 - weft.cover, 0.0);
        if LIMP && info.open > 0.0 { hole *= info.open * smoothstep(0.02, 0.12, hole); }
        let lost = info.deep * hole + info.umbra * max(warp.before + weft.before - height, 0.0);
        light += info.level - lost / (1.0 + lost / DARKEST);
    }
    var stain = warp.stain + weft.stain;
    if info.fleck_chance > 0.0 {
        let fleck = flecks_at(hung);
        stain += fleck.x * warp.shows + fleck.y * weft.shows;
    }
    let up = (warp.shows + 0.01) / (warp.shows + weft.shows + 0.02);
    if info.fibres > 0u {
        // Where the nap is thin, the weave shows.
        let cover = clamp(info.nap_cover * (1.0 + 0.12 * drift(place / 9.0, 82u).x), 0.0, 1.0);
        slope *= 1.0 - cover;
        coat *= 1.0 - cover;
        light *= 1.0 - cover;
        stain *= 1.0 - cover;
    }
    var shade = info.shade * dot(slope, LAMP);
    if info.fibres > 0u {
        let nap = nap_at(place);
        let lean = info.nap_height * nap.xy;
        slope += lean;
        shade += info.nap_shade * dot(lean, LAMP);
        // Fibres on top catch the light, and shade those below.
        light += info.nap_light * (nap.z - info.nap_level);
        stain += info.nap_stain * nap.w;
        // They lie in locks.
        // The brush also bends these, but less than what would fold them into swirls.
        let lock = turned(0.12) * place + vec2(0.0, 0.7) * drift(place / 13.0, 84u);
        let loose = 1.0 - 0.7 * info.ringlets;
        light += info.locks * loose * (drift(lock / vec2(2.6, 0.7), 83u).x + 0.8 * drift(lock / vec2(1.1, 0.3), 85u).x);
        if info.ringlets > 0.0 {
            let seen = 1.0 - smoothstep(0.3, 0.7, info.pitch);
            light += 4.5 * info.locks * info.ringlets * seen * coils_at(place);
        }
        // Below the fibres on top there are many more, too close together to tell apart.
        if info.pitch < 0.15 {
            let fine = exp(-1.2 * info.pitch * info.pitch / 0.0081);
            let below = drift(turned(0.35) * lock / vec2(0.9, 0.09), 86u).x + drift(turned(-0.3) * lock / vec2(1.1, 0.1), 87u).x;
            light += 1.2 * info.locks * loose * fine * below;
        }
    }
    coat += info.bands.x * drift(vec2(hung.x / 0.9, hung.y / 170.0), 61u).x;
    coat += info.bands.y * drift(vec2(hung.y / 1.7, hung.x / 170.0), 62u).x;
    let pucker = info.pucker * drift(turned(0.6) * place / 24.0, 94u);
    slope += pucker;
    shade += info.shade * dot(pucker, LAMP);
    if info.knot_chance > 0.0 {
        let knot = knots_at(place);
        slope += knot.xy;
        shade += info.shade * dot(knot.xy, LAMP);
        coat += info.knot_coat * knot.z / info.knot_height;
    }
    if LIMP && info.wrinkles > 0.0 {
        let waves = info.wrinkles * wrinkled(place);
        shade += 0.4 * dot(waves, LAMP);
        // Loose fibres scatter most of the lamp, or whole waves would shine in the dark parts.
        slope += WRINKLE_SHEEN * waves;
    }
    if LIMP && info.clouds.x > 0.0 {
        let cloud = clouds_at(place);
        coat += cloud.x;
        light += cloud.y;
    }
    textureStore(lay, at.xy, vec4(up, warp.middle, weft.middle, 2.0 * stain));
    textureStore(sheet, at.xy, vec4(slope, light - shade, exp(coat - info.coat_mean)));
}
