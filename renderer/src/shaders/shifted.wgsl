// The plate of shift.wgsl: for each pixel the way, in millimetres, to the place of the flat print that
// shows there, and the slope that cloth.wgsl shades. For a print that nothing moves it is one empty pixel.
@group(0) @binding(15) var shifts: texture_2d<f32>;

fn shifted(point: vec2<i32>) -> vec4<f32> {
    return textureLoad(shifts, clamp(point, vec2(0), vec2<i32>(textureDimensions(shifts)) - 1), 0);
}
