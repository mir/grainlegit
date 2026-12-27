// The smallest shift, for tests.
struct Push {
    far: vec4<f32>,
}

fn move_push(at: Place, own: Push) -> Moved { return Moved(0.0, vec2(0.0), vec2(0.0), own.far.xy); }
