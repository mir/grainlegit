// The picture on a sheet that got old, for print.wgsl. It stands in for solid.wgsl. age.wgsl has made
// both plates.

@group(0) @binding(13) var years: texture_2d<f32>;
@group(0) @binding(14) var skin: texture_2d<f32>;

// Density of yellowed gelatin for red, green and blue, and of dirt.
const YELLOWED = vec3(0.11, 0.3, 0.72);
const DIRT = vec3(0.8, 0.95, 1.15);

fn soaked(point: vec2<i32>) -> vec3<f32> {
    return received(point);
}

// Dyes fade, each at its own pace, and silver does not.
fn coated(point: vec2<i32>, density: vec3<f32>) -> vec3<f32> {
    let silver = info.silver / (1.0 + info.silver) * (density.r + density.g + density.b) / 3.0;
    let there = textureLoad(sheet, point, 0).a;
    let bare = textureLoad(skin, point, 0).a;
    return there * ((density - silver) * textureLoad(years, point, 0).rgb + silver * (1.0 - bare));
}

// What lies in the gelatin and on it takes light from the whole picture, also from its white.
fn based(point: vec2<i32>, picture: vec3<f32>) -> vec3<f32> {
    let stain = textureLoad(years, point, 0).a;
    let dirt = textureLoad(skin, point, 0).b;
    return picture * exp(-LOG_TEN * (stain * YELLOWED + dirt * DIRT));
}
