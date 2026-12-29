// A print beside a lamp, for print.wgsl. It comes after mounted.wgsl, and stands in for
// surface.wgsl: here, `sheet` is what lamp.wgsl made of the sheet.

// Light to add, and how much of the pixel anything covers.
@group(0) @binding(12) var state: texture_2d<f32>;
// How dark the shadow is where nothing does.
@group(0) @binding(16) var shaded: texture_2d<f32>;
// Paper white keeps some tone in the brightest light.
const KNEE = 0.72;

fn to_linear(v: vec3<f32>) -> vec3<f32> {
    return select(pow((v + 0.055) / 1.055, vec3(2.4)), v / 12.92, v <= vec3(0.04045));
}

// The lamp does this for the paper and the scan alike.
fn surface(point: vec2<i32>, picture: vec3<f32>) -> vec3<f32> {
    return picture;
}

fn finished(point: vec2<i32>, print: vec3<f32>) -> vec4<f32> {
    let add = textureLoad(state, point, 0);
    let shade = textureLoad(shaded, point, 0).r;
    if add.a <= 0.0 { return vec4(0.0, 0.0, 0.0, shade); }
    // The colour of what covers the pixel, without what shows beside it.
    let light = (to_linear(print) * textureLoad(sheet, point, 0).rgb + add.rgb) / add.a;
    let room = 1.0 - KNEE;
    let bright = mix(light, KNEE + room * (1.0 - exp(-(light - KNEE) / room)), info.lamp);
    let colour = to_srgb(clamp(select(light, bright, light > vec3(KNEE)), vec3(0.0), vec3(1.0)));
    return vec4(add.a * colour, mix(shade, 1.0, add.a));
}

// Whether there is only a shadow, or nothing, which needs no print.
fn gone(point: vec2<i32>) -> bool {
    return textureLoad(state, point, 0).a <= 0.0;
}
