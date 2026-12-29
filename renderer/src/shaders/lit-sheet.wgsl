// The light of the lamp on a sheet that was carried around. A layer; see layers.rs.

// The window that a smooth sheet mirrors: half its width as a slope, and its light.
const WINDOW = 0.055;
const MIRRORED = 0.075;
const RIM = 0.45;

// The slope of corners that were bent, and of a sheet that was never quite flat again. The last
// number is how much of the coating is gone where it cracked.
fn carried(p: vec2<f32>) -> vec3<f32> {
    var slope = lamp.wear.y * (0.012 * swell(p / 38.0, 95u).yz + 0.007 * swell(p / 17.0, 96u).yz);
    let n = sheet_corner(p);
    let corner = lamp.corners[u32(n.x + 2.0 * n.y)];
    if corner.z == 0.0 { return vec3(slope, 0.0); }
    let inward = 1.0 - 2.0 * n;
    let q = (p - mix(vec2(-info.wide), info.size + info.wide, n)) * inward;
    let way = vec2(cos(corner.y), sin(corner.y));
    let d = dot(q, way) - corner.x + 0.5 * rough(p / 9.0, lamp.salt + 1u);
    if d > 6.0 { return vec3(slope, 0.0); }
    slope += corner.z * inward * way * (0.16 * d * exp(0.5 - 0.625 * d * d) - 0.09 * smoothstep(1.6, -1.6, d));
    // A brittle coating flakes off along the bend, in some places more than in others.
    let jagged = 0.22 * rough(p / 0.8, lamp.salt + 5u) + 0.1 * rough(p / 0.25, lamp.salt + 6u);
    let half = lamp.wear.x * corner.z * (0.13 + 0.22 * rough(p / 3.0, lamp.salt + 7u));
    let gone = clamp((half - abs(d + jagged)) / info.pitch + 0.5, 0.0, 1.0) * clamp(2.0 * half / info.pitch, 0.0, 1.0);
    return vec3(slope, gone);
}

// How far the coating rubbed off along the sides and at the corners.
fn rubbed(p: vec2<f32>) -> f32 {
    let d = max(min(p + info.wide, info.size + info.wide - p), vec2(0.0));
    if min(d.x, d.y) > 4.0 && d.x + d.y > 25.0 { return 0.0; }
    let tip = exp(-(d.x + d.y) / 5.0);
    let side = exp(-min(d.x, d.y) / 0.5) * smoothstep(0.0, 0.7, rough(p / 7.0, lamp.salt + 2u));
    return smoothstep(0.1, 0.9, tip * (1.0 + 0.5 * rough(p / 1.1, lamp.salt + 3u)) + side) * lamp.wear.z;
}

// Hairlines that slid over the coating: how much of a pixel they cover, and how much of the lamp
// they catch. Those that lie across its light catch most.
fn hairlines(p: vec2<f32>) -> vec2<f32> {
    var sum = vec2(0.0);
    for (var i = 0u; f32(i / 4u) < lamp.hairlines; i++) {
        let more = i / 4u;
        let k = i % 4u;
        let size = array(64.0, 40.0, 40.0, 25.0)[k];
        let c = cell(p, size, f32(3u + k + 9u * more));
        let salt = lamp.salt + 40u + 5u * k + 200u * more;
        if chance(c.id, salt) > lamp.hairlines - f32(more) { continue; }
        let own = vec3(chance(c.id, salt + 1u), chance(c.id, salt + 2u), chance(c.id, salt + 3u));
        let reach = size * (0.16 + 0.2 * own.x);
        // Mostly along the sheet, as it slides in and out of a pile.
        let axis = transpose(c.axes) * (turned(0.4 + 2.2 * (own.y - 0.5)) * vec2(1.0, 0.0));
        let from_it = c.q - size * (0.4 + 0.2 * own.zx);
        let along = dot(from_it, axis);
        if abs(along) > reach { continue; }
        let across = dot(from_it, vec2(-axis.y, axis.x)) + 0.004 * (own.z - 0.5) * along * along;
        let cover = thin(abs(across), (0.022 + 0.03 * own.z) * coarser(more)) * smoothstep(reach, 0.55 * reach, abs(along))
            * (0.55 + 0.45 * rough(vec2(along / 2.0, 90.0 * own.x), salt + 4u));
        let on_sheet = c.axes * vec2(-axis.y, axis.x);
        let facing = dot(on_sheet, lamp.to_lamp);
        sum += cover * vec2(1.0, facing * facing);
    }
    return min(sum, vec2(1.0));
}

fn add_sheet(at: Spot, below: Stack) -> Stack {
    var stack = below;
    if at.cover <= 0.0 { return stack; }
    let to_lamp = lamp.to_lamp;
    let px = info.pitch;
    var worn = vec3(0.0);
    var tint = vec3(1.0);
    var shine = 0.0;
    var rim = 0.0;
    if lamp.wear.w > 0.0 {
        worn = carried(at.p);
        tint = mix(tint, vec3(0.80, 0.765, 0.69), 0.75 * rubbed(at.p));
        if at.depth < 3.0 {
            // The rim catches the lamp on one side, and loses it on the other.
            let from_ = vec2<f32>(at.point);
            let step_ = RIM / px * to_lamp;
            rim = 0.16 * max(at.cover - there(from_ + step_), 0.0) - 0.2 * max(at.cover - there(from_ - step_), 0.0);
        }
    }
    if lamp.hairlines > 0.0 {
        let line = hairlines(at.p);
        shine += lamp.touch.z * line.y;
        tint *= 1.0 - 0.24 * line.x;
    }
    let relief = 1.0 + at.made.z - 0.4 * dot(at.made.xy, lamp.touch.x * to_lamp - LAMP) - 0.4 * lamp.touch.x * dot(worn.xy, to_lamp);
    let slope = at.made.xy + worn.xy;
    let miss = slope + 0.468 * to_lamp;
    let rough_ = at.optics.x;
    shine += min(at.optics.y * exp(-dot(miss, miss) / rough_) / rough_, 0.5) + at.optics.z;
    // The window behind the lamp. Every slope moves its reflection, and roughness blurs it.
    if at.optics.w > 0.0 {
        let from_it = (at.e - 0.5 * info.size - 95.0 * lamp.scale * to_lamp) * vec2(0.8, 1.0) / (1000.0 * lamp.scale);
        let width = WINDOW * WINDOW + rough_;
        let seen = from_it + slope;
        shine += at.optics.w * MIRRORED * WINDOW / sqrt(width) * exp(-dot(seen, seen) / width);
    }
    // Fibres catch the light even where the cloth itself is dark, most of all if they face it.
    shine += lamp.touch.y * clamp(1.0 - 2.0 * dot(slope, to_lamp), 0.0, 2.0);

    let light = mix(vec3(1.0), max(relief + rim, 0.0) * tint * (at.room + at.strength * at.key), lamp.share);
    shine *= lamp.share;
    let bare = max(at.state.y, worn.z);
    stack.scale = at.cover * (1.0 - bare) * light;
    stack.cover = mix(stack.cover, 1.0, at.cover);
    stack.add = mix(stack.add, bare * lamp.core.rgb * light + at.strength * shine * lamp.key.rgb, at.cover);
    return stack;
}
