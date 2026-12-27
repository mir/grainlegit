// For a uniform `info` with the size of the picture, and how the sheet lies under it.

fn on_sheet(e: vec2<f32>) -> vec2<f32> {
    let q = e - 0.5 * info.size;
    return e + info.turn * vec2(q.y, -q.x) + info.moved;
}
