// Cloth that kept its colours, for print.wgsl. It comes after threads.wgsl.

// Density of undyed fibres for red, green and blue. An estimate.
const RAW = vec3(0.5, 0.75, 1.15);

// Deviation of how far ink runs along a thread, in pixels.
fn runs(point: vec2<i32>) -> f32 { return info.wick.x; }

// The picture on threads that have a colour of their own.
fn based(point: vec2<i32>, picture: vec3<f32>) -> vec3<f32> {
    let stain = info.wick.w * textureLoad(lay, point, 0).w;
    // Bleached fibres are whiter, not blue.
    let colour = select(vec3(0.6, 0.65, 0.7), RAW, stain > 0.0);
    return picture * exp(-LOG_TEN * stain * colour);
}

fn coated(point: vec2<i32>, density: vec3<f32>) -> vec3<f32> {
    return density * textureLoad(sheet, point, 0).a;
}
