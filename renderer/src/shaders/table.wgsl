// From wear.wgsl: how much of the sheet is there, how much of its inside shows, and the shadow.
@group(0) @binding(12) var state: texture_2d<f32>;

fn to_linear(v: vec3<f32>) -> vec3<f32> {
    return select(pow((v + 0.055) / 1.055, vec3(2.4)), v / 12.92, v <= vec3(0.04045));
}

fn finished(point: vec2<i32>, print: vec3<f32>) -> vec3<f32> {
    let here = textureLoad(state, point, 0);
    if here.x == 1.0 && here.y == 0.0 { return print; }
    let inner = info.core.rgb * max(1.0 + textureLoad(sheet, point, 0).z, 0.0);
    let light = mix(to_linear(print), inner, here.y);
    return to_srgb(clamp(mix(info.ground.rgb * (1.0 - here.z), light, here.x), vec3(0.0), vec3(1.0)));
}

// Whether only the table shows, which needs no print.
fn gone(point: vec2<i32>) -> bool {
    return textureLoad(state, point, 0).x == 0.0;
}
