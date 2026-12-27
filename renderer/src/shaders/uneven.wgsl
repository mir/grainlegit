// The surface of a sheet that got old in some places, for lamp.wgsl. It stands in for even.wgsl.

@group(0) @binding(10) var skin: texture_2d<f32>;

fn optics_at(point: vec2<i32>) -> vec4<f32> {
    let now = textureLoad(skin, point, 0);
    // From age.wgsl: the slope of the new surface, and how much of it there is.
    let slope = 0.5 * now.x;
    let mirror = clamp(1.35 - 2.6 * now.x, 0.05, 1.0);
    return mix(lamp.optics, vec4(slope * slope, lamp.optics.yz, mirror), now.y);
}
