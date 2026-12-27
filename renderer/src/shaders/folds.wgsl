// The folds of a sheet, for what they do to it in wear.wgsl and for where they move the print in
// shift.wgsl. mount.rs has the numbers. It comes after rough.wgsl and moved.wgsl, for a uniform `info`
// with the size of the picture and `salts`. Lengths are in millimetres.

const DIAGONAL = 3u;
// How steep the halves of a folded sheet stand, and over which length they come down to rest.
const TILT = 0.049;
const REST = 75.0;

struct Folds {
    // Lean and offset of the first fold, then of the second.
    skew: vec4<f32>,
    // A point on a diagonal fold, and its direction.
    slant: vec4<f32>,
    // As in FOLDS of mount.rs.
    kind: u32,
    upright: u32,
    // Half the width of a fold.
    bend: f32,
    // How deep a fold is, from flat (0) to its own depth (1).
    crease: f32,
    // How steep its ridge is.
    ridge: f32,
}

fn creased(at: vec2<f32>) -> f32 { return rough(at, info.salts.y); }

fn fold_count(own: Folds) -> u32 { return select(0u, select(1u, 2u, own.kind == 2u), own.kind > 0u); }

struct Fold {
    // Distance from it, the place along it, and the direction across it.
    at: f32,
    t: f32,
    across: vec2<f32>,
}

// How far a fold drifts from its line, for a place `t` along it. Far away, that makes no difference.
fn drifts(at: f32, t: f32, own: Folds, much: vec2<f32>, layer: vec2<f32>) -> f32 {
    if abs(at) > 14.0 * own.bend + 4.0 { return 0.0; }
    return much.x * creased(vec2(t / 58.0, layer.x)) + much.y * creased(vec2(t / 15.0, layer.y));
}

fn fold(p: vec2<f32>, own: Folds, second: bool) -> Fold {
    if own.kind == DIAGONAL {
        let way = own.slant.zw;
        let across = vec2(-way.y, way.x);
        let t = dot(p - own.slant.xy, way);
        // Nothing guides a diagonal fold, so it drifts more than one from edge to edge.
        let at = dot(p - own.slant.xy, across);
        return Fold(at + drifts(at, t, own, vec2(1.4, 0.3), vec2(31.0, 35.0)), t, across);
    }
    // The first fold halves the longer side.
    let swap = own.upright != 0u;
    let q = select(p - 0.5 * info.size, (p - 0.5 * info.size).yx, swap);
    let straight = q.x - own.skew.y + own.skew.x * q.y;
    let first = straight + drifts(straight, q.y, own, vec2(0.7, 0.2), vec2(11.0, 16.0));
    if !second { return Fold(first, q.y, select(vec2(1.0, 0.0), vec2(0.0, 1.0), swap)); }
    // The second goes through both layers at once, so its halves mirror each other.
    let out = abs(first);
    let at = q.y - own.skew.w - own.skew.z * out;
    return Fold(at + drifts(at, out, own, vec2(0.7, 0.2), vec2(21.0, 26.0)), q.x, select(vec2(0.0, 1.0), vec2(1.0, 0.0), swap));
}

// Half the width of a fold. It was pressed harder in some places than in others.
fn fold_width(f: Fold, own: Folds, index: u32) -> f32 {
    return own.bend * (1.0 + 0.35 * creased(vec2(f.t / 34.0, 40.0 + f32(index))));
}

// How high a fold stands `at` millimetres beside it, and its slope across.
fn folded(at: f32, w: f32, own: Folds) -> vec2<f32> {
    let u = at / w;
    let far = abs(at);
    // The halves do not lie flat again.
    let fall = exp(-far / REST);
    var slope = own.crease * clamp(u, -1.0, 1.0) * TILT * fall;
    // Its integral, from the fold on. The mean of a sheet stays about where it was.
    let near = min(far, w);
    var high = own.crease * TILT * (0.5 * near * near / w + REST * (exp(-near / REST) - fall) - 0.5 * REST);
    if abs(u) <= 9.0 {
        // And between them there is a ridge.
        let ridge = own.crease * own.ridge * exp(0.5 - 0.5 * u * u);
        slope += u * ridge;
        high -= w * ridge;
    }
    return vec2(high, slope);
}

fn move_folds(at: Place, own: Folds) -> Moved {
    var sum = Moved(0.0, vec2(0.0), vec2(0.0), vec2(0.0));
    for (var i = 0u; i < fold_count(own); i++) {
        let f = fold(at.p, own, i == 1u);
        let shape = folded(f.at, fold_width(f, own, i), own);
        sum.high += shape.x;
        sum.slope += shape.y * f.across;
    }
    return sum;
}
