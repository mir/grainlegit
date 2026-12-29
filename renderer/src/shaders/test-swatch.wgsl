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
    var stack = below;
    stack.scale *= swatch.clear;
    stack.add = mix(swatch.colour.rgb * light, stack.add, swatch.clear);
    stack.cover = mix(1.0, stack.cover, swatch.clear);
    return stack;
}
