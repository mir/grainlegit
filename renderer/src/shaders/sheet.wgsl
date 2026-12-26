// The paper since film model 6, for print.wgsl: a sheet from mill.wgsl, and the spectra of the
// enlarger from enlarger.rs.

// Slope, light that the shape adds, and how much of the coating this spot has.
@group(0) @binding(9) var sheet: texture_2d<f32>;
@group(0) @binding(10) var spectra: texture_3d<f32>;

// Adds to an exposure what no matrix can say about the dyes of the film.
fn beyond(film: vec3<f32>, exposure: vec3<f32>) -> vec3<f32> {
    if info.film == 0.0 { return exposure; }
    let nodes = f32(textureDimensions(spectra).x);
    let at = clamp((film * info.film - info.film_start) * info.film_scale, vec3(0.0), vec3(1.0));
    return exposure + textureSampleLevel(spectra, between, (at * (nodes - 1.0) + 0.5) / nodes, 0.0).rgb;
}

fn coated(point: vec2<i32>, density: vec3<f32>) -> vec3<f32> {
    return density * textureLoad(sheet, point, 0).a;
}

