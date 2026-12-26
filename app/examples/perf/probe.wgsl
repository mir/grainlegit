// A fixed amount of arithmetic, about two milliseconds on a phone.
@group(0) @binding(0) var<storage, read_write> values: array<f32, 65536>;

@compute @workgroup_size(64)
fn work(@builtin(global_invocation_id) id: vec3<u32>) {
    var value = f32(id.x) * 1e-5;
    for (var i = 0u; i < 4096u; i++) {
        value = fma(value, 0.999, 1e-3);
    }
    values[id.x] = value;
}
