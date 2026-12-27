// What a part of shift.wgsl gets and gives; see shifts.rs. Lengths are in millimetres.

struct Place {
    // From the corner of the picture, and the same place on the sheet, which lies a little askew.
    e: vec2<f32>,
    p: vec2<f32>,
}

struct Moved {
    // How far the sheet stands above its place there, or below it.
    high: f32,
    // The slope of that.
    slope: vec2<f32>,
    // The slope that the light on cloth shows. Mostly the same, or nothing if wear.wgsl shades it.
    shade: vec2<f32>,
    // How far to the side it lies, for what stretches or pushes it. The picture that shows at a place
    // comes from that far away.
    slide: vec2<f32>,
}

fn both(a: Moved, b: Moved) -> Moved { return Moved(a.high + b.high, a.slope + b.slope, a.shade + b.shade, a.slide + b.slide); }
