// The way from each pixel to the place of the flat print that shows there; see shifts.rs. It comes
// after moved.wgsl, and before the parts. `soft_moved` and `fine_moved` add up what they do. Lengths
// are in millimetres.
//
// 1. bend:  what is soft, at a grid of nodes that are some pixels apart
// 2. shift: that, read between the nodes, and what is fine, for each pixel

struct Shift {
    size: vec2<f32>,
    origin: vec2<i32>,
    moved: vec2<f32>,
    // Where the eye is, from the corner of the picture, and how high.
    eye: vec2<f32>,
    seed: vec2<u32>,
    salts: vec2<u32>,
    // The first node. They are the same pixels of the print in every tile.
    first: vec2<i32>,
    // Pixels from one node to the next.
    gap: i32,
    turn: f32,
    pitch: f32,
    high: f32,
    hem: f32,
    // How freely the sides move.
    free: f32,
    // 1, or 0 for a print that only gets the light.
    seen: f32,
}

@group(0) @binding(0) var<uniform> info: Shift;
// The way, and the slope for the light on cloth. That is the one of the pixel, which is close enough.
@group(0) @binding(1) var way: texture_storage_2d<rgba16float, write>;
@group(0) @binding(2) var nodes: texture_2d<f32>;

// How far to the side the print shows what is at `e`, seen from the pixel at `from_`.
fn way_to(found: Moved, from_: vec2<f32>) -> vec2<f32> {
    let slant = (info.eye - from_) / info.high;
    // Without a border, there is nothing to show beside the picture, so its sides stay.
    let still = smoothstep(vec2(0.0), vec2(info.hem), min(from_, info.size - from_));
    let free = info.seen * mix(still, vec2(1.0), info.free);
    // The height belongs to the place that shows, not to the pixel. The slope says how high it is there.
    let steep = clamp(1.0 - dot(found.slope, free * slant), 0.5, 2.0);
    let high = (found.high + dot(found.slope, free * found.slide)) / steep;
    return free * (high * slant + found.slide);
}

fn middle_of(pixel: vec2<i32>) -> vec2<f32> { return (vec2<f32>(pixel) + 0.5) * info.pitch; }

@compute @workgroup_size(8, 8)
fn bend(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= textureDimensions(way)) { return; }
    let e = middle_of(info.gap * (info.first + vec2<i32>(id.xy)));
    let found = soft_moved(Place(e, on_sheet(e)));
    textureStore(way, id.xy, vec4(way_to(found, e), found.shade));
}

fn node(at: vec2<i32>) -> vec4<f32> {
    // Without anything soft, there is one empty node.
    return textureLoad(nodes, min(at, vec2<i32>(textureDimensions(nodes)) - 1), 0);
}

@compute @workgroup_size(8, 8)
fn shift(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= textureDimensions(way)) { return; }
    let pixel = info.origin + vec2<i32>(id.xy);
    let from_first = pixel - info.gap * info.first;
    let cell = from_first / info.gap;
    let t = vec2<f32>(from_first - info.gap * cell) / f32(info.gap);
    let soft = mix(mix(node(cell), node(cell + vec2(1, 0)), t.x), mix(node(cell + vec2(0, 1)), node(cell + vec2(1, 1)), t.x), t.y);
    let e = middle_of(pixel);
    let there = e + soft.xy;
    let found = fine_moved(Place(there, on_sheet(there)));
    textureStore(way, id.xy, soft + vec4(way_to(found, e), found.shade));
}
