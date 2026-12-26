// A warm lamp beside the print, the shadow of the sheet on the table, and the dust and marks of a
// print that was carried around. It comes after wear.wgsl, whose numbers and noise it uses.
//
// All of this only scales the light of the picture and adds to it, so it does not depend on the
// picture, and other sliders don't pay for it. lit.wgsl puts it on the print. Lengths are in
// millimetres.

struct Lamp {
    ground: vec4<f32>,
    core: vec4<f32>,
    key: vec4<f32>,
    room: vec4<f32>,
    // Roughness, sheen and mirrored room of the print, and the mirror of the material.
    optics: vec4<f32>,
    // How strongly the lamp shades slopes, compared with that of the makers of sheets. Light from
    // fibres that stand out, the glint of hairlines, and how deep dust sinks in.
    touch: vec4<f32>,
    // Cracks, waves and rubbed sides, and whether the sheet is stiff.
    wear: vec4<f32>,
    // Top left, top right, low left and low right: how far from the corner it is bent, in which
    // direction, how much, and how high it stands.
    corners: array<vec4<f32>, 4>,
    to_lamp: vec2<f32>,
    place: vec2<f32>,
    high: f32,
    closest: f32,
    lift: f32,
    dust: f32,
    lint: f32,
    hairlines: f32,
    scale: f32,
    turn: f32,
    salt: u32,
}

@group(0) @binding(5) var<uniform> lamp: Lamp;
@group(0) @binding(6) var bent_sheet: texture_2d<f32>;
@group(0) @binding(7) var left: texture_2d<f32>;
// What the light of the picture is multiplied with, and its coating.
@group(0) @binding(8) var scaled: texture_storage_2d<rgba16float, write>;
// Light to add, and how much of the sheet is there.
@group(0) @binding(9) var added: texture_storage_2d<rgba16float, write>;

// Share of the light that comes from the lamp.
const SHARE = 0.711;
// The window that a smooth sheet mirrors: half its width as a slope, and its light.
const WINDOW = 0.055;
const MIRRORED = 0.075;
// Thickness of the cut edge as it is seen from a little below.
const CUT = vec2(0.064, 0.19);
const RIM = 0.45;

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

fn sheet_corner(p: vec2<f32>) -> vec2<f32> { return step(0.5 * info.size, p); }

// How high the sheet stands above the table at a place.
fn stands(p: vec2<f32>) -> f32 {
    let half = 0.5 * info.size + info.wide;
    let n = abs(clamp((p - 0.5 * info.size) / half, vec2(-1.0), vec2(1.0)));
    let side = sheet_corner(p);
    let own = lamp.corners[u32(side.x + 2.0 * side.y)].w;
    let corner = pow(n.x * n.y, 5.0) * own;
    return lamp.lift * (0.35 + 0.35 * rough(p / 60.0, lamp.salt) + 1.5 * corner);
}

// The cover of the sheet beside a pixel.
fn there(at: vec2<f32>) -> f32 {
    let last = vec2<i32>(textureDimensions(left)) - 1;
    let low = floor(at);
    let t = at - low;
    let i = vec2<i32>(low);
    let a = textureLoad(left, clamp(i, vec2(0), last), 0).x;
    let b = textureLoad(left, clamp(i + vec2(1, 0), vec2(0), last), 0).x;
    let c = textureLoad(left, clamp(i + vec2(0, 1), vec2(0), last), 0).x;
    let d = textureLoad(left, clamp(i + vec2(1, 1), vec2(0), last), 0).x;
    return mix(mix(a, b, t.x), mix(c, d, t.x), t.y);
}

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

struct Cell {
    // From its corner, in millimetres.
    q: vec2<f32>,
    id: vec2<i32>,
    // The axes of the grid on the sheet.
    axes: mat2x2<f32>,
}

// Things lie in cells of a grid, each inside its own, so a pixel looks at only one. Every grid is
// turned in its own way, so that none shows.
fn cell(p: vec2<f32>, size: f32, layer: f32) -> Cell {
    let axes = turned(lamp.turn + 2.4 * layer);
    let at = transpose(axes) * p;
    let id = floor(at / size);
    return Cell(at - id * size, vec2<i32>(id), axes);
}

// How much of a pixel a thin line or a small disc covers, `d` from its middle.
fn thin(d: f32, half: f32) -> f32 {
    let px = info.pitch;
    return clamp((half - d) / px + 0.5, 0.0, 1.0) * min(1.0, 2.0 * half / px);
}

// What a slider adds is larger, or more of it would hardly show.
fn coarser(more: u32) -> f32 { return 1.0 + 0.3 * f32(more); }

// One speck of a grid of cells, if there is one here: its cover, and how pale it is.
fn speck_at(p: vec2<f32>, k: u32, often: f32, more: u32) -> vec2<f32> {
    let size = select(3.4, 9.0, k == 1u);
    let c = cell(p, size, f32(k + 9u * more));
    let salt = lamp.salt + 10u + 4u * k + 200u * more;
    // It gathers in some places.
    if chance(c.id, salt + 1u) > often * (0.55 + 0.5 * rough(vec2<f32>(c.id) * size / 45.0, salt)) { return vec2(0.0); }
    let own = vec2(chance(c.id, salt + 2u), chance(c.id, salt + 3u));
    let radius = select(0.07, 0.17, k == 1u) * (0.5 + 1.4 * own.x * own.x) * coarser(more);
    var d = c.q - size * (0.12 + 0.76 * own);
    if dot(d, d) > 1.0 { return vec2(0.0); }
    // No speck is round.
    let place = c.q / radius;
    d += 0.45 * radius * vec2(rough(place, salt), rough(place, salt + 1u));
    return vec2(thin(length(d), radius), 0.55 + 0.45 * own.y);
}

// The same for a hair, which is an arc that wavers.
fn hair_at(p: vec2<f32>, often: f32, more: u32) -> vec2<f32> {
    let c = cell(p, 34.0, f32(2u + 9u * more));
    let salt = lamp.salt + 20u + 200u * more;
    if chance(c.id, salt) > often { return vec2(0.0); }
    let own = vec3(chance(c.id, salt + 1u), chance(c.id, salt + 2u), chance(c.id, salt + 3u));
    var q = transpose(turned(TAU * own.x)) * (c.q - 34.0 * (0.18 + 0.64 * own.zy));
    if dot(q, q) > 36.0 { return vec2(0.0); }
    let radius = 2.2 + 7.0 * own.y;
    let reach = min(1.3, (1.5 + 3.0 * own.z) / radius);
    q += 0.22 * vec2(rough(q / 1.3, salt + 4u + u32(64.0 * own.x)), rough(q / 1.3, salt + 99u + u32(64.0 * own.y)));
    q.y += radius;
    let half = (0.03 + 0.025 * own.x) * coarser(more);
    let cover = thin(abs(length(q) - radius), half) * smoothstep(reach, reach - 0.06, abs(atan2(q.x, q.y)));
    return vec2(cover, select(0.05, 0.95, chance(c.id, salt + 5u) > 0.45));
}

// The cover of dust and lint, and how pale it is. A slider for more of it adds grids, so what was
// there stays in its place.
fn fluff(p: vec2<f32>) -> vec2<f32> {
    var found = vec2(0.0, 0.8);
    for (var more = 0u; f32(more) < max(lamp.dust, lamp.lint); more++) {
        for (var k = 0u; k < 2u; k++) {
            let speck = speck_at(p, k, min(lamp.dust - f32(more), 1.0), more);
            if speck.x > found.x { found = speck; }
        }
        let hair = hair_at(p, lamp.lint - f32(more), more);
        if hair.x > found.x { found = hair; }
    }
    return found;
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

@compute @workgroup_size(8, 8)
fn shine(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= textureDimensions(scaled)) { return; }
    let point = vec2<i32>(id.xy);
    let px = info.pitch;
    let e = (vec2<f32>(info.origin + point) + 0.5) * px;
    let p = on_sheet(e);
    let made = textureLoad(bent_sheet, point, 0);
    let state = textureLoad(left, point, 0);
    let cover = state.x;
    let to_lamp = lamp.to_lamp;
    let key = SHARE * lamp.key.rgb;
    let room = (1.0 - SHARE) * 0.909 * lamp.room.rgb;

    // Brightest at the side next to the lamp. The eye evens out much of the rest.
    let away = e - lamp.place;
    let pool = 1.16 * pow(lamp.closest / (dot(away, away) + lamp.high * lamp.high), 0.62);
    let strength = mix(1.0, pool, 0.65);

    var scale = vec3(0.0);
    var add = vec3(0.0);
    // How far inside the uncut sheet it is.
    let depth = inside(p, vec2(-info.wide), info.size + info.wide, 0.3);
    if cover < 1.0 {
        // The table, dark where the sheet touches it, and with a wide, pale shadow where it stands off.
        let high = stands(p) + 0.125;
        var near = state.z / 0.36;
        if lamp.wear.w > 0.0 && depth > -4.0 { near = max(near, smoothstep(-0.8, 0.8, within_sheet(p + 0.48 * to_lamp))); }
        near = min(near, 1.0);
        var wide = blurred_sheet(p + 2.49 * high * to_lamp, 1.0 + 3.4 * high);
        // A tear is narrow, so more light gets into it from its ends.
        wide = mix(wide, 0.8 * near, smoothstep(0.0, 6.0, depth));
        let halo = blurred_sheet(p, 5.0 + 3.0 * high) * (1.0 - 0.5 * smoothstep(0.0, 6.0, depth));
        let direct = 1.0 - 0.85 * max(0.75 * near, 0.95 * wide);
        let open = 1.0 - 0.85 * (0.34 * near + 0.38 * halo);
        add = lamp.ground.rgb * (room * open + key * direct * strength);
        if lamp.wear.w > 0.0 && depth > -4.0 {
            // The cut side of the sheet.
            let at = vec2<f32>(point);
            let wall = max(there(at - CUT / px), there(at - 0.5 * CUT / px)) * (1.0 - cover);
            let facing = clamp(0.78 + 0.34 * dot(to_lamp, normalize(CUT)), 0.3, 1.1);
            add = mix(add, lamp.core.rgb * facing * (0.4 * lamp.room.rgb + 0.6 * strength * lamp.key.rgb), wall);
        }
    }
    if cover > 0.0 {
        var worn = vec3(0.0);
        var tint = vec3(1.0);
        var shine = 0.0;
        var rim = 0.0;
        if lamp.wear.w > 0.0 {
            worn = carried(p);
            tint = mix(tint, vec3(0.80, 0.765, 0.69), 0.75 * rubbed(p));
            if depth < 3.0 {
                // The rim catches the lamp on one side, and loses it on the other.
                let at = vec2<f32>(point);
                let step_ = RIM / px * to_lamp;
                rim = 0.16 * max(cover - there(at + step_), 0.0) - 0.2 * max(cover - there(at - step_), 0.0);
            }
        }
        if lamp.hairlines > 0.0 {
            let line = hairlines(p);
            shine += lamp.touch.z * line.y;
            tint *= 1.0 - 0.24 * line.x;
        }
        let relief = 1.0 + made.z - 0.4 * dot(made.xy, lamp.touch.x * to_lamp - LAMP) - 0.4 * lamp.touch.x * dot(worn.xy, to_lamp);
        let slope = made.xy + worn.xy;
        let miss = slope + 0.468 * to_lamp;
        let rough_ = lamp.optics.x;
        shine += min(lamp.optics.y * exp(-dot(miss, miss) / rough_) / rough_, 0.5) + lamp.optics.z;
        // The window behind the lamp. Every slope moves its reflection, and roughness blurs it.
        if lamp.optics.w > 0.0 {
            let from_it = (e - 0.5 * info.size - 95.0 * lamp.scale * to_lamp) * vec2(0.8, 1.0) / (1000.0 * lamp.scale);
            let width = WINDOW * WINDOW + rough_;
            let seen = from_it + slope;
            shine += lamp.optics.w * MIRRORED * WINDOW / sqrt(width) * exp(-dot(seen, seen) / width);
        }
        // Fibres catch the light even where the cloth itself is dark, most of all if they face it.
        shine += lamp.touch.y * clamp(1.0 - 2.0 * dot(slope, to_lamp), 0.0, 2.0);

        let light = max(relief + rim, 0.0) * tint * (room + strength * key);
        let bare = max(state.y, worn.z);
        scale = cover * (1.0 - bare) * light;
        add = mix(add, bare * lamp.core.rgb * light + strength * shine * lamp.key.rgb, cover);
    }

    // Dust lies on both, and throws small shadows.
    let speck = fluff(e);
    let shade = 1.0 - (0.41 - 0.6 * lamp.touch.w * cover) * fluff(e + 0.16 * to_lamp).x * (1.0 - speck.x);
    // Between threads, it is half hidden and hardly throws a shadow.
    let there_ = (0.88 - lamp.touch.w * cover) * speck.x;
    let dust = mix(vec3(0.05, 0.045, 0.04), vec3(0.74, 0.72, 0.68), speck.y) * (0.39 + 0.73 * (room + strength * key));
    scale *= shade * (1.0 - there_);
    add = mix(add * shade, dust, there_);
    textureStore(scaled, point, vec4(scale, made.w));
    textureStore(added, point, vec4(add, cover));
}
