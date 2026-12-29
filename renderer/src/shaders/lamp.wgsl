// A warm lamp beside the print, and what the layers of the scene share. It comes after wear.wgsl,
// whose numbers and noise it uses, and before even.wgsl or uneven.wgsl and the layers; see layers.rs.
//
// A layer only scales the light of the picture and adds to it, so it does not depend on the
// picture, and other sliders don't pay for it. lit.wgsl puts both on the print. Lengths are in
// millimetres.

struct Lamp {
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
    // How much of this light there is on the sheet.
    share: f32,
    // How far the image goes on beside the sheet.
    margin: f32,
}

@group(0) @binding(5) var<uniform> lamp: Lamp;
@group(0) @binding(6) var bent_sheet: texture_2d<f32>;
@group(0) @binding(7) var left: texture_2d<f32>;
// What the light of the picture is multiplied with, and its coating.
@group(0) @binding(8) var scaled: texture_storage_2d<rgba16float, write>;
// Light to add, and how much of the pixel anything covers.
@group(0) @binding(9) var added: texture_storage_2d<rgba16float, write>;
// How dark the shadow is where nothing does.
@group(0) @binding(11) var shaded: texture_storage_2d<rgba8unorm, write>;

// Share of the light that comes from the lamp.
const SHARE = 0.711;


fn sheet_corner(p: vec2<f32>) -> vec2<f32> { return step(0.5 * info.size, p); }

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

// A pixel, for every layer.
struct Spot {
    point: vec2<i32>,
    // Its place from the corner of the picture, and on the sheet, which lies a little askew.
    e: vec2<f32>,
    p: vec2<f32>,
    // The slope, shade and coating of the sheet, and what wear.wgsl left of it.
    made: vec4<f32>,
    state: vec4<f32>,
    // How much of the pixel the sheet covers, and how far inside its uncut sides it is.
    cover: f32,
    depth: f32,
    // The light of the lamp here, as a share of the usual, and the light of the lamp and the room.
    strength: f32,
    key: vec3<f32>,
    room: vec3<f32>,
    // The surface, as in Lamp.
    optics: vec4<f32>,
}

// What the light of the picture is multiplied with, and what is added to it. Both are only for the
// share of the pixel that is covered. The rest is clear, but for a shadow.
struct Stack {
    scale: vec3<f32>,
    add: vec3<f32>,
    cover: f32,
    shade: f32,
}

@compute @workgroup_size(8, 8)
fn shine(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= textureDimensions(scaled)) { return; }
    let point = vec2<i32>(id.xy);
    let e = (vec2<f32>(info.origin + point) + 0.5) * info.pitch;
    // The light belongs to the pixel, and the sheet to the place that shows there.
    let p = on_sheet(e + shifted(point).xy);
    let made = textureLoad(bent_sheet, point, 0);
    let state = textureLoad(left, point, 0);
    let key = SHARE * lamp.key.rgb;
    let room = (1.0 - SHARE) * 0.909 * lamp.room.rgb;
    // Brightest at the side next to the lamp. The eye evens out much of the rest.
    let away = e - lamp.place;
    let pool = 1.16 * pow(lamp.closest / (dot(away, away) + lamp.high * lamp.high), 0.62);
    let depth = inside(p, vec2(-info.wide), info.size + info.wide, 0.3);
    let at = Spot(point, e, p, made, state, state.x, depth, mix(1.0, pool, 0.65), key, room, optics_at(point));
    let stack = stacked(at);
    textureStore(scaled, point, vec4(stack.scale, made.w));
    textureStore(added, point, vec4(stack.add, stack.cover));
    textureStore(shaded, point, vec4(stack.shade, 0.0, 0.0, 1.0));
}
