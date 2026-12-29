// Dust and hairs, which lie on the sheet, and throw small shadows. A layer; see
// layers.rs.

// One speck of a grid of cells, if there is one here: its cover, and how pale it is.
fn speck_at(p: vec2<f32>, k: u32, often: f32, more: u32) -> vec2<f32> {
    let size = select(3.4, 9.0, k == 1u);
    let c = cell(p, size, f32(k + 9u * more));
    let salt = lamp.salt + 10u + 4u * k + 200u * more;
    // It gathers in some places.
    if chance(c.id, salt + 1u) > often * (0.55 + 0.5 * rough(vec2<f32>(c.id) * size / 45.0, salt)) { return vec2(0.0); }
    let own = vec2(chance(c.id, salt + 2u), chance(c.id, salt + 3u));
    let radius = select(0.07, 0.17, k == 1u) * (0.5 + 1.4 * own.x * own.x) * coarser(more);
    var d = c.q - size * (0.12 + 0.76 * own);
    if dot(d, d) > 1.0 { return vec2(0.0); }
    // No speck is round.
    let place = c.q / radius;
    d += 0.45 * radius * vec2(rough(place, salt), rough(place, salt + 1u));
    return vec2(thin(length(d), radius), 0.55 + 0.45 * own.y);
}

// The same for a hair, which is an arc that wavers.
fn hair_at(p: vec2<f32>, often: f32, more: u32) -> vec2<f32> {
    let c = cell(p, 34.0, f32(2u + 9u * more));
    let salt = lamp.salt + 20u + 200u * more;
    if chance(c.id, salt) > often { return vec2(0.0); }
    let own = vec3(chance(c.id, salt + 1u), chance(c.id, salt + 2u), chance(c.id, salt + 3u));
    var q = transpose(turned(TAU * own.x)) * (c.q - 34.0 * (0.18 + 0.64 * own.zy));
    if dot(q, q) > 36.0 { return vec2(0.0); }
    let radius = 2.2 + 7.0 * own.y;
    let reach = min(1.3, (1.5 + 3.0 * own.z) / radius);
    q += 0.22 * vec2(rough(q / 1.3, salt + 4u + u32(64.0 * own.x)), rough(q / 1.3, salt + 99u + u32(64.0 * own.y)));
    q.y += radius;
    let half = (0.03 + 0.025 * own.x) * coarser(more);
    let cover = thin(abs(length(q) - radius), half) * smoothstep(reach, reach - 0.06, abs(atan2(q.x, q.y)));
    return vec2(cover, select(0.05, 0.95, chance(c.id, salt + 5u) > 0.45));
}

// The cover of dust and lint, and how pale it is. A slider for more of it adds grids, so what was
// there stays in its place.
fn fluff(p: vec2<f32>) -> vec2<f32> {
    var found = vec2(0.0, 0.8);
    for (var more = 0u; f32(more) < max(lamp.dust, lamp.lint); more++) {
        for (var k = 0u; k < 2u; k++) {
            let speck = speck_at(p, k, min(lamp.dust - f32(more), 1.0), more);
            if speck.x > found.x { found = speck; }
        }
        let hair = hair_at(p, lamp.lint - f32(more), more);
        if hair.x > found.x { found = hair; }
    }
    return found;
}

fn add_dust(at: Spot, below: Stack) -> Stack {
    var stack = below;
    if stack.cover <= 0.0 { return stack; }
    let to_lamp = lamp.to_lamp;
    let speck = fluff(at.e);
    let shade = 1.0 - (0.41 - 0.6 * lamp.touch.w * at.cover) * fluff(at.e + 0.16 * to_lamp).x * (1.0 - speck.x);
    // Between threads, it is half hidden and hardly throws a shadow.
    let there_ = (0.88 - lamp.touch.w * at.cover) * speck.x;
    let dust = mix(vec3(0.05, 0.045, 0.04), vec3(0.74, 0.72, 0.68), speck.y) * (0.39 + 0.73 * (at.room + at.strength * at.key));
    stack.scale *= shade * (1.0 - there_);
    stack.add = mix(stack.add * shade, stack.cover * dust, there_);
    return stack;
}
