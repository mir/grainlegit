const GROUND = 16.0 / 255.0;

struct Warp {
    rows: array<vec4<f32>, 3>,
}

@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var output: texture_storage_2d<rgba8unorm, write>;
@group(0) @binding(2) var linear: sampler;
@group(0) @binding(3) var<uniform> transform: Warp;

@compute @workgroup_size(8, 8)
fn warp(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= textureDimensions(output)) {
        return;
    }
    let point = vec3(vec2<f32>(id.xy) + 0.5, 1.0);
    let mapped = vec3(dot(transform.rows[0].xyz, point),
                      dot(transform.rows[1].xyz, point),
                      dot(transform.rows[2].xyz, point));
    let size = vec2<f32>(textureDimensions(source));
    var rgb = vec3(0.0);
    if abs(mapped.z) >= 1e-6 {
        let position = mapped.xy / mapped.z;
        if all(position >= vec2(0.0)) && all(position < size) {
            // Photos with clear parts come with colours that are multiplied with alpha. Film is not
            // clear, so these parts get the grey of the editor, as in present.rs.
            let color = textureSampleLevel(source, linear, position / size, 0.0);
            rgb = color.rgb + (1.0 - color.a) * GROUND;
        }
    }
    textureStore(output, id.xy, vec4(rgb, 1.0));
}
