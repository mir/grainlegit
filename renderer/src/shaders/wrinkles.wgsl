// The soft wrinkles of cloth, a part of shift.wgsl; see shifts.rs. It comes after random.wgsl. Lengths
// are in millimetres.

// Swells of a field that is turned and drawn out, and their slope.
fn swells(q: vec2<f32>, angle: f32, size: vec2<f32>, layer: u32) -> vec3<f32> {
    let turn = turned(angle);
    let field = swell(turn * q / size, layer);
    return vec3(field.x, (field.yz / size) * turn);
}

// A ridge along the zero line of a field, where another field is above `low`, and its slope.
fn ridge(line: vec3<f32>, wide: f32, where_it_is: vec3<f32>, low: f32, high: f32) -> vec3<f32> {
    let t = clamp((where_it_is.x - low) / (high - low), 0.0, 1.0);
    let rise = exp(-line.x * line.x / wide);
    let there = t * t * (3.0 - 2.0 * t);
    return rise * vec3(there, 6.0 * t * (1.0 - t) / (high - low) * where_it_is.yz - 2.0 * line.x / wide * there * line.yz);
}

// The soft wrinkles of a sheet that nobody ironed, as their height and slope: broad waves, ridges that
// wander between them, and smaller creases that thick wool does not have.
fn wrinkled(p: vec2<f32>, wool: bool) -> vec3<f32> {
    let size = select(1.0, 1.35, wool);
    // Bent, so that no wrinkle is straight for long.
    let bend_x = swell(p / 70.0, 200u);
    let bend_y = swell(p / 70.0, 201u);
    let q = p / size + 9.0 * vec2(bend_x.x, bend_y.x);
    var shape = 1.9 * swells(q, 0.5, vec2(75.0, 42.0), 202u);
    shape += 1.15 * ridge(swells(q, 0.9, vec2(95.0, 38.0), 203u), 0.016, swells(q, 0.0, vec2(55.0), 204u), -0.25, 0.45);
    shape += 0.55 * ridge(swells(q, -0.6, vec2(70.0, 24.0), 205u), 0.014, swells(q, 0.0, vec2(40.0), 206u), -0.05, 0.5);
    if !wool { shape += 0.16 * swells(q, 0.3, vec2(16.0, 7.5), 207u); }
    let slope = shape.yz;
    return vec3(shape.x, slope / size + 9.0 / 70.0 * (slope.x * bend_x.yz + slope.y * bend_y.yz));
}

struct Wrinkles {
    amount: f32,
    wool: u32,
    highest: f32,
}

// Steep ones lean over instead of rising ever further.
fn move_wrinkles(at: Place, own: Wrinkles) -> Moved {
    let shape = own.amount * wrinkled(at.e, own.wool != 0u);
    let part = tanh(shape.x / own.highest);
    return Moved(own.highest * part, (1.0 - part * part) * shape.yz, shape.yz, vec2(0.0));
}
