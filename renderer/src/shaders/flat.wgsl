// A print that is all picture, for print.wgsl. Those beside a lamp have mounted.wgsl.

fn held(point: vec2<i32>) -> vec3<f32> {
    return withheld(textureLoad(negative, point, 0).rgb);
}

fn scanned(point: vec2<i32>, print: vec3<f32>) -> vec3<f32> {
    return through(textureLoad(negative, point, 0).rgb, print);
}

fn finished(point: vec2<i32>, print: vec3<f32>) -> vec4<f32> {
    return vec4(print, 1.0);
}

fn gone(point: vec2<i32>) -> bool {
    return false;
}
