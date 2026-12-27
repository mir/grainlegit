// What sun and damp did to cloth, for each pixel. It comes after years.wgsl.
//
// The sun reached what its cover left free. It bleaches ink and fibres, and weakens threads until they
// break. The damp came from the same side, along the threads.

// Broken threads change what is left of the sheet, so this also writes `state` of wear.wgsl again.

// Loss per dose for the ink that absorbs red, green and blue. Magenta is the least stable, and the
// copper in cyan the most.
const FADES = vec3(1.62, 1.76, 1.74);
// How far inside its cover's usual edge the sun weakens threads.
const ROTS = 11.0;
// Between the weak places of a thread.
const WEAK = 8.0;

// The dose of the sun `u` inside the exposed side, if its cover usually lay `band` inside.
fn sunned(u: f32, band: f32) -> f32 {
    // Light creeps under a cover, further where that lies higher.
    let soft = 0.9 + 0.05 * band;
    let at = (years.bands.xyz / years.bands.w * band - u) / soft;
    let dose = dot(years.suns.xyz, 1.0 / (1.0 + exp(-1.7 * clamp(at, vec3(-20.0), vec3(20.0)))));
    // The side itself gets light from below too.
    return dose * (1.0 + 0.5 * exp(-u / 6.0));
}

// How much of the threads of each kind still holds. `much` is how far the sun and the damp weakened
// them here. Each thread has weak places, and the weakest break first.
fn holding(p: vec2<f32>, q: vec2<f32>, number: vec2<f32>, much: f32) -> vec2<f32> {
    var threads = vec2(1.0);
    // What a broken thread carried, those beside it have to carry, so they break in groups.
    let group = 0.3 * own(q / 7.0, 60u) + 0.15 * own(q / 2.5, 61u);
    for (var a = 0; a < 2; a++) {
        let n = i32(number[a]);
        let along = q[1 - a] / WEAK + chance(vec2(n, 62 + a), years.salt);
        let id = vec2(n, i32(floor(along)));
        let salt = years.salt + 64u + 4u * u32(a);
        // Those along the side lay in the sun as a whole. Those across it hold on, and hang out as a fringe.
        let across = select(0.0, 0.5, a == 1 - i32(years.row) % 2);
        let since = much + group - 0.58 - across - 1.2 * chance(id, salt);
        if since <= 0.0 { continue; }
        // The ends work loose, further and further.
        let half = 0.6 + 8.0 * since;
        // Their fibres end one by one.
        let ends = 0.5 * own(vec2(24.0 * number[a] + q[a] / 0.07, q[1 - a] / 0.9), 39u);
        let from_it = WEAK * abs(fract(along) - 0.3 - 0.4 * chance(id, salt + 1u)) + ends;
        threads[a] = clamp((from_it - half) / years.pixel + 0.5, 0.0, 1.0);
    }
    return threads;
}

// How much of the cloth is still there, on the whole.
fn solid(much: f32, q: vec2<f32>) -> f32 {
    // Felt has no threads that could hold on.
    let least = select(1.35, 1.0, info.kind == WOOL);
    return 1.0 - smoothstep(least, least + 0.4, much + 0.3 * own(q / 7.0, 60u));
}

@compute @workgroup_size(8, 8)
fn grow_old(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= textureDimensions(aged)) { return; }
    let point = vec2<i32>(id.xy);
    var sheet = textureLoad(bent, point, 0);
    var rest = textureLoad(left_, point, 0);
    if rest.x <= 0.0 && rest.z <= 0.0 {
        textureStore(aged, point, sheet);
        textureStore(state, point, rest);
        textureStore(picture, point, vec4(1.0, 1.0, 1.0, 0.0));
        textureStore(skin, point, vec4(0.0));
        return;
    }
    let e = (vec2<f32>(info.origin + point) + 0.5) * info.pitch;
    let p = on_sheet(e);
    let q = (p + info.wide) * years.scale;
    let felt = info.kind == WOOL;
    let map = field(q);
    let u = 50.0 * map.value.x;
    let threads_ = textureLoad(lay, point, 0);

    // How far the damp got. Each thread draws it in by itself, but felt has none that go on.
    let steep = max(length(vec2(map.dx.y, map.dy.y)), 0.008);
    let farthest = max(years.fronts.x, max(years.fronts.y, years.fronts.z));
    var wet = 0.0;
    var line = 0.0;
    var pucker = 0.0;
    let near = clamp((farthest - map.value.y) / steep, -60.0, 60.0);
    var number = vec2(0.0);
    // Threads break only where there was sun, and count only there and in the damp.
    let sun_rots = sunned(u, ROTS);
    if !felt && (near > -6.0 || sun_rots > 0.2) {
        number = floor(hung(e) + threads_.yz);
    }
    if farthest > 0.0 && near > -18.0 {
        var fingers = 1.3 * own(q / 9.0, 27u) + 0.6 * own(q / 2.6, 28u) + select(0.0, 0.5 * own(q / 0.7, 29u), felt);
        if !felt && near > -6.0 {
            let kind = select(1, 0, threads_.x > 0.5);
            fingers += 2.4 * (chance(vec2(i32(number[kind]), 30 + kind), years.salt) - 0.5);
        }
        for (var i = 0; i < 3; i++) {
            if years.fronts[i] <= 0.0 { continue; }
            let behind = clamp((years.fronts[i] - map.value.y) / steep, -60.0, 60.0) + fingers;
            wet += 0.45 * smoothstep(-0.2, 2.0, behind);
            let settled = select(exp(-behind / 1.5), exp(-behind * behind / 0.08), behind < 0.0);
            line = max(line, years.lines[i] * settled * (0.7 + 0.4 * own(q / 8.0, 31u + u32(i))));
        }
        wet = min(wet, 1.0);
        // What was wet shrinks as it dries, and what was not has too much cloth beside it.
        let side = i32(years.row) % 2;
        let long = select(11.0, 19.0, felt);
        let phase = q[1 - side] / long + 0.55 * own(q / 23.0, 33u) + 0.2 * own(q / 8.0, 34u);
        pucker = 0.1 * cos(TAU * phase) * smoothstep(-18.0, -2.0, near) * (1.0 - 0.65 * smoothstep(2.0, 30.0, near));
        var slope = vec2(0.0);
        slope[1 - side] = pucker * (0.75 + 0.5 * own(q / 15.0, 35u));
        sheet += vec4(slope, -0.4 * dot(slope, LAMP), 0.0);
    }

    // Damp fibres take more harm from the same light. The top of a thread gets more of it than its sides.
    let top = select(1.0 - 2.0 * min(abs(threads_.y), abs(threads_.z)), 0.5, felt);
    let dose = sunned(u, years.bands.w) * (1.0 + 0.4 * wet) * (0.8 + 0.4 * top) * (1.0 + 0.12 * own(q / 12.0, 36u));
    var dyes = exp(-FADES * dose);
    dyes *= (1.0 - wet * vec3(0.1, 0.18, 0.1)) * (1.0 + 0.3 * line);
    var stain = 0.0;
    var bleached = 0.0;
    var dirt = 0.0;
    if felt {
        // The sun bleaches wool at first, and then yellows it for as long as it shines.
        bleached = 0.5 * (1.0 - exp(-6.0 * dose));
        stain = 0.42 * (1.0 - exp(-1.1 * dose)) + 0.03 * wet + 0.07 * line;
    } else {
        bleached = 0.8 * (1.0 - exp(-2.2 * dose));
        // Only cellulose turns brown where the water stopped, and only that feeds mildew.
        stain = 0.08 * (1.0 - exp(-1.5 * dose)) + 0.05 * wet + 0.62 * line;
        if wet > 0.0 { dirt = 0.42 * mould(q, wet); }
    }

    // Some of the side holds longer than the rest.
    let uneven = 0.8 + 0.3 * own(q / 34.0, 37u) + 0.2 * own(q / 13.0, 38u);
    let much = sun_rots * (1.0 + 0.5 * wet) * uneven;
    let cut = min(p + info.wide, info.size + info.wide - p);
    let d = min(cut.x, cut.y);
    if much > 0.15 && info.wide > 0.0 {
        var there_ = 1.0;
        if d < 0.0 {
            // The fringe goes with the threads that held it.
            there_ = solid(much, q);
        } else if felt {
            // Felt gets thin, until only a few fibres are left.
            let thin = much + 0.32 * own(q / 6.0, 62u) + 0.2 * own(q / 1.9, 63u) + 0.12 * own(q / 0.5, 64u) - 1.25;
            let least = mix(-0.02, 0.24, clamp(thin / 0.3, 0.0, 1.0));
            let fibre = smoothstep(least, least + 0.06, textureLoad(made, point, 0).z);
            there_ = max(1.0 - smoothstep(-0.03, 0.05, thin), 0.85 * fibre * (1.0 - smoothstep(0.1, 0.45, thin)));
        } else {
            let holds = holding(p, q, number, much);
            if any(holds < vec2(1.0)) {
                // One set of threads does not close the cloth: the table shows between them.
                let lit = clamp((0.36 - abs(threads_.yz)) * info.yarn / info.pitch + 0.5, vec2(0.0), vec2(1.0));
                there_ = mix(max(holds.x * lit.x, holds.y * lit.y), 1.0, holds.x * holds.y);
            }
        }
        // The cloth shades the table to its lower right, from where it ends now.
        let from_ = q - vec2(0.9, 1.1);
        let shades = solid(sunned(50.0 * field(from_).value.x, ROTS) * (1.0 + 0.5 * wet) * uneven, from_);
        let under = inside(p - 1.4 / years.scale * vec2(0.65, 0.78), vec2(-info.wide), info.size + info.wide, 0.3);
        rest.z = max(rest.z, 0.34 * (1.0 - there_) * step(0.0, d)) * shades * smoothstep(-0.9, 0.9, under);
        rest.x *= there_;
    }
    textureStore(aged, point, sheet);
    textureStore(state, point, rest);
    textureStore(picture, point, vec4(dyes, stain));
    textureStore(skin, point, vec4(wet, 0.0, dirt, bleached));
}
