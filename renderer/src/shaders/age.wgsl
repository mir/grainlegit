// What years behind glass or in an album did to paper, for each pixel. It comes after years.wgsl.

struct Crack {
    from_: vec2<f32>,
    to: vec2<f32>,
    births: vec2<f32>,
    unused: vec2<f32>,
}

@group(0) @binding(9) var pieces: texture_2d<f32>;
@group(0) @binding(10) var<storage, read> cracks: array<Crack>;
@group(0) @binding(11) var<storage, read> cells: array<u32>;

const GLASS = 1u;
const PIECE = 0.5;
const CELL = 2.0;
const NEAR = 1.5;
// What a piece that came off leaves of the lower layers beside it.
const RIM = 0.11;
// Half the width of a crack that is as old as it gets.
const OPEN = 0.075;
// RMS slopes, as fractions of a half, of a surface that glass pressed, of gelatin that swelled and dried,
// of torn gelatin, and of the bare base.
const PRESSED = 0.19;
const SWOLLEN = 0.3;
const TORN = 0.62;
const BARE = 0.42;

fn behind_glass(q: vec2<f32>) -> Aged {
    var now = unaged();
    let map = field(q);
    let touch = vec2(map.dx.x, map.dy.x);
    let steep = max(length(touch), 0.004);
    // How far inside its contact a place is. Its line wanders where dust and texture hold it up.
    let ragged = 0.9 * own(q / 5.0, 1u) + 0.5 * own(q / 1.7, 2u) + 0.22 * own(q / 0.55, 3u) + 0.08 * own(q / 0.18, 4u);
    let inside_ = (years.age - map.value.x) / steep + ragged;
    if inside_ < -1.0 { return now; }
    // A little air stays caught, most where it stuck last.
    let bubble = own(q / 1.3, 5u) + 0.4 * own(q / 0.45, 6u) - 0.62 - 0.08 * max(inside_, 0.0);
    let stuck = past(inside_) * (1.0 - past(bubble * 0.6));
    now.surface = vec2(PRESSED + 0.05 * own(q / 9.0, 7u), 0.92 * stuck);
    now.texture_ = 1.0 - 0.85 * stuck;
    // Soft gelatin was pushed out to a low rim.
    let out = -touch / steep;
    let rim = inside_ / 0.3;
    now.slope += out * 0.05 * rim * exp(0.5 - 0.5 * rim * rim);

    // What touched for long enough tears. Its middle did so for longest.
    let held_ = touch + vec2(map.dx.y, map.dy.y);
    let torn_steep = max(length(held_), 0.004);
    let jag = 1.1 * own(q / 2.6, 8u) + 0.6 * own(q / 0.9, 9u) + 0.3 * own(q / 0.3, 10u) + 0.1 * own(q / 0.1, 11u);
    let deep = min((years.age - map.value.x - map.value.y) / torn_steep, 6.0) + jag;
    if deep < -1.0 { return now; }
    // The top layer goes first: cyan, then magenta, then yellow, each a little further inside.
    let second = 0.05 + 0.16 * (0.5 + 0.5 * own(q / 0.8, 12u));
    let third = second + 0.04 + 0.16 * (0.5 + 0.5 * own(q / 0.7, 13u));
    let off = vec3(past(deep), past(deep - second), past(deep - third));
    now.dyes = 1.0 - off;
    now.bare = off.z;
    now.surface = mix(now.surface, vec2(mix(TORN, BARE, off.z), 1.0), off.x);
    now.texture_ = mix(now.texture_, 0.35, off.x);
    let edge = 2.0 * max(years.pixel, 0.12);
    let steps = exp(-abs(deep) / edge) + exp(-abs(deep - third) / edge);
    now.slope -= held_ / torn_steep * -0.16 * min(steps, 1.0);
    return now;
}

// The cracks around a place.
struct Broken {
    // How far the closest one is, which way that is, and for how long it has been there.
    d: f32,
    away: vec2<f32>,
    years: f32,
    // How much of the pixel they cover, and how much air got in through them.
    gap: f32,
    air: f32,
}

fn broken(q: vec2<f32>, low: u32, high: u32) -> Broken {
    var all = Broken(1e3, vec2(0.0), 0.0, 0.0, 0.0);
    for (var i = low; i < high; i++) {
        let crack = cracks[cells[i]];
        let along = crack.to - crack.from_;
        let t = clamp(dot(q - crack.from_, along) / max(dot(along, along), 1e-9), 0.0, 1.0);
        let since = years.age - mix(crack.births.x, crack.births.y, t);
        if since <= 0.0 { continue; }
        let from_it = q - crack.from_ - t * along;
        let d = length(from_it);
        // The gelatin goes on shrinking, ever more slowly.
        let half = OPEN * sqrt(min(since / 0.6, 1.0)) * (0.75 + 0.35 * own(q / 1.6, 20u));
        all.gap = max(all.gap, clamp((half - d) / years.pixel + 0.5, 0.0, 1.0) * min(1.0, 2.0 * half / years.pixel));
        all.air = max(all.air, exp(-d / 0.42) * (1.0 - exp(-6.0 * since)));
        if d < all.d {
            all.d = d;
            all.away = from_it / max(d, 1e-4);
            all.years = since;
        }
    }
    return all;
}

// When the piece at a place comes off. Its sides are the cracks themselves, not those of the map: this
// takes a node close by that no crack parts from the place.
fn comes_off(q: vec2<f32>, low: u32, high: u32) -> f32 {
    let at = q / PIECE - 0.5;
    let corner = floor(at);
    let last = vec2<i32>(textureDimensions(pieces)) - 1;
    let toward = select(vec2(1.0), vec2(-1.0), at - corner >= vec2(0.5));
    let first = corner + step(vec2(0.5), at - corner);
    var found = textureLoad(pieces, clamp(vec2<i32>(first), vec2(0), last), 0).x;
    for (var k = 0; k < 4; k++) {
        let other = first + toward * vec2(f32(k % 2), f32(k / 2));
        let to = (other + 0.5) * PIECE - q;
        var parted = false;
        for (var i = low; i < high && !parted; i++) {
            let crack = cracks[cells[i]];
            let r = crack.to - crack.from_;
            let area = to.x * r.y - to.y * r.x;
            let from_ = crack.from_ - q;
            let t = (from_.x * r.y - from_.y * r.x) / area;
            let u = (from_.x * to.y - from_.y * to.x) / area;
            parted = abs(area) > 1e-9 && t >= 0.0 && t <= 1.0 && u >= 0.0 && u <= 1.0;
        }
        if !parted {
            found = textureLoad(pieces, clamp(vec2<i32>(other), vec2(0), last), 0).x;
            break;
        }
    }
    return found;
}

fn in_album(q: vec2<f32>) -> Aged {
    var now = unaged();
    let map = field(q);
    let on = vec2<u32>(clamp(q / CELL, vec2(0.0), vec2(f32(years.row) - 1.0, 1e4)));
    let count = cells[0] - 1u;
    let cell = min(on.y * years.row + on.x, count - 1u);
    let low = cells[cell];
    let high = cells[cell + 1u];
    // Gelatin breaks in a slightly rough line.
    var place = q;
    if low < high {
        place += 0.1 * vec2(own(q / 0.7, 21u), own(q / 0.7, 22u)) + 0.035 * vec2(own(q / 0.17, 23u), own(q / 0.17, 24u));
    }
    let crack = broken(place, low, high);

    // The dose of the air. More depth means that less of it is used up on its way.
    var air = map.value.x;
    // Most of the sheet is too far in for any of it.
    if air < 10.0 * years.reach + 0.3 { air += 0.16 * own(q / 13.0, 25u) + 0.07 * own(q / 4.0, 26u); }
    let dose = 5.0 * years.age * max(exp(-max(air, 0.0) / years.reach), 0.22 * crack.air);
    let yellowed = 1.0 - exp(-dose);
    now.stain = 0.55 * yellowed;
    // Cyan is the least stable of the dyes in the dark.
    now.dyes = 1.0 - yellowed * vec3(0.36, 0.15, 0.1);

    // The damp got as far as its fingers.
    let steep = max(length(vec2(map.dx.y, map.dy.y)), 0.012);
    let farthest = max(years.fronts.x, max(years.fronts.y, years.fronts.z));
    // None of its fingers is longer than this, and nothing cracks where it never was.
    if low == high && (farthest - map.value.y) / steep < -4.0 { return now; }
    let fingers = 1.5 * own(q / 7.0, 27u) + 0.8 * own(q / 2.4, 28u) + 0.3 * own(q / 0.8, 29u) + 0.1 * own(q / 0.25, 30u);
    var wet = 0.0;
    var line = 0.0;
    for (var i = 0; i < 3; i++) {
        if years.fronts[i] <= 0.0 { continue; }
        let behind = clamp((years.fronts[i] - map.value.y) / steep, -20.0, 60.0) + fingers;
        wet += 0.4 * smoothstep(-0.2, 2.5, behind);
        // What the water carried stays at its front, sharp on the dry side.
        let settled = select(exp(-behind / 1.7), exp(-behind * behind / 0.05), behind < 0.0);
        line = max(line, years.lines[i] * settled * (0.7 + 0.4 * own(q / 6.0, 31u + u32(i))));
    }
    wet = min(wet, 1.0);
    now.dyes *= (1.0 - wet * vec3(0.17, 0.24, 0.1)) * (1.0 + 0.22 * line);
    now.stain += 0.07 * wet + 0.3 * line;
    now.surface = vec2(SWOLLEN, 0.55 * wet);
    now.texture_ = 1.0 - 0.3 * wet;
    if wet > 0.0 { now.dirt = 0.5 * mould(q, wet); }

    if low < high {
        // On both sides of the closest crack, so that its line stays smooth.
        let here = comes_off(place, low, high);
        var share = f32(here < years.age);
        var ends = 1.0;
        if crack.d < max(0.5 * years.pixel, RIM) {
            let across = f32(comes_off(place - crack.away * (2.0 * crack.d + 0.02), low, high) < years.age);
            share = mix(across, share, min(0.5 + crack.d / years.pixel, 1.0));
            // The layers end one after the other beside a piece that is still there.
            if across == 0.0 { ends = crack.d - 0.3 * RIM * (1.0 + own(q / 0.3, 35u)); }
        }
        let off = share * vec3(1.0, past(ends), past(ends - 0.3 * RIM));
        now.dyes *= 1.0 - off;
        now.stain *= 1.0 - 0.45 * off.z;
        now.bare = off.z;
        now.dirt = mix(now.dirt, 0.04 + 0.03 * own(turned(0.6) * q / 2.2, 36u), off.z);
        now.surface = mix(now.surface, vec2(BARE, 1.0), off.x);
        now.texture_ = mix(now.texture_, 0.5, off.x);
        // A crack is a dark gap where dirt collects, unless what was beside it is gone.
        let gap = crack.gap * (1.0 - share);
        now.dirt = max(now.dirt, 0.62 * gap);
        now.dyes *= 1.0 - 0.8 * gap;
        // Pieces shrink on top more than below, so their sides rise, and most before they come off.
        let loose = smoothstep(-0.3, 0.0, years.age - here);
        let rise = (0.05 + 0.2 * loose) * min(2.0 * sqrt(crack.years), 1.0) * exp(-crack.d / (0.35 + 0.4 * loose));
        now.slope += crack.away * mix(-rise, 0.2 * exp(-crack.d / max(0.12, years.pixel)), share) * step(crack.d, NEAR);
    }
    return now;
}

@compute @workgroup_size(8, 8)
fn grow_old(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= textureDimensions(aged)) { return; }
    let point = vec2<i32>(id.xy);
    var sheet = textureLoad(bent, point, 0);
    var now = unaged();
    if textureLoad(left_, point, 0).x > 0.0 {
        let p = on_sheet((vec2<f32>(info.origin + point) + 0.5) * info.pitch);
        let q = (p + info.wide) * years.scale;
        if years.aging == GLASS { now = behind_glass(q); } else { now = in_album(q); }
        // Only what the sheet was made with is pressed flat, not its folds and corners.
        let texture_ = (now.texture_ - 1.0) * info.relief * textureLoad(made, point, 0).xyz;
        sheet += vec4(texture_.xy + now.slope, texture_.z - 0.4 * dot(now.slope, LAMP), 0.0);
    }
    textureStore(aged, point, sheet);
    textureStore(picture, point, vec4(now.dyes, now.stain));
    textureStore(skin, point, vec4(now.surface, now.dirt, now.bare));
}
