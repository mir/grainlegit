// The table that a sheet lies on, with the shadow of the sheet and its cut edge. A layer; see
// layers.rs.

// Thickness of the cut edge as it is seen from a little below.
const CUT = vec2(0.064, 0.19);

fn blurred_step(x: f32) -> f32 {
    let t = clamp(x, -1.0, 1.0);
    return 0.5 + 0.75 * t - 0.25 * t * t * t;
}

// The sheet as a plain rectangle, blurred by a disc.
fn blurred_sheet(p: vec2<f32>, radius: f32) -> f32 {
    let low = (p + info.wide) / radius;
    let high = (p - info.size - info.wide) / radius;
    return (blurred_step(low.x) - blurred_step(high.x)) * (blurred_step(low.y) - blurred_step(high.y));
}

// How high the sheet stands above the table at a place.
fn stands(p: vec2<f32>) -> f32 {
    let half = 0.5 * info.size + info.wide;
    let n = abs(clamp((p - 0.5 * info.size) / half, vec2(-1.0), vec2(1.0)));
    let side = sheet_corner(p);
    let own = lamp.corners[u32(side.x + 2.0 * side.y)].w;
    let corner = pow(n.x * n.y, 5.0) * own;
    return lamp.lift * (0.35 + 0.35 * rough(p / 60.0, lamp.salt) + 1.5 * corner);
}

fn add_table(at: Spot, below: Stack) -> Stack {
    var stack = below;
    if at.cover >= 1.0 { return stack; }
    let to_lamp = lamp.to_lamp;
    let px = info.pitch;
    // The table, dark where the sheet touches it, and with a wide, pale shadow where it stands off.
    let high = stands(at.p) + 0.125;
    var near = at.state.z / 0.36;
    if lamp.wear.w > 0.0 && at.depth > -4.0 { near = max(near, smoothstep(-0.8, 0.8, within_sheet(at.p + 0.48 * to_lamp))); }
    near = min(near, 1.0);
    var wide = blurred_sheet(at.p + 2.49 * high * to_lamp, 1.0 + 3.4 * high);
    // A tear is narrow, so more light gets into it from its ends.
    wide = mix(wide, 0.8 * near, smoothstep(0.0, 6.0, at.depth));
    let halo = blurred_sheet(at.p, 5.0 + 3.0 * high) * (1.0 - 0.5 * smoothstep(0.0, 6.0, at.depth));
    let direct = 1.0 - 0.85 * max(0.75 * near, 0.95 * wide);
    let open = 1.0 - 0.85 * (0.34 * near + 0.38 * halo);
    stack.add = lamp.ground.rgb * (at.room * open + at.key * direct * at.strength);
    if lamp.wear.w > 0.0 && at.depth > -4.0 {
        // The cut side of the sheet.
        let from_ = vec2<f32>(at.point);
        let wall = max(there(from_ - CUT / px), there(from_ - 0.5 * CUT / px)) * (1.0 - at.cover);
        let facing = clamp(0.78 + 0.34 * dot(to_lamp, normalize(CUT)), 0.3, 1.1);
        stack.add = mix(stack.add, lamp.core.rgb * facing * (0.4 * lamp.room.rgb + 0.6 * at.strength * lamp.key.rgb), wall);
    }
    return stack;
}
