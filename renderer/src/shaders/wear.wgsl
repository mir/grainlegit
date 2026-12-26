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
const TEAR = 0;
// Half the length of a rubbed place, in depths. As in mount.rs.
const RUBBED = 7.0;
// Nothing of the edge shows further inside than this.
const EDGE = 12.0;

// A big tear; see mount.rs.
struct Rip {
    side: f32,
    along: f32,
    depth: f32,
    half: f32,
    lean: f32,
    bend: f32,
    lip: f32,
    salt: f32,
}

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
    // Slight damage at the sides: the side and four times the kind, the place along it, the depth
    // and the lean. Below zero there is none.
    marks: array<vec4<f32>, 10>,
    rips: array<Rip, 4>,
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

// The edge of the sheet near a place.
struct Edge {
    // How far inside the sheet it is.
    d: f32,
    // How much of the inside shows where the sheet is damaged, and how far a torn side bends up.
    core: f32,
    lift: vec2<f32>,
    // Shadow of one side of a tear on the other.
    dark: f32,
    // How deep a rubbed side lost its threads, for the upright and the level sides.
    lost: vec2<f32>,
    // The closest tear: how far beside it a place is, half its width there, and the axis that it
    // runs along.
    beside: f32,
    half: f32,
    axis: i32,
}

fn unhurt(d: f32) -> Edge { return Edge(d, 0.0, vec2(0.0), 0.0, vec2(0.0), 1e9, 0.0, 0); }

// Short tears and rubbed places that handling leaves on the sides of a sheet.
fn damaged(p: vec2<f32>, whole: f32) -> Edge {
    var edge = unhurt(whole);
    let px = info.pitch;
    let woven = info.kind == CLOTH || info.kind == WOOL;
    // These bend without a sharp ridge.
    let soft = info.kind == RAG || info.kind == HIDE;
    let cut = vec4(p + info.wide, info.size + info.wide - p);
    for (var i = 0; i < 10; i++) {
        let mark = info.marks[i];
        if mark.x < 0.0 { break; }
        let side = i32(mark.x) % 4;
        let deep = mark.z;
        let c = cut[side];
        let a = p[1 - side % 2] - mark.y;
        let own = 100.0 + 20.0 * f32(i);
        if i32(mark.x) / 4 == TEAR {
            if c > deep + 3.0 || abs(a) > deep + 4.0 { continue; }
            // It wanders inwards, and closes towards its end. Cloth tears along a thread.
            let left = clamp(1.0 - c / deep, 0.0, 1.0);
            let wander = select(1.0, 0.25, woven);
            let q = a - wander * (mark.w * c + 0.45 * edgy(vec2(c / 1.3, own + 6.0)) + 0.14 * edgy(vec2(c / 0.33, own + 9.0)));
            let half = select(0.035, 0.05, woven) * deep * pow(left, select(1.3, 0.8, woven));
            // A gap finer than a pixel fades away.
            let gap = length(vec2(q, max(c - deep, 0.0))) - half + max(0.5 * px - half, 0.0);
            // Pulp would thin out far from its edge, but not beside a tear.
            // Wool ends a little before its edge, which would leave a tear with a blunt end.
            let felt = select(0.0, 0.7 * (1.0 - left), info.kind == WOOL);
            edge.d = min(edge.d, gap * select(1.0, 1.8, info.kind == RAG) + felt);
            if abs(q) < abs(edge.beside) && c < deep {
                edge.beside = q;
                edge.half = half;
                edge.axis = side % 2;
            }
            if woven { continue; }
            // The layers part on one side of it.
            let lean = sign(mark.w);
            let lip = select(0.09, 0.14, info.kind == HIDE) * deep * sqrt(left) * (0.75 + 0.6 * edgy(vec2(c / 0.5, own + 12.0)));
            edge.core = max(edge.core, smoothstep(-0.5 * px, 0.5 * px, lip - (q * lean - half)) * step(0.0, q * lean) * step(0.001, left));
            var way = vec2(0.0);
            way[1 - side % 2] = sign(q);
            edge.lift += way * select(0.16, 0.05, soft) * left * exp(-abs(q) / 1.4);
            continue;
        }
        let u = a / (RUBBED * deep);
        if c > deep + 3.0 || abs(u) >= 1.0 { continue; }
        // Worn most a little off its middle.
        let off = u + 0.35 * mark.w * (1.0 - u * u);
        let hump = max(1.0 - off * off, 0.0);
        if woven {
            // Threads come out over some length, further in some places than in others.
            let lost = (deep - select(0.0, info.fray, info.kind == CLOTH)) * hump * (0.75 + 0.45 * edgy(vec2(a / 3.1, own)) + 0.2 * edgy(vec2(a / 0.9, own + 3.0)));
            edge.lost[side % 2] = max(edge.lost[side % 2], lost);
            if info.kind == WOOL { edge.d -= 0.9 * lost; }
            continue;
        }
        // Rubbed through in patches, and pushed in a little. Hide wears to a smoother line.
        let fine = 0.6 * edgy(vec2(a / 0.6, own + c / 0.9)) + select(0.4, 0.0, info.kind == HIDE) * edgy(vec2(a / 0.19, own + 3.0 + c / 0.3));
        edge.d -= select(0.22, 0.6, info.kind == RAG) * deep * hump * (0.6 + 0.8 * fine);
        let patchy = 0.55 * edgy(p / 1.9 + own) + 0.3 * edgy(p / 0.6 + own) + 0.25 * edgy(p / 0.2 + own);
        let bare = deep * hump * (0.55 + 0.9 * patchy) - max(edge.d, 0.0);
        edge.core = max(edge.core, 0.8 * smoothstep(-0.12, 0.3, bare));
    }
    return edge;
}

// How far a big tear is from its smooth line, `c` inside the edge. Paper tears along a ragged one,
// hide along a smooth one, and cloth along its threads.
fn strayed(c: f32, salt: f32) -> f32 {
    let much = select(select(1.0, 0.45, info.kind == HIDE), 0.16, info.kind == CLOTH || info.kind == WOOL);
    return much * (2.6 * edgy(vec2(c / 9.0, salt)) + edgy(vec2(c / 2.7, salt + 3.0))
        + 0.35 * edgy(vec2(c / 0.8, salt + 6.0)) + 0.12 * edgy(vec2(c / 0.22, salt + 9.0)));
}

// Big tears, from the edge to anywhere in the picture.
fn ripped(p: vec2<f32>, whole: Edge) -> Edge {
    var edge = whole;
    let px = info.pitch;
    let woven = info.kind == CLOTH || info.kind == WOOL;
    let cut = vec4(p + info.wide, info.size + info.wide - p);
    for (var i = 0; i < 4; i++) {
        let rip = info.rips[i];
        if rip.side < 0.0 { break; }
        let side = i32(rip.side);
        let c = cut[side];
        if c > rip.depth + 6.0 { continue; }
        let line = p[1 - side % 2] - rip.along - rip.lean * c - rip.bend * c * max(c, 0.0) / rip.depth;
        if abs(line) > rip.half + abs(rip.lip) + 14.0 { continue; }
        let q = line - strayed(c, rip.salt);
        let left = clamp(1.0 - c / rip.depth, 0.0, 1.0);
        let half = rip.half * pow(left, 0.85);
        let felt = select(0.0, 0.7 * (1.0 - smoothstep(0.0, 0.3, left)), info.kind == WOOL);
        // A gap finer than a pixel fades away.
        let gap = length(vec2(q, max(c - rip.depth, 0.0))) - half + max(0.5 * px - half, 0.0);
        edge.d = min(edge.d, gap * select(1.0, 1.4, info.kind == RAG) + felt);
        if c < rip.depth && abs(q) - half < abs(edge.beside) - edge.half {
            edge.beside = q;
            edge.half = half;
            edge.axis = side % 2;
        }
        // The side that was pulled lies a little over the other one, and shades it.
        let toward = sign(rip.lip);
        let out = max(abs(q) - half, 0.0);
        if q * toward < 0.0 { edge.dark = max(edge.dark, 0.3 * sqrt(left) * exp(-out / 0.7)); }
        if woven || left <= 0.0 { continue; }
        // There the layers part, and its inside shows as far as the top one came off with the rest.
        let ragged = 0.75 + 0.55 * edgy(vec2(c / 5.0, rip.salt + 12.0)) + 0.3 * edgy(vec2(c / 1.1, rip.salt + 15.0)) + 0.15 * edgy(vec2(c / 0.3, rip.salt + 18.0));
        let bare = abs(rip.lip) * sqrt(left) * select(ragged, 0.35 + 0.2 * ragged, info.kind == HIDE);
        let other = select(0.12, 0.6, info.kind == HIDE);
        edge.core = max(edge.core, smoothstep(-0.5 * px, 0.5 * px, bare * select(other, 1.0, q * toward > 0.0) - out));
    }
    return edge;
}

// The slope of a sheet that big tears let go. What held it flat is gone, so each side of a tear
// curls by itself, like paper that was on a roll: gently over a long way, and more at the tear.
fn warped(p: vec2<f32>) -> vec2<f32> {
    // Stiff sheets spring up, and limp ones hardly do.
    var stiffness = array(1.0, 1.15, 0.8, 0.6, 0.65, 0.35);
    var slope = vec2(0.0);
    let cut = vec4(p + info.wide, info.size + info.wide - p);
    for (var i = 0; i < 4; i++) {
        let rip = info.rips[i];
        if rip.side < 0.0 { break; }
        let side = i32(rip.side);
        let c = max(cut[side], 0.0);
        let line = p[1 - side % 2] - rip.along - rip.lean * c - rip.bend * c * c / rip.depth;
        // Past its end the sheet is whole, and the crest gets rounder.
        // The light changes right at the tear, however ragged it is.
        let past = max(c - rip.depth, 0.0);
        if abs(line) > 2.3 * rip.depth || c > 1.9 * rip.depth { continue; }
        var turn = sign(line);
        // It never strays further than this, so the side is clear beyond.
        if past > 0.0 || abs(line) < 4.1 {
            let q = line - strayed(c, rip.salt);
            turn = select(sign(q), q / sqrt(q * q + past * past + 1e-6), past > 0.0);
        }
        let own = u32(rip.salt * 64.0);
        for (var layer = 0; layer < 2; layer++) {
            let far = layer == 0;
            let reach = rip.depth * select(0.45, 1.7, far) * (0.8 + 0.5 * chance(vec2(layer, 1), own));
            let end = rip.depth * select(1.15, 1.9, far);
            let beside = 1.0 - abs(line) / reach;
            let ahead = 1.0 - c / end;
            if beside <= 0.0 || ahead <= 0.0 { continue; }
            // One side rises more than the other, which may also sink.
            let rise = vec2(chance(vec2(layer, 2), own), chance(vec2(layer, 3), own)) * vec2(0.6, 1.0) + vec2(-0.25, 0.5);
            let sides = select(rise, rise.yx, rip.lip < 0.0);
            let steep = select(0.12, 0.1, far) * mix(sides.x, sides.y, 0.5 + 0.5 * turn) * stiffness[info.kind];
            // The slope of steep * reach / 2 * beside² * ahead².
            var way = vec2(0.0);
            way[1 - side % 2] = -turn * steep * beside * ahead * ahead;
            way[side % 2] = -select(-1.0, 1.0, side < 2) * steep * reach * beside * beside * ahead / end;
            slope += way;
        }
    }
    return slope;
}

// How far inside the sheet a place is.
fn within_sheet(p: vec2<f32>) -> f32 { return edge_at(p).d; }

fn edge_at(p: vec2<f32>) -> Edge {
    // Without a border, the picture ends before the sheet does.
    if info.wide <= 0.0 { return unhurt(2.0 * EDGE); }
    var d = inside(p, vec2(-info.wide), info.size + info.wide, select(0.2, 3.0, info.kind == HIDE || info.kind == RAG));
    if d > EDGE { return ripped(p, unhurt(d)); }
    // Pulp ran out under the frame of the mould. Everything else was cut, by a steady hand or not.
    if info.kind == RAG { d += 0.9 * edgy(p / 13.0) + 0.5 * edgy(p / 3.7) + 0.25 * edgy(p / 1.1) - 0.4; }
    if info.kind == HIDE { d += 1.2 * edgy(p / 55.0) + 0.3 * edgy(p / 12.0); }
    if info.kind >= CLOTH && info.kind != HIDE { d += 0.3 * edgy(p / 38.0); }
    return ripped(p, damaged(p, d));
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
    let edge = edge_at(p);
    let d = edge.d;
    if d < -8.0 {
        // Only the table, out of reach of the shadow and the threads.
        textureStore(worn, id.xy, vec4(0.0, 0.0, 0.0, 1.0));
        textureStore(state, id.xy, vec4(0.0, 0.0, 0.0, 1.0));
        return;
    }
    let cloth = info.kind == CLOTH;
    // Threads are missing further inside where it is worn.
    let frays = cloth && d < 3.0 * info.fray + 2.0 * max(edge.lost.x, edge.lost.y);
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
    var core = edge.core;
    if info.kind == RAG {
        // It is the same pulp all through, so only its coating can come off.
        sheet.w *= 1.0 - core;
        core = 0.0;
    }
    var bent = edge.lift + warped(p);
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
    if cloth && (frays || near < 13.0 * info.bend) {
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
        if frays {
            // A thread falls out if it lies too close to the cut beside it. Those across it stay.
            let cut = min(p + info.wide, info.size + info.wide - p);
            for (var a = 0; a < 2; a++) {
                let b = 1 - a;
                let own = chance(vec2(i32(number[a]), 21 + a), info.salts.x);
                let deep = info.fray * (0.75 + 0.5 * edgy(vec2(p[b] / 21.0, f32(a) + 2.0)));
                let ends = info.fray * (1.1 * own * own - 0.35);
                threads[a] *= step(deep + 1.6 * edge.lost[a], cut[a] + middle[a] * info.yarn[a]) * smoothstep(-0.5 * px, 0.5 * px, cut[b] + ends - edge.lost[b] * (0.9 + 0.8 * own));
            }
            if abs(edge.beside) < 1e8 {
                // A tear breaks the threads across it, each at its own place. Of those along it,
                // some fall out, and some stay in the gap.
                let across = edge.axis;
                let along = 1 - across;
                let owns = vec2(chance(vec2(i32(number[across]), 31), info.salts.x), chance(vec2(i32(number[along]), 32), info.salts.x));
                threads[across] *= smoothstep(-0.5 * px, 0.5 * px, abs(edge.beside) - edge.half * (0.35 + 1.1 * owns.x));
                threads[along] *= max(step(edge.half, abs(edge.beside + middle[along] * info.yarn[along])), step(select(0.75, 0.9, edge.half > 1.0), owns.y));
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
                cover = max(body, max(0.9 * fibre, hairs(p) * (1.0 - smoothstep(0.2, 0.7, max(edge.lost.x, edge.lost.y)))));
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
            // The sides of a tear are not worn round as the edge is.
            let sharp = select(1.0, 0.3, (info.kind == RAG || info.kind == HIDE) && abs(edge.beside) < edge.half + bevel);
            bent += sharp * way / o * info.thick / bevel * clamp(1.0 - d / bevel, 0.0, 1.0);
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
    textureStore(worn, id.xy, vec4(sheet.xy + bent, sheet.z - shade - edge.dark, sheet.w));
    textureStore(state, id.xy, vec4(cover, core, shadow, 1.0));
}
