// The paper of film models 3 to 5, for print.wgsl: noise of two octaves on an even sheet.

fn beyond(film: vec3<f32>, exposure: vec3<f32>) -> vec3<f32> {
    return exposure;
}

fn coated(point: vec2<i32>, density: vec3<f32>) -> vec3<f32> {
    return density;
}

fn height(cell: vec2<i32>, octave: u32) -> f32 {
    return f32(site(cell, 6u + octave) >> 8u) / 8388607.5 - 1.0;
}

// Slope of smooth noise with one random height per cell.
fn relief(at: vec2<f32>, octave: u32) -> vec2<f32> {
    let cell = vec2<i32>(floor(at));
    let t = fract(at);
    let s = t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let ds = 30.0 * t * t * (t * (t - 2.0) + 1.0);
    let a = height(cell, octave);
    let b = height(cell + vec2(1, 0), octave) - a;
    let c = height(cell + vec2(0, 1), octave) - a;
    let d = height(cell + vec2(1, 1), octave) - a - b - c;
    return ds * vec2(b + d * s.y, c + d * s.x);
}

// Light from a spot of the print, for that of its picture.
fn surface(point: vec2<i32>, picture: vec3<f32>) -> vec3<f32> {
    // The lamp is above the top left corner, at 45°.
    let place = vec2<f32>(vec2<i32>(info.origin) + point) + 0.5;
    var slope = vec2(0.0);
    if info.texture.y > 0.0 { slope += info.texture.y * relief(place * info.texture.x, 0u); }
    if info.texture.w > 0.0 { slope += info.texture.w * relief(place * info.texture.z, 1u); }
    let lamp = vec2(-0.7071068);
    let shade = max(1.0 - info.shading * dot(slope, lamp), 0.0);
    let miss = slope + info.glint * lamp;
    let sheen = info.sheen * exp(-dot(miss, miss) / info.roughness) / info.roughness;
    return picture * shade + min(sheen, 0.5) + info.room;
}
