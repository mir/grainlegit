// A sheet without threads that ink could follow, for print.wgsl. One that got old has aged.wgsl.

fn soaked(point: vec2<i32>) -> vec3<f32> {
    return received(point);
}

fn based(point: vec2<i32>, picture: vec3<f32>) -> vec3<f32> {
    return picture;
}

fn coated(point: vec2<i32>, density: vec3<f32>) -> vec3<f32> {
    return density * textureLoad(sheet, point, 0).a;
}
