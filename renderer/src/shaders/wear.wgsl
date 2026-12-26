// What a border and folds do to a sheet, before a picture is printed on it: they bend it, take its
// coating off, and cut its threads. mount.rs has the numbers. It comes after random.wgsl and
// rough.wgsl. Lengths are in millimetres.
//
// The picture is straight on the pixels, and the sheet lies a little askew under it. `e` is a place
// from the corner of the picture, and `p` the same place on the sheet.

const PLASTIC = 0u;
const BARYTA = 1u;
const RAG = 2u;
const CLOTH = 3u;
const HIDE = 4u;
const WOOL = 5u;
const DIAGONAL = 3u;
const BRUSHED = 2u;
// Nothing of the edge shows further inside than this.
const EDGE = 12.0;

struct Mount {
    size: vec2<f32>,
    origin: vec2<i32>,
    moved: vec2<f32>,
    turn: f32,
    pitch: f32,
    kind: u32,
    folds: u32,
    wide: f32,
    wear: f32,
    // Half the width of a fold.
    bend: f32,
    fray: f32,
    thick: f32,
    // Strength of the sheet's own texture.
    relief: f32,
    // Lean and offset of the first fold, then of the second.
    skew: vec4<f32>,
    // A point on a diagonal fold, and its direction.
    slant: vec4<f32>,
    yarn: vec2<f32>,
    strain: f32,
    wander: f32,
    seed: vec2<u32>,
    salts: vec2<u32>,
    upright: u32,
    exposed: u32,
    unused: vec2<u32>,
}

@group(0) @binding(0) var<uniform> info: Mount;
@group(0) @binding(1) var made: texture_2d<f32>;
@group(0) @binding(2) var lay: texture_2d<f32>;
@group(0) @binding(3) var worn: texture_storage_2d<rgba16float, write>;
// How much of the sheet is there, how much of its inside shows, and the shadow beside it.
@group(0) @binding(4) var state: texture_storage_2d<rgba8unorm, write>;

fn edgy(at: vec2<f32>) -> f32 { return rough(at, info.salts.x); }
fn creased(at: vec2<f32>) -> f32 { return rough(at, info.salts.y); }

fn on_sheet(e: vec2<f32>) -> vec2<f32> {
    let q = e - 0.5 * info.size;
    return e + info.turn * vec2(q.y, -q.x) + info.moved;
}

// How far inside the sheet a place is.
fn within_sheet(p: vec2<f32>) -> f32 {
    // Without a border, the picture ends before the sheet does.
    if info.wide <= 0.0 { return 2.0 * EDGE; }
    var d = inside(p, vec2(-info.wide), info.size + info.wide, select(0.2, 3.0, info.kind == HIDE || info.kind == RAG));
    if d > EDGE { return d; }
    // Pulp ran out under the frame of the mould. Everything else was cut, by a steady hand or not.
    if info.kind == RAG { d += 0.9 * edgy(p / 13.0) + 0.5 * edgy(p / 3.7) + 0.25 * edgy(p / 1.1) - 0.4; }
    if info.kind == HIDE { d += 1.2 * edgy(p / 55.0) + 0.3 * edgy(p / 12.0); }
    if info.kind >= CLOTH && info.kind != HIDE { d += 0.3 * edgy(p / 38.0); }
    return d;
}

struct Fold {
    // Distance from it, the place along it, and the direction across it.
    at: f32,
    t: f32,
    across: vec2<f32>,
}

// How far a fold drifts from its line, for a place `t` along it. Far away, that makes no difference.
fn drifts(at: f32, t: f32, much: vec2<f32>, layer: vec2<f32>) -> f32 {
    if abs(at) > 14.0 * info.bend + 4.0 { return 0.0; }
    return much.x * creased(vec2(t / 58.0, layer.x)) + much.y * creased(vec2(t / 15.0, layer.y));
}

fn fold(p: vec2<f32>, second: bool) -> Fold {
    if info.folds == DIAGONAL {
        let way = info.slant.zw;
        let across = vec2(-way.y, way.x);
        let t = dot(p - info.slant.xy, way);
        // Nothing guides a diagonal fold, so it drifts more than one from edge to edge.
        let at = dot(p - info.slant.xy, across);
        return Fold(at + drifts(at, t, vec2(1.4, 0.3), vec2(31.0, 35.0)), t, across);
    }
    // The first fold halves the longer side.
    let swap = info.upright != 0u;
    let q = select(p - 0.5 * info.size, (p - 0.5 * info.size).yx, swap);
    let straight = q.x - info.skew.y + info.skew.x * q.y;
    let first = straight + drifts(straight, q.y, vec2(0.7, 0.2), vec2(11.0, 16.0));
    if !second { return Fold(first, q.y, select(vec2(1.0, 0.0), vec2(0.0, 1.0), swap)); }
    // The second goes through both layers at once, so its halves mirror each other.
    let out = abs(first);
    let at = q.y - info.skew.w - info.skew.z * out;
    return Fold(at + drifts(at, out, vec2(0.7, 0.2), vec2(21.0, 26.0)), q.x, select(vec2(0.0, 1.0), vec2(1.0, 0.0), swap));
}

// Where the threads run, in threads, as in cloth.wgsl.
fn hung(place: vec2<f32>) -> vec2<f32> {
    let askew = info.strain * (three(site(vec2(0, 0), 91u)).xy - 0.5);
    let bow = 30.0 * info.strain * vec2(0.3, 1.0) * vec2(drift(place.yx / vec2(130.0, 400.0), 92u).x, drift(place / vec2(130.0, 400.0), 93u).x);
    return (place + askew * place.yx + bow + pulled(place, info.strain) + info.wander * drift(place / 11.0, 60u)) / info.yarn;
}

// How much of the brush's coating reached a place around the picture.
fn brushed(e: vec2<f32>) -> f32 {
    let out = max(-e, e - info.size);
    if max(out.x, out.y) <= 0.0 { return 1.0; }
    let end = select(0.0, 40.0, e.x > 0.5 * info.size.x);
    // Strokes go from side to side. They are ragged where they end, and nearly straight along them.
    let left = min(7.0 - out.x + 3.0 * edgy(vec2(e.y / 7.5, end)) + 1.5 * edgy(vec2(e.y / 0.8, end + 3.0)),
        1.6 * (7.0 - out.y + 1.4 * edgy(vec2(e.x / 48.0, end + 9.0)) + 0.3 * edgy(e / vec2(5.0, 0.4))));
    // A brush that runs dry leaves streaks.
    let streaks = clamp(0.6 + 0.75 * edgy(vec2(e.x / 14.0, e.y / 0.3)), 0.0, 1.0);
    return smoothstep(0.0, 0.6, left) * mix(streaks, 1.0, smoothstep(0.3, 5.5, left));
}

// Loose hairs that stick out of the closest side of wool, each with its root in the cloth.
fn hairs(p: vec2<f32>) -> f32 {
    const APART = 0.3;
    let cut = vec4(p + info.wide, info.size + info.wide - p);
    var side = 0;
    for (var i = 1; i < 4; i++) { if cut[i] < cut[side] { side = i; } }
    // From roots a little inside.
    let out = 0.5 - cut[side];
    if out < 0.0 || out > info.fray + 0.5 { return 0.0; }
    let along = p[1 - side % 2];
    let cell = i32(floor(along / APART));
    var cover = 0.0;
    for (var k = -7; k <= 7; k++) {
        let at = vec2(cell + k, 80 + 4 * side);
        let r = chance(at, info.salts.x);
        let reach = 0.5 + info.fray * r * r * r;
        if out > reach { continue; }
        let lean = 1.2 * (chance(at + vec2(0, 1), info.salts.x) - 0.5);
        let curl = 0.7 * (chance(at + vec2(0, 2), info.salts.x) - 0.5);
        let root = (f32(at.x) + chance(at + vec2(0, 3), info.salts.x)) * APART;
        let n = along - root - out * (lean + curl * out);
        // Measured across the hair, not along the edge. It gets thinner towards its end.
        let turn = lean + 2.0 * curl * out;
        let thick = 0.05 * (1.0 - 0.6 * out / reach);
        let far = abs(n) / sqrt(1.0 + turn * turn);
        let share = clamp((thick - far) / info.pitch + 0.5, 0.0, 1.0) * min(1.0, 2.0 * thick / info.pitch);
        cover = max(cover, share);
    }
    return cover;
}

@compute @workgroup_size(8, 8)
fn wear(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= textureDimensions(worn)) { return; }
    var point = vec2<i32>(id.xy);
    let px = info.pitch;
    let e = (vec2<f32>(info.origin + point) + 0.5) * px;
    let p = on_sheet(e);
    let d = within_sheet(p);
    if d < -8.0 {
        // Only the table, out of reach of the shadow and the threads.
        textureStore(worn, id.xy, vec4(0.0, 0.0, 0.0, 1.0));
        textureStore(state, id.xy, vec4(0.0, 0.0, 0.0, 1.0));
        return;
    }
    let cloth = info.kind == CLOTH;
    var loose = vec2(0.0);
    if cloth && d < 3.0 * info.fray {
        // Beyond the last thread that crosses them, threads lean together, and each strays by itself.
        let out = max(-info.wide - p, p - info.size - info.wide) + info.fray;
        loose = clamp(out, vec2(0.0), vec2(2.0 * info.fray));
        let lean = vec2(edgy(vec2(e.x / 5.5, 3.0)), edgy(vec2(e.y / 5.5, 7.0))) + 0.5 * vec2(edgy(vec2(e.x / 0.7, 13.0)), edgy(vec2(e.y / 0.7, 17.0)));
        let last = vec2<i32>(textureDimensions(made)) - 1;
        point = clamp(point + vec2<i32>(round(0.35 * lean * loose.yx / px)), vec2(0), last);
    }
    var sheet = textureLoad(made, point, 0);
    sheet = vec4(info.relief * sheet.xyz, sheet.w);
    if info.exposed == BRUSHED { sheet.w *= brushed(e); }

    var cover = 1.0;
    var core = 0.0;
    var bent = vec2(0.0);
    var threads = vec2(1.0);
    var middle = vec2(0.0);
    var number = vec2(0.0);
    var folds: array<Fold, 2>;
    var near = 1e9;
    if info.folds > 0u {
        folds[0] = fold(p, false);
        near = abs(folds[0].at);
    }
    if info.folds == 2u {
        folds[1] = fold(p, true);
        near = min(near, abs(folds[1].at));
    }
    if cloth && (d < 3.0 * info.fray || near < 13.0 * info.bend) {
        middle = textureLoad(lay, point, 0).yz;
        number = floor(hung((vec2<f32>(info.origin + point) + 0.5) * px) + middle);
    }

    for (var i = 0u; i < select(0u, select(1u, 2u, info.folds == 2u), info.folds > 0u); i++) {
        let f = folds[i];
        // Pressed harder in some places than in others.
        let w = info.bend * (1.0 + 0.35 * creased(vec2(f.t / 34.0, 40.0 + f32(i))));
        let u = f.at / w;
        // The halves do not lie flat again.
        bent += f.across * clamp(u, -1.0, 1.0) * 0.07 * exp(-abs(f.at) / 75.0);
        if abs(u) > 9.0 { continue; }
        // Cloth is limp, and does not keep a sharp ridge.
        bent += f.across * u * exp(0.5 - 0.5 * u * u) * select(0.5, 0.2, cloth) * min(1.0, inverseSqrt(info.bend));
        // It gives way first at the edge of the sheet, and where another fold crosses it.
        var ends = exp(-max(d, 0.0) / 6.0);
        if info.folds == 2u { ends += exp(-abs(folds[1u - i].at) / 3.0); }
        let hard = info.wear * (0.8 + 0.4 * creased(vec2(f.t / 9.0, 7.0 * f32(i))) + 0.5 * ends);
        if cloth {
            // The highest part of each thread loses its ink first.
            let top = 1.0 - 2.0 * min(abs(middle.x), abs(middle.y));
            sheet.w *= 1.0 - clamp(hard * exp(-0.7 * u * u) * (0.15 + 0.7 * top) * (0.75 + 0.5 * creased(p / 0.6)), 0.0, 0.9);
            // Then the threads break, each at its own place.
            let reach = w * max(2.4 * hard - 1.5, 0.0);
            for (var a = 0; a < 2; a++) {
                let own = chance(vec2(i32(number[a]), 61 + a), info.salts.y);
                threads[a] *= smoothstep(-0.5 * px, 0.5 * px, abs(f.at) - reach * (own * 1.4 - 0.25));
            }
            continue;
        }
        // The coating cracks along a jagged line, flakes off beside it, and then the sheet splits.
        let jagged = 0.5 * creased(p / 1.3) + 0.3 * creased(p / 0.45) + 0.2 * creased(p / 0.15);
        let brittle = select(select(1.0, 0.55, info.kind == PLASTIC), 0.7, info.kind == HIDE);
        let flaked = w * (2.6 * brittle * hard - 0.45) * (0.8 + 0.8 * jagged);
        sheet.w *= 1.0 - smoothstep(-0.5 * px, 0.5 * px, flaked - abs(f.at + 0.3 * w * jagged));
        let torn = w * (2.4 * hard - 1.55) * (0.9 + 0.9 * jagged);
        core = max(core, smoothstep(-0.5 * px, 0.5 * px, torn - abs(f.at)));
        cover = min(cover, 1.0 - smoothstep(-0.5 * px, 0.5 * px, 0.6 * torn - 0.2 * w - abs(f.at)));
    }

    var fringe = 0.0;
    if d < EDGE {
        if cloth && d < 3.0 * info.fray {
            // A thread falls out if it lies too close to the cut beside it. Those across it stay.
            let cut = min(p + info.wide, info.size + info.wide - p);
            for (var a = 0; a < 2; a++) {
                let b = 1 - a;
                let own = chance(vec2(i32(number[a]), 21 + a), info.salts.x);
                let deep = info.fray * (0.75 + 0.5 * edgy(vec2(p[b] / 21.0, f32(a) + 2.0)));
                let ends = info.fray * (1.1 * own * own - 0.35);
                threads[a] *= step(deep, cut[a] + middle[a] * info.yarn[a]) * smoothstep(-0.5 * px, 0.5 * px, cut[b] + ends);
            }
            fringe = info.fray;
        } else {
            cover = min(cover, smoothstep(-0.5 * px, 0.5 * px, d));
            if info.kind == WOOL {
                // The cloth ends unevenly, and the fibres of its nap go on a little past the cut.
                let body = smoothstep(-0.5 * px, 0.5 * px + 0.25, d - 0.35 - 0.3 * edgy(p / 0.9) - 0.2 * edgy(p / 0.3));
                let light = textureLoad(made, point, 0).z;
                let least = mix(-0.02, 0.2, clamp((0.6 - d) / 1.0, 0.0, 1.0)) + 0.03 * edgy(p / 2.5);
                let fibre = smoothstep(least, least + 0.06, light) * smoothstep(-0.5, 0.0, d);
                cover = max(body, max(0.9 * fibre, hairs(p)));
                fringe = 0.5;
            }
            if info.kind == RAG {
                // The pulp thins out to nothing.
                let thin = d + 0.3 * edgy(p / vec2(0.9, 0.13)) + 0.3 * edgy(p / vec2(0.13, 0.9));
                cover = min(cover, 0.5 * smoothstep(-0.2, 0.2, thin) + 0.5 * smoothstep(0.0, 1.6, thin));
            }
        }
        // The sheet gets thinner towards its edge.
        let bevel = select(max(0.3, 1.6 * info.thick), 2.4, info.kind == RAG);
        if d < bevel && d > -1.0 {
            let o = max(px, 0.15);
            let way = vec2(within_sheet(p + vec2(o, 0.0)), within_sheet(p + vec2(0.0, o))) - d;
            bent += way / o * info.thick / bevel * clamp(1.0 - d / bevel, 0.0, 1.0);
        }
    }
    if cloth && any(threads < vec2(1.0)) {
        // One set of threads does not close the cloth: the table shows between them.
        let lit = clamp((0.36 - abs(middle)) * info.yarn / px + 0.5, vec2(0.0), vec2(1.0));
        let alone = max(threads.x * lit.x, threads.y * lit.y);
        cover = min(cover, mix(alone, 1.0, threads.x * threads.y));
    }

    var shadow = 0.0;
    if cover < 1.0 {
        let high = 0.4 + info.thick;
        shadow = 0.36 * smoothstep(-0.5 - 1.1 * high, 0.3 + 0.7 * high, within_sheet(p - vec2(0.9, 1.1) * high) - 0.7 * fringe);
    }
    // As the makers of sheets shade a slope.
    let shade = 0.4 * dot(bent, LAMP);
    textureStore(worn, id.xy, vec4(sheet.xy + bent, sheet.z - shade, sheet.w));
    textureStore(state, id.xy, vec4(cover, core, shadow, 1.0));
}
