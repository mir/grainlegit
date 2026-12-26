// A sheet that is larger than its picture, for print.wgsl. It comes after rough.wgsl.

const CARRIER = 1u;
// Log exposure that the easel keeps from the paper.
const COVERED = 9.0;
// Millimetres of clear film that a filed carrier shows around the picture.
const FILED = 2.6;

fn on_negative(at: vec2<i32>) -> bool {
    return all(at >= vec2(0)) && all(at < vec2<i32>(textureDimensions(negative)));
}

// Around the picture there is clear film, as far as the carrier is open, and then the easel.
fn held(point: vec2<i32>) -> vec3<f32> {
    let at = point - info.inset;
    if on_negative(at) { return withheld(textureLoad(negative, at, 0).rgb); }
    let p = (vec2<f32>(vec2<i32>(info.origin) + point) + 0.5) * info.pitch;
    // A tile may end before the picture does. What is beyond it is not seen, only blurred in.
    if all(p >= vec2(0.0)) && all(p <= info.size) {
        let last = vec2<i32>(textureDimensions(negative)) - 1;
        return withheld(textureLoad(negative, clamp(at, vec2(0), last), 0).rgb);
    }
    if info.exposed == 0u { return vec3(COVERED); }
    let clear = withheld(vec3(0.0));
    if info.exposed != CARRIER { return clear; }
    // A file leaves long waves and small nicks.
    let open = inside(p, vec2(-FILED), info.size + FILED, 0.9) + 0.45 * rough(p / 6.0, info.seed.x)
        + 0.24 * rough(p / 1.5, info.seed.x) + 0.15 * rough(p / 0.5, info.seed.x);
    let share = clamp(open / info.pitch + 0.5, 0.0, 1.0);
    return clear - log(max(share, 1e-9)) / LOG_TEN;
}

fn scanned(point: vec2<i32>, print: vec3<f32>) -> vec3<f32> {
    let at = point - info.inset;
    if !on_negative(at) { return print; }
    return through(textureLoad(negative, at, 0).rgb, print);
}

