// Cloth that sun and damp got at, for print.wgsl. It stands in for fast.wgsl. weather.wgsl has made both
// plates.

@group(0) @binding(13) var years: texture_2d<f32>;
@group(0) @binding(14) var skin: texture_2d<f32>;

// Density of undyed fibres for red, green and blue. An estimate.
const RAW = vec3(0.5, 0.75, 1.15);

// Density of yellowed fibres for red, green and blue, and of mildew.
const YELLOWED = vec3(0.11, 0.3, 0.66);
const DIRT = vec3(0.95, 1.0, 1.1);
// How much further ink runs where it got wet again. As in darkroom.rs.
const BLED = 2.0;

fn runs(point: vec2<i32>) -> f32 { return info.wick.x * (1.0 + BLED * textureLoad(skin, point, 0).x); }

fn based(point: vec2<i32>, picture: vec3<f32>) -> vec3<f32> {
    let now = textureLoad(skin, point, 0);
    let stain = info.wick.w * textureLoad(lay, point, 0).w;
    let colour = select(vec3(0.6, 0.65, 0.7), RAW * (1.0 - now.w), stain > 0.0);
    return picture * exp(-LOG_TEN * (stain * colour + textureLoad(years, point, 0).a * YELLOWED + now.z * DIRT));
}

fn coated(point: vec2<i32>, density: vec3<f32>) -> vec3<f32> {
    return density * textureLoad(sheet, point, 0).a * textureLoad(years, point, 0).rgb;
}
