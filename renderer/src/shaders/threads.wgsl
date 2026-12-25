// Ink on cloth and leather, which have a colour of their own, for print.wgsl. Other sheets have solid.wgsl instead.

// How much of the warp is on top, threads to the middle of the nearest warp and weft, and colour.
@group(0) @binding(11) var lay: texture_2d<f32>;

// Density of undyed fibres for red, green and blue. An estimate.
const RAW = vec3(0.5, 0.75, 1.15);

// Log exposure along one thread, weighted by a bell curve.
fn along(point: vec2<i32>, middle: vec2<f32>, axis: vec2<f32>) -> vec3<f32> {
    let last = vec2<i32>(textureDimensions(light)) - 1;
    var sum = vec4(0.0);
    for (var i = -5; i <= 5; i++) {
        let from_it = 0.45 * f32(i);
        let there = vec2<f32>(point) + middle + from_it * info.wick.x * axis;
        let weight = exp(-0.5 * from_it * from_it);
        sum += weight * vec4(received(clamp(vec2<i32>(round(there)), vec2(0), last)), 1.0);
    }
    return sum.rgb / sum.a;
}

// Ink runs along the thread it lands on, and stops at its sides.
fn soaked(point: vec2<i32>) -> vec3<f32> {
    // Leather has a colour, but no threads.
    if info.wick.x == 0.0 { return received(point); }
    let thread = textureLoad(lay, point, 0);
    var sum = vec3(0.0);
    if thread.x > 0.02 { sum += thread.x * along(point, vec2(thread.y * info.wick.y, 0.0), vec2(0.0, 1.0)); }
    if thread.x < 0.98 { sum += (1.0 - thread.x) * along(point, vec2(0.0, thread.z * info.wick.z), vec2(1.0, 0.0)); }
    return sum / (select(0.0, thread.x, thread.x > 0.02) + select(0.0, 1.0 - thread.x, thread.x < 0.98));
}

// The picture on threads that have a colour of their own.
fn based(point: vec2<i32>, picture: vec3<f32>) -> vec3<f32> {
    let stain = info.wick.w * textureLoad(lay, point, 0).w;
    // Bleached fibres are whiter, not blue.
    let colour = select(vec3(0.6, 0.65, 0.7), RAW, stain > 0.0);
    return picture * exp(-LOG_TEN * stain * colour);
}
