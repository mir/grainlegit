// Light from a spot of the print, for that of its picture.
fn surface(point: vec2<i32>, picture: vec3<f32>) -> vec3<f32> {
    // The lamp is above the top left corner, at 45°.
    let made = textureLoad(sheet, point, 0);
    let shade = max(1.0 + info.relief * made.z, 0.0);
    let miss = info.relief * made.xy + info.glint * vec2(-0.7071068);
    let far = dot(miss, miss);
    let sheen = info.sheen * exp(-far / info.roughness) / info.roughness;
    // The walls and the ceiling are brighter the closer they are to the lamp.
    let width = info.glow + info.roughness;
    let room = info.room * info.glow / width * exp(info.glint * info.glint / info.glow - far / width);
    return picture * shade + min(sheen, 0.5) + room;
}
