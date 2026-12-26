// A print beside a lamp, for print.wgsl. It comes after mounted.wgsl, instead of table.wgsl, and
// also stands in for surface.wgsl: here, `sheet` is what lamp.wgsl made of the sheet.

// Light to add, and how much of the sheet is there.
@group(0) @binding(12) var state: texture_2d<f32>;
// Paper white keeps some tone in the brightest light.
const KNEE = 0.72;

fn to_linear(v: vec3<f32>) -> vec3<f32> {
    return select(pow((v + 0.055) / 1.055, vec3(2.4)), v / 12.92, v <= vec3(0.04045));
}

// The lamp does this for the paper and the scan alike.
fn surface(point: vec2<i32>, picture: vec3<f32>) -> vec3<f32> {
    return picture;
}

fn finished(point: vec2<i32>, print: vec3<f32>) -> vec3<f32> {
    let light = to_linear(print) * textureLoad(sheet, point, 0).rgb + textureLoad(state, point, 0).rgb;
    let room = 1.0 - KNEE;
    let bright = KNEE + room * (1.0 - exp(-(light - KNEE) / room));
    return to_srgb(clamp(select(light, bright, light > vec3(KNEE)), vec3(0.0), vec3(1.0)));
}

// Whether only the table shows, which needs no print.
fn gone(point: vec2<i32>) -> bool {
    return textureLoad(state, point, 0).a == 0.0;
}
