// Rough edges, for print.wgsl and mount.wgsl, which both have `mix_bits`. A salt makes a field of
// its own.

// A number from 0 to 1.
fn chance(at: vec2<i32>, salt: u32) -> f32 {
    let bits = mix_bits(mix_bits(bitcast<u32>(at.x) + salt) ^ (bitcast<u32>(at.y) + salt * 0x9e3779b9u));
    return f32(bits >> 8u) / 16777216.0;
}

// Smooth noise from -1 to 1, with one random height per unit.
fn rough(at: vec2<f32>, salt: u32) -> f32 {
    let cell = vec2<i32>(floor(at));
    let t = fract(at);
    let s = t * t * (3.0 - 2.0 * t);
    return 2.0 * mix(mix(chance(cell, salt), chance(cell + vec2(1, 0), salt), s.x),
        mix(chance(cell + vec2(0, 1), salt), chance(cell + vec2(1, 1), salt), s.x), s.y) - 1.0;
}

// How far inside a rectangle with round corners a place is.
fn inside(p: vec2<f32>, low: vec2<f32>, high: vec2<f32>, radius: f32) -> f32 {
    let q = abs(p - 0.5 * (low + high)) - 0.5 * (high - low) + radius;
    return radius - length(max(q, vec2(0.0))) - min(max(q.x, q.y), 0.0);
}
