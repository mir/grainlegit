// What a border and folds do to a sheet, before a picture is printed on it: they bend it, take its
// coating off, and cut its threads. mount.rs has the numbers. It comes after random.wgsl and
// rough.wgsl, and after limp.wgsl or stiff.wgsl. Lengths are in millimetres.
//
// The picture is straight on the pixels, and the sheet lies a little askew under it. `e` is a place
// from the corner of the picture, and `p` the same place on the sheet.

const PLASTIC = 0u;
const BARYTA = 1u;
const RAG = 2u;
const CLOTH = 3u;
const WOOL = 4u;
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
    // Whether big tears are those of a sheet that was pulled apart, each kind in its own way.
    stretched: u32,
    // Not zero if this comes after limp.wgsl.
    limp: u32,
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
    // How deep inside a big tear it is, and what is left of that tear there, from 1 at the edge to 0.
    c: f32,
    left: f32,
    salt: f32,
    // How much its side slopes down there. Towards the end of a tear the sheet is not parted yet.
    round: f32,
}

fn unhurt(d: f32) -> Edge { return Edge(d, 0.0, vec2(0.0), 0.0, vec2(0.0), 1e9, 0.0, 0, 0.0, 0.0, 0.0, 1.0); }

// Short tears and rubbed places that handling leaves on the sides of a sheet.
fn damaged(p: vec2<f32>, whole: f32) -> Edge {
    var edge = unhurt(whole);
    let px = info.pitch;
    let woven = info.kind == CLOTH || info.kind == WOOL;
    // It bends without a sharp ridge.
    let soft = info.kind == RAG;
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
                edge.left = 0.0;
            }
            if woven { continue; }
            // The layers part on one side of it.
            let lean = sign(mark.w);
            let lip = 0.09 * deep * sqrt(left) * (0.75 + 0.6 * edgy(vec2(c / 0.5, own + 12.0)));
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
        // Rubbed through in patches, and pushed in a little.
        let fine = 0.6 * edgy(vec2(a / 0.6, own + c / 0.9)) + 0.4 * edgy(vec2(a / 0.19, own + 3.0 + c / 0.3));
        edge.d -= select(0.22, 0.6, info.kind == RAG) * deep * hump * (0.6 + 0.8 * fine);
        let patchy = 0.55 * edgy(p / 1.9 + own) + 0.3 * edgy(p / 0.6 + own) + 0.25 * edgy(p / 0.2 + own);
        let bare = deep * hump * (0.55 + 0.9 * patchy) - max(edge.d, 0.0);
        edge.core = max(edge.core, 0.8 * smoothstep(-0.12, 0.3, bare));
    }
    return edge;
}

// How far a big tear is from its smooth line, `c` inside the edge. Paper tears along a ragged one,
// and cloth along its threads.
fn strayed(c: f32, salt: f32) -> f32 {
    let much = select(1.0, 0.16, info.kind == CLOTH || info.kind == WOOL);
    return much * (2.6 * edgy(vec2(c / 9.0, salt)) + edgy(vec2(c / 2.7, salt + 3.0))
        + 0.35 * edgy(vec2(c / 0.8, salt + 6.0)) + 0.12 * edgy(vec2(c / 0.22, salt + 9.0)));
}

// The place of the thread through `p` along one axis, in millimetres.
fn thread_at(p: vec2<f32>, axis: i32) -> f32 {
    let q = p - info.moved - 0.5 * info.size;
    let e = p - info.moved - info.turn * vec2(q.y, -q.x);
    return hung(e)[axis] * info.yarn[axis];
}

// A tear stays with one thread for some millimetres, and then crosses to another close by: at once
// where it breaks them, or on a slant.
fn stepped(c: f32, salt: f32) -> f32 {
    let at = c / 6.5;
    let step = i32(floor(at));
    let own = u32(salt * 64.0);
    let here = 2.0 * chance(vec2(step, 51), own) - 1.0;
    let next = 2.0 * chance(vec2(step + 1, 51), own) - 1.0;
    let slant = chance(vec2(step, 52), own);
    let t = smoothstep(0.8 - 0.6 * slant * slant, 1.0, fract(at));
    return 1.4 * mix(here * here * here, next * next * next, t) + 0.12 * edgy(vec2(c / 0.8, salt));
}

// How far beside a big tear a place is, for its distance `line` from the smooth line.
fn beside_rip(p: vec2<f32>, rip: Rip, c: f32, line: f32) -> f32 {
    if info.stretched == 0u { return line - strayed(c, rip.salt); }
    if info.kind == CLOTH {
        let side = i32(rip.side);
        let axis = 1 - side % 2;
        // Where it began, so that it follows the threads from there.
        var root = vec2(rip.along);
        root[side % 2] = select(info.size[side % 2] + info.wide, -info.wide, side < 2);
        let from_it = thread_at(p, axis) - thread_at(root, axis);
        return from_it + (line - p[axis] + rip.along) - stepped(c, rip.salt);
    }
    // Felt has no threads to follow, and comes apart wherever it is thin.
    return line - 0.9 * edgy(vec2(c / 7.0, rip.salt)) - 0.45 * edgy(vec2(c / 2.2, rip.salt + 3.0)) - 0.15 * edgy(vec2(c / 0.6, rip.salt + 6.0));
}

// Half the width of a big tear. Pulled sheets stay open. Threads hold a tear in cloth together at
// its end.
fn opened(rip: Rip, c: f32, left: f32) -> f32 {
    if info.stretched == 0u { return rip.half * pow(left, 0.85); }
    let uneven = 1.0 + 0.3 * edgy(vec2(c / 4.5, rip.salt + 21.0));
    return rip.half * pow(left, select(0.7, 0.6, info.kind == CLOTH)) * uneven;
}

// Fibres that a tear pulled out of its sides. Some still hold both together, most near its end.
fn strands(edge: Edge, long: f32, thick: f32, often: f32) -> f32 {
    const APART = 0.32;
    let cell = i32(floor(edge.c / APART));
    var cover = 0.0;
    for (var s = 0; s < 2; s++) {
        // From roots a little inside.
        let out = edge.half - select(-1.0, 1.0, s == 0) * edge.beside + 0.5;
        if out < 0.0 || out > 2.0 * edge.half + 1.0 { continue; }
        for (var k = -5; k <= 5; k++) {
            let at = vec2(cell + k, 90 + 4 * s);
            let own = u32(edge.salt * 64.0);
            let r = chance(at, own);
            let holds = r > 1.0 - often * (0.1 + (1.0 - edge.left) * (1.0 - edge.left));
            let reach = select(0.5 + long * r * r, 2.0 * edge.half + 1.0, holds);
            if out > reach { continue; }
            let lean = 1.0 * (chance(at + vec2(0, 1), own) - 0.5);
            let curl = select(0.5, 0.1, holds) * (chance(at + vec2(0, 2), own) - 0.5);
            let root = (f32(at.x) + chance(at + vec2(0, 3), own)) * APART;
            let n = edge.c - root - out * (lean + curl * out);
            let turn = lean + 2.0 * curl * out;
            let own_thick = thick * select(1.0 - 0.6 * out / reach, 0.8, holds);
            let far = abs(n) / sqrt(1.0 + turn * turn);
            let share = clamp((own_thick - far) / info.pitch + 0.5, 0.0, 1.0) * min(1.0, 2.0 * own_thick / info.pitch);
            cover = max(cover, share);
        }
    }
    return cover;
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
        let q = beside_rip(p, rip, c, line);
        let left = clamp(1.0 - c / rip.depth, 0.0, 1.0);
        let half = opened(rip, c, left);
        let felt = select(0.0, 0.7 * (1.0 - smoothstep(0.0, 0.3, left)), info.kind == WOOL);
        // A gap finer than a pixel fades away.
        let gap = length(vec2(q, max(c - rip.depth, 0.0))) - half + max(0.5 * px - half, 0.0);
        let near = gap * select(1.0, 1.4, info.kind == RAG) + felt;
        if info.stretched != 0u && near < edge.d {
            edge.round = smoothstep(0.0, 0.5, left);
        }
        edge.d = min(edge.d, near);
        if c < rip.depth && abs(q) - half < abs(edge.beside) - edge.half {
            edge.beside = q;
            edge.half = half;
            edge.axis = side % 2;
            edge.c = c;
            edge.left = left;
            edge.salt = rip.salt;
        }
        // The side that was pulled lies a little over the other one, and shades it.
        let toward = sign(rip.lip);
        let out = max(abs(q) - half, 0.0);
        if q * toward < 0.0 { edge.dark = max(edge.dark, select(0.3, 0.12, info.stretched != 0u) * sqrt(left) * exp(-out / 0.7)); }
        if woven || left <= 0.0 { continue; }
        // There the layers part, and its inside shows as far as the top one came off with the rest.
        let ragged = 0.75 + 0.55 * edgy(vec2(c / 5.0, rip.salt + 12.0)) + 0.3 * edgy(vec2(c / 1.1, rip.salt + 15.0)) + 0.15 * edgy(vec2(c / 0.3, rip.salt + 18.0));
        let bare = abs(rip.lip) * sqrt(left) * ragged;
        edge.core = max(edge.core, smoothstep(-0.5 * px, 0.5 * px, bare * select(0.12, 1.0, q * toward > 0.0) - out));
    }
    return edge;
}

// The slope of the creases that the pull left past the end of a tear, for a place ahead of that end
// and beside it. They are few, soft and uneven, and the sheet is flat again where they would meet.
fn drawn(at: vec2<f32>, rip: Rip, own: u32) -> vec2<f32> {
    // Limp sheets fall flat again, and felt takes up the pull inside.
    let much = select(0.07, 0.04, info.kind == WOOL);
    let size = 4.0 + 0.22 * rip.depth;
    if dot(at, at) > 9.0 * size * size { return vec2(0.0); }
    var slope = vec2(0.0);
    for (var i = 0; i < 3; i++) {
        // One goes on where the tear was heading, and the others to either side of it.
        let spread = array(0.0, 0.75, -0.75)[i] + 0.7 * (chance(vec2(i, 71), own) - 0.5);
        let way = vec2(cos(spread), sin(spread));
        let long = size * (0.6 + 0.8 * chance(vec2(i, 72), own));
        let t = dot(at, way);
        if t <= 0.0 || t > 2.0 * long { continue; }
        // It bends a little on its way, and gets wider and lower.
        let bow = 0.6 * (chance(vec2(i, 73), own) - 0.5) / size;
        let n = dot(at, vec2(-way.y, way.x)) - bow * t * t - 0.5 * edgy(vec2(t / 6.0, rip.salt + 31.0 + 3.0 * f32(i)));
        let wide = 0.9 + 0.22 * t;
        let u = n / wide;
        let along = smoothstep(0.0, 0.45 * long, t) * (1.0 - smoothstep(0.6 * long, 2.0 * long, t));
        let high = (0.35 + 0.65 * chance(vec2(i, 74), own)) * select(-1.0, 1.0, chance(vec2(i, 75), own) < 0.6);
        slope += vec2(-way.y, way.x) * much * high * along * u * exp(0.5 - 0.5 * u * u);
    }
    return slope;
}

// The slope of a sheet that big tears let go. What held it flat is gone, so each side of a tear
// curls by itself, like paper that was on a roll: gently over a long way, and more at the tear.
fn warped(p: vec2<f32>) -> vec2<f32> {
    // Stiff sheets spring up, and limp ones hardly do.
    var stiffness = array(1.0, 1.15, 0.8, 0.6, 0.35);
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
        if past > 0.0 || abs(line) < select(4.1, 14.0, info.stretched != 0u) {
            let q = beside_rip(p, rip, c, line);
            turn = select(sign(q), q / sqrt(q * q + past * past + 1e-6), past > 0.0);
        }
        let own = u32(rip.salt * 64.0);
        if info.stretched != 0u {
            let ahead = drawn(vec2(c - rip.depth, line), rip, own);
            slope[side % 2] += select(-1.0, 1.0, side < 2) * ahead.x;
            slope[1 - side % 2] += ahead.y;
        }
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
    var d = inside(p, vec2(-info.wide), info.size + info.wide, select(0.2, 3.0, info.kind == RAG));
    if d > EDGE { return ripped(p, unhurt(d)); }
    // Pulp ran out under the frame of the mould. Everything else was cut, by a steady hand or not.
    if info.kind == RAG { d += 0.9 * edgy(p / 13.0) + 0.5 * edgy(p / 3.7) + 0.25 * edgy(p / 1.1) - 0.4; }
    if info.kind >= CLOTH { d += 0.3 * edgy(p / 38.0); }
    return ripped(p, damaged(p, d));
}

// How deep the threads beside a cut fell out, for a place along it. `axis` is the one across it.
fn bared(at: f32, axis: i32) -> f32 {
    return 0.55 * info.fray * (1.0 + 0.7 * edgy(vec2(at / 23.0, f32(axis) + 2.0)) + 0.35 * edgy(vec2(at / 6.0, f32(axis) + 5.0)));
}

// How much of the threads of each kind the weave still has. They end behind the fringe and the
// sides of a tear, where loose_yarn draws them one by one.
fn cut_threads(p: vec2<f32>, edge: Edge, middle: vec2<f32>, number: vec2<f32>) -> vec2<f32> {
    var threads = vec2(1.0);
    let px = info.pitch;
    let cut = min(p + info.wide, info.size + info.wide - p);
    let deep = vec2(bared(p.y, 0), bared(p.x, 1)) + 1.6 * edge.lost;
    for (var a = 0; a < 2; a++) {
        let b = 1 - a;
        let own = chance(vec2(i32(number[a]), 21 + a), info.salts.x);
        threads[a] *= step(deep[a], cut[a] + middle[a] * info.yarn[a]);
        // Those that end at the cut go on as the fringe.
        threads[a] *= smoothstep(-0.5 * px, 0.5 * px, cut[b] + 0.25 * own - deep[b] + 0.35);
    }
    if abs(edge.beside) < 1e8 {
        let own = chance(vec2(i32(number[edge.axis]), 31), info.salts.x);
        threads *= smoothstep(-0.5 * px, 0.5 * px, abs(edge.beside) - edge.half * (0.85 + 0.35 * own));
    }
    return threads;
}

// A loose thread at a place: how much of a pixel it covers, its slope, and its light.
struct Yarn {
    cover: f32,
    slope: vec2<f32>,
    light: f32,
}

// A round, twisted thread: `n` beside its middle, `t` along it.
fn spun(n: f32, t: f32, half: f32, across: vec2<f32>) -> Yarn {
    let px = info.pitch;
    let share = clamp((half - abs(n)) / px + 0.5, 0.0, 1.0) * min(1.0, 2.0 * half / px);
    if share <= 0.0 { return Yarn(0.0, vec2(0.0), 0.0); }
    let u = clamp(n / half, -0.95, 0.95);
    // What a pixel shows of its shape.
    let seen = smoothstep(0.7, 2.0, 2.0 * half / px);
    // Its fibres wind around it.
    let ply = sin(TAU * (t / (5.0 * half) + 0.45 * u));
    let bulge = 0.5 * dot(across, LAMP) * u;
    return Yarn(share, 0.5 * across * u * seen, seen * (1.6 * bulge + 0.55 * ply * (1.0 - u * u) - 0.9 * u * u));
}

fn onto(under: Yarn, top: Yarn) -> Yarn {
    if top.cover <= 0.0 { return under; }
    return Yarn(max(under.cover, top.cover), mix(under.slope, top.slope, top.cover), mix(under.light, top.light, top.cover));
}

fn wavy(t: f32, seed: f32) -> f32 {
    return sin(1.7 * t + 6.3 * seed) + 0.5 * sin(3.9 * t + 17.0 * seed);
}

// The threads that a cut or a tear let go: a fringe of all that end at the cut, long ones that came
// out and curl beside it, and those that still cross a tear. Each depends only on its own number.
fn loose_yarn(p: vec2<f32>, edge: Edge) -> Yarn {
    var all = Yarn(0.0, vec2(0.0), 0.0);
    let salt = info.salts.x;
    let cut = vec4(p + info.wide, info.size + info.wide - p);
    for (var side = 0; side < 4; side++) {
        let c = cut[side];
        // No loose thread is long enough to turn back further than this.
        if c > 5.0 || c < -7.0 { continue; }
        // `b` is the axis across this side, and `a` the one along it.
        let b = side % 2;
        let a = 1 - b;
        var outward = vec2(0.0);
        outward[b] = select(1.0, -1.0, side < 2);
        let gauge = info.yarn[a];
        let along = p[a];
        let limit = info.size[a] + info.wide;
        let cell = i32(floor(along / gauge));
        // How far outside the weave this is. No thread of the fringe is longer than this allows.
        var out = 1.6 * edge.lost[b] + 0.35 - c;
        // As deep as threads ever fall out.
        var fringed = out > -1.13 * info.fray && out < 2.5 * info.fray + 0.35;
        if fringed {
            out += bared(along, b);
            fringed = out > 0.0;
        }
        var leans = 0.0;
        if fringed { leans = 0.75 * edgy(vec2(along / 4.0, 41.0 + f32(side))); }
        for (var k = -5; k <= 5 && fringed; k++) {
            let id = cell + k;
            let r = vec4(chance(vec2(id, 300 + side), salt), chance(vec2(id, 310 + side), salt), chance(vec2(id, 320 + side), salt), chance(vec2(id, 330 + side), salt));
            let root = (f32(id) + 0.5 + 0.3 * (r.x - 0.5)) * gauge;
            if root < -info.wide + 0.6 || root > limit - 0.6 { continue; }
            let long = info.fray * (0.45 + 0.75 * r.y + 1.3 * pow(r.z, 5.0)) + 0.35;
            if out >= long { continue; }
            // Neighbours lean together in clumps, and each strays by itself.
            let clump = (floor(root / (3.3 * gauge)) + 0.5) * 3.3 * gauge;
            let t = out / long;
            let gather = 0.55 * (clump - root) * smoothstep(0.15, 1.0, t) * step(0.35, r.w);
            let sway = leans + 0.7 * (r.x - 0.5);
            let shift = gather + sway * out * (0.35 + 0.35 * t) + 0.055 * wavy(out * 1.6, r.w) * out;
            let turn = sway * (0.35 + 0.7 * t) + 0.12 * cos(2.7 * out + 6.3 * r.w);
            let n = (along - root - shift) / sqrt(1.0 + turn * turn);
            var across = vec2(0.0);
            across[a] = 1.0;
            let half = 0.31 * gauge * (1.0 - 0.35 * t) * (0.8 + 0.4 * r.z);
            // It comes undone at its end, where thinner strands spread out.
            let undone = smoothstep(0.55, 1.0, t);
            var main = spun(n, out, half * (1.0 - 0.6 * undone), across);
            main.cover *= smoothstep(0.0, 0.6, out);
            all = onto(all, main);
            if undone <= 0.0 { continue; }
            let spread = undone * undone * half * 2.0;
            if t < 0.82 + 0.18 * r.x { all = onto(all, spun(n - (0.4 + 1.6 * r.y) * spread, out, 0.17 * half, across)); }
            if t < 0.75 + 0.25 * r.w { all = onto(all, spun(n + (0.3 + 1.8 * r.z) * spread, out, 0.14 * half, across)); }
        }
        // Long threads, at most one every few millimetres.
        const APART = 7.5;
        const STEPS = 15;
        let far = i32(floor(along / APART));
        for (var k = -1; k <= 1; k++) {
            let id = far + k;
            if chance(vec2(id, 400 + side), salt) > 0.62 { continue; }
            let r = vec2(chance(vec2(id, 410 + side), salt), chance(vec2(id, 420 + side), salt));
            var at = vec2(0.0);
            at[a] = (f32(id) + r.x) * APART;
            if at[a] < -info.wide + 2.0 || at[a] > limit - 2.0 { continue; }
            at[b] = select(info.size[b] + info.wide, -info.wide, side < 2) - outward[b];
            // None is longer than the way to the next place for one.
            let stride = 0.34 + 0.16 * r.y;
            var angle = atan2(outward.y, outward.x) + 1.7 * (r.y - 0.5);
            let bend = (chance(vec2(id, 430 + side), salt) - 0.5) * 1.1;
            let thick = 0.24 * gauge * (0.6 + 0.5 * r.x);
            for (var s = 0; s < STEPS; s++) {
                // What is left of it does not reach this place.
                if distance(p, at) > f32(STEPS - s) * stride + 0.5 { break; }
                angle += bend + 0.8 * (chance(vec2(id * 16 + s, 440 + side), salt) - 0.5);
                let way = stride * vec2(cos(angle), sin(angle));
                let u = clamp(dot(p - at, way) / (stride * stride), 0.0, 1.0);
                let across = vec2(-way.y, way.x) / stride;
                let from_it = p - at - u * way;
                if dot(from_it, from_it) < 0.25 {
                    all = onto(all, spun(sign(dot(from_it, across)) * length(from_it), stride * (f32(s) + u), thick * (1.0 - 0.045 * f32(s)), across));
                }
                at += way;
            }
        }
    }
    // Not beside the fringe, where a tear begins.
    if edge.left > 0.0 && edge.c > 0.9 * info.fray && abs(edge.beside) < edge.half + 1.2 {
        all = onto(all, Yarn(strands(edge, 1.7, 0.2 * info.yarn.x, 0.28), vec2(0.0), 0.0));
    }
    return all;
}

// Short fibres that surround felted wool like mist, for a place `d` inside its edge.
fn halo(p: vec2<f32>, d: f32) -> f32 {
    let out = 0.5 - d;
    if out > 1.9 { return 0.0; }
    if out < 0.0 { return 1.0; }
    let a = rough(turned(0.5) * p / vec2(0.10, 0.5), info.salts.x);
    let b = rough(turned(-0.6) * p / vec2(0.10, 0.5), info.salts.y);
    let c = rough(turned(1.5) * p / vec2(0.09, 0.4), info.salts.x + 9u);
    let line = max(max(1.0 - 4.5 * abs(a), 1.0 - 4.5 * abs(b)), 1.0 - 4.5 * abs(c));
    let reach = 0.75 + 0.35 * edgy(p / 1.3) + 0.25 * edgy(p / 4.0);
    let fall = 1.0 - smoothstep(0.1, reach + 0.55, out);
    let solid = 1.0 - smoothstep(0.25, 0.85, out + 0.25 * a);
    return clamp(max(solid, fall * (0.32 + 0.9 * max(line, 0.0)) * smoothstep(0.0, 0.35, fall)), 0.0, 1.0);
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
    let pulled_apart = info.stretched != 0u && edge.left > 0.0;
    if cloth && pulled_apart && abs(edge.beside) < edge.half {
        // Broken threads hang into the gap, each its own way.
        let out = edge.half - abs(edge.beside);
        var hang = vec2(0.0);
        hang[edge.axis] = 0.9 * out * (edgy(vec2(edge.c / 1.4, 23.0)) + 0.5 * edgy(vec2(edge.c / 0.5, 27.0)));
        let last = vec2<i32>(textureDimensions(made)) - 1;
        point = clamp(point + vec2<i32>(round(clamp(hang, vec2(-info.fray), vec2(info.fray)) / px)), vec2(0), last);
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
        bent += f.across * clamp(u, -1.0, 1.0) * 0.049 * exp(-abs(f.at) / 75.0);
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
        let brittle = select(1.0, 0.55, info.kind == PLASTIC);
        let flaked = w * (2.6 * brittle * hard - 0.45) * (0.8 + 0.8 * jagged);
        sheet.w *= 1.0 - smoothstep(-0.5 * px, 0.5 * px, flaked - abs(f.at + 0.3 * w * jagged));
        let torn = w * (2.4 * hard - 1.55) * (0.9 + 0.9 * jagged);
        core = max(core, smoothstep(-0.5 * px, 0.5 * px, torn - abs(f.at)));
        cover = min(cover, 1.0 - smoothstep(-0.5 * px, 0.5 * px, 0.6 * torn - 0.2 * w - abs(f.at)));
    }

    var fringe = 0.0;
    if d < EDGE {
        if frays && LIMP {
            threads *= cut_threads(p, edge, middle, number);
            fringe = 0.6 * info.fray;
        } else if frays {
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
                if pulled_apart {
                    // Those across it break where they were weakest, so some ends are long, and at
                    // its end some still hold. Those along it slide out of the loose sides too.
                    let holds = owns.x > 1.0 - 0.7 * smoothstep(0.5, 0.0, edge.left);
                    let ends = smoothstep(-0.5 * px, 0.5 * px, abs(edge.beside) - edge.half * (0.05 + 1.1 * owns.x));
                    threads[across] *= select(ends, 1.0, holds);
                    let loose_to = edge.half + 1.8 * info.yarn[along] * owns.y * sqrt(edge.left);
                    threads[along] *= max(step(loose_to, abs(edge.beside + middle[along] * info.yarn[along])), step(0.95, owns.y));
                } else {
                    threads[across] *= smoothstep(-0.5 * px, 0.5 * px, abs(edge.beside) - edge.half * (0.35 + 1.1 * owns.x));
                    threads[along] *= max(step(edge.half, abs(edge.beside + middle[along] * info.yarn[along])), step(select(0.75, 0.9, edge.half > 1.0), owns.y));
                }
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
                var loose_hair = hairs(p);
                if LIMP {
                    // A tear stays open.
                    let clear = smoothstep(edge.half, edge.half + 0.8, abs(edge.beside));
                    loose_hair = max(clear * halo(p, d), 0.35 * loose_hair);
                }
                cover = max(body, max(0.9 * fibre, loose_hair * (1.0 - smoothstep(0.2, 0.7, max(edge.lost.x, edge.lost.y)))));
                fringe = 0.5;
            }
            if info.kind == WOOL && pulled_apart && edge.c > 0.0 && abs(edge.beside) < edge.half + 1.0 {
                cover = max(cover, strands(edge, 0.9 * info.fray, 0.05, 0.4));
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
            var sharp = select(1.0, 0.3, info.kind == RAG && abs(edge.beside) < edge.half + bevel);
            if info.stretched != 0u { sharp = min(sharp, edge.round); }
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
    if LIMP && cloth && d < 5.5 && info.wide > 0.0 {
        let over = loose_yarn(p, edge);
        // They lie on the cloth and on the table, and shade both.
        var below = 0.0;
        if over.cover < 1.0 { below = loose_yarn(p - vec2(0.28, 0.34), edge).cover * (1.0 - over.cover); }
        sheet.z -= 0.22 * below * cover;
        shadow = 0.45 * below;
        sheet = mix(sheet, vec4(over.slope, 0.05 + 0.1 * over.light, 1.0), over.cover);
        cover = max(cover, over.cover);
    }
    if cover < 1.0 {
        let high = 0.4 + info.thick;
        shadow = max(shadow, 0.36 * smoothstep(-0.5 - 1.1 * high, 0.3 + 0.7 * high, within_sheet(p - vec2(0.9, 1.1) * high) - 0.7 * fringe));
    }
    // As the makers of sheets shade a slope.
    let shade = 0.4 * dot(bent, LAMP);
    textureStore(worn, id.xy, vec4(sheet.xy + bent, sheet.z - shade - edge.dark, sheet.w));
    textureStore(state, id.xy, vec4(cover, core, shadow, 1.0));
}
