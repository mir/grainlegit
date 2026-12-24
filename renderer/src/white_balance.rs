//! Finds the white balance that makes an area neutral.

/// The sRGB mean of an area, and the gains that make it neutral.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    pub color: [f32; 3],
    pub gains: [f32; 3],
}

/// Takes RGB pixels.
pub fn white_balance(rgb: &[u8]) -> Result<Sample, String> {
    let pixels = rgb.len() / 3;
    if pixels == 0 || rgb.len() % 3 != 0 {
        return Err("Empty white balance sample".into());
    }
    let mut average = [0.0; 3];
    for pixel in rgb.chunks_exact(3) {
        for (sum, &value) in average.iter_mut().zip(pixel) {
            let code = f64::from(value) / 255.0;
            let linear = if code <= 0.04045 {
                code / 12.92
            } else {
                ((code + 0.055) / 1.055).powf(2.4)
            };
            *sum += linear / pixels as f64;
        }
    }
    let [red, green, blue] = average;
    let neutral = 0.2126 * red + 0.7152 * green + 0.0722 * blue;
    if neutral <= 0.003 {
        return Err("Choose a brighter neutral area".into());
    }
    let color = average.map(|v| {
        let code = if v <= 0.0031308 {
            12.92 * v
        } else {
            1.055 * v.powf(1.0 / 2.4) - 0.055
        };
        (code as f32).clamp(0.0, 1.0)
    });
    let gains = average.map(|v| ((neutral / v.max(0.001)) as f32).clamp(0.35, 3.0));
    Ok(Sample { color, gains })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn white_balance_uses_linear_light() {
        let grey = white_balance(&[96, 96, 96, 160, 160, 160]).unwrap();
        assert!((grey.color[0] * 255.0 - 132.9).abs() < 0.3, "{grey:?}");
        assert_eq!(grey.gains, [1.0; 3]);
        let [red, green, blue] = white_balance(&[180, 100, 60]).unwrap().gains;
        assert!(red < 1.0 && green > 1.0 && blue > green);
        assert!(white_balance(&[0, 0, 0]).is_err());
    }
}
