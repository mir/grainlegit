// A layer for tests: something red and half clear, as wide as it says, over the first corner.
struct Swatch {
    wide: f32,
    clear: f32,
    unused_a: f32,
    unused_b: f32,
    colour: vec4<f32>,
}

fn add_swatch(at: Spot, below: Stack) -> Stack {
    if any(at.e < vec2(-swatch.wide)) || any(at.e > vec2(swatch.wide)) { return below; }
    let light = at.room + at.strength * at.key;
    return Stack(below.scale * swatch.clear, below.add * swatch.clear + (1.0 - swatch.clear) * swatch.colour.rgb * light);
}
