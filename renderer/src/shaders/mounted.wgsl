// A sheet that is larger than its picture, for print.wgsl. It comes after rough.wgsl
// and shifted.wgsl.

const CARRIER = 1u;
// Log exposure that the easel keeps from the paper.
const COVERED = 9.0;
// Millimetres of clear film that a filed carrier shows around the picture.
const FILED = 2.6;

fn on_negative(at: vec2<i32>) -> bool {
    return all(at >= vec2(0)) && all(at < vec2<i32>(textureDimensions(negative)));
}

// How sharp the filter is that reads a picture that moved. With less, grain gets softer between two
// pixels.
const SHARP = -1.2;
// So sharp, it goes too far beside an edge, which would get a rim. This much density may pass: grain
// is about that strong.
const RIM = 0.03;

// The negative at a place of the pixels between which it has to be found.
fn between_pixels(at: vec2<f32>) -> vec3<f32> {
    let middle = floor(at - 0.5) + 0.5;
    let f = at - middle;
    // Weights of a cubic over four pixels. The two in the middle are read at once.
    let w0 = SHARP * f * (1.0 - f) * (1.0 - f);
    let w1 = ((SHARP + 2.0) * f - (SHARP + 3.0)) * f * f + 1.0;
    let w3 = SHARP * f * f * (1.0 - f);
    let inner = 1.0 - w0 - w3;
    let texel = 1.0 / vec2<f32>(textureDimensions(negative));
    let x = vec3(middle.x - 1.0, middle.x + 1.0 - w1.x / inner.x, middle.x + 2.0) * texel.x;
    let y = vec3(middle.y - 1.0, middle.y + 1.0 - w1.y / inner.y, middle.y + 2.0) * texel.y;
    let across = vec3(w0.x, inner.x, w3.x);
    let down = vec3(w0.y, inner.y, w3.y);
    var sum = vec3(0.0);
    for (var i = 0; i < 3; i++) {
        for (var j = 0; j < 3; j++) {
            sum += across[i] * down[j] * textureSampleLevel(negative, between, vec2(x[i], y[j]), 0.0).rgb;
        }
    }
    let last = vec2<i32>(textureDimensions(negative)) - 1;
    let first = vec2<i32>(floor(middle));
    let a = textureLoad(negative, clamp(first, vec2(0), last), 0).rgb;
    let b = textureLoad(negative, clamp(first + vec2(1, 0), vec2(0), last), 0).rgb;
    let c = textureLoad(negative, clamp(first + vec2(0, 1), vec2(0), last), 0).rgb;
    let d = textureLoad(negative, clamp(first + vec2(1, 1), vec2(0), last), 0).rgb;
    let within = clamp(sum, min(min(a, b), min(c, d)), max(max(a, b), max(c, d)));
    let over = sum - within;
    return within + over / (1.0 + abs(over) / RIM);
}

// How far from its pixel the place of the picture is that shows there, in millimetres. A weaker look
// moves it less.
fn drawn_from(point: vec2<i32>) -> vec2<f32> { return info.lamp * shifted(point).xy; }

fn density_at(at: vec2<i32>, far: vec2<f32>) -> vec3<f32> {
    // What stays in place keeps its grain as it is.
    if all(far == vec2(0.0)) { return textureLoad(negative, at, 0).rgb; }
    return between_pixels(vec2<f32>(at) + 0.5 + far / info.pitch);
}

// Around the picture there is clear film, as far as the carrier is open, and then the easel.
fn beside(p: vec2<f32>) -> vec3<f32> {
    if info.exposed == 0u { return vec3(COVERED); }
    let clear = withheld(vec3(0.0));
    if info.exposed != CARRIER { return clear; }
    // A file leaves long waves and small nicks.
    let open = inside(p, vec2(-FILED), info.size + FILED, 0.9) + 0.45 * rough(p / 6.0, info.seed.x)
        + 0.24 * rough(p / 1.5, info.seed.x) + 0.15 * rough(p / 0.5, info.seed.x);
    let share = clamp(open / info.pitch + 0.5, 0.0, 1.0);
    return clear - log(max(share, 1e-9)) / LOG_TEN;
}

fn held(point: vec2<i32>) -> vec3<f32> {
    let at = point - info.inset;
    let far = drawn_from(point);
    let still = all(far == vec2(0.0));
    if still && on_negative(at) { return withheld(textureLoad(negative, at, 0).rgb); }
    let p = (vec2<f32>(vec2<i32>(info.origin) + point) + 0.5) * info.pitch + far;
    if still {
        // A tile may end before the picture does. What is beyond it is not seen, only blurred in.
        if any(p < vec2(0.0)) || any(p > info.size) { return beside(p); }
        let last = vec2<i32>(textureDimensions(negative)) - 1;
        return withheld(textureLoad(negative, clamp(at, vec2(0), last), 0).rgb);
    }
    // The side of a picture that moved runs through pixels.
    let share = clamp(inside(p, vec2(0.0), info.size, 0.0) / info.pitch + 0.5, 0.0, 1.0);
    if share <= 0.0 { return beside(p); }
    let own = withheld(density_at(at, far));
    if share >= 1.0 { return own; }
    return -log(mix(exp(-LOG_TEN * beside(p)), exp(-LOG_TEN * own), share)) / LOG_TEN;
}

fn scanned(point: vec2<i32>, print: vec3<f32>) -> vec3<f32> {
    let at = point - info.inset;
    let far = drawn_from(point);
    if !on_negative(at + vec2<i32>(round(far / info.pitch))) { return print; }
    return through(density_at(at, far), print);
}
