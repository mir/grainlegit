//! How two pictures differ.

use serde_json::{Value, json};

/// Both are RGB. Returns what to say about it, and a picture of the differences, unless there are
/// none.
pub fn between(before: &[u8], after: &[u8], width: u32) -> Option<(Value, Vec<u8>)> {
    let width = width as usize;
    if before.len() != after.len() {
        let rows = |bytes: &[u8]| bytes.len() / 3 / width;
        let said = json!({ "rows": [rows(before), rows(after)] });
        return Some((said, Vec::new()));
    }
    let (before, after) = (before.as_chunks::<3>().0, after.as_chunks::<3>().0);
    let apart = |(a, b): (&[u8; 3], &[u8; 3])| (0..3).map(|c| a[c].abs_diff(b[c])).max();
    let apart: Vec<u8> = before.iter().zip(after).filter_map(apart).collect();
    let (mut count, mut sum, mut worst) = (0_u64, 0_u64, 0);
    let (mut least, mut most) = ([usize::MAX; 2], [0; 2]);
    for (index, &value) in apart.iter().enumerate().filter(|(_, value)| **value > 0) {
        count += 1;
        sum += u64::from(value);
        if value > apart[worst] {
            worst = index;
        }
        for (axis, at) in [index % width, index / width].into_iter().enumerate() {
            least[axis] = least[axis].min(at);
            most[axis] = most[axis].max(at);
        }
    }
    if count == 0 {
        return None;
    }
    let largest = apart[worst];
    let said = json!({
        "share": count as f64 / apart.len() as f64,
        "mean": sum as f64 / count as f64,
        "largest": largest,
        "at": [worst % width, worst / width],
        "before": before[worst],
        "after": after[worst],
        "area": [least, most],
    });
    let drawn = apart
        .iter()
        .flat_map(|&value| [value.saturating_mul(255 / largest); 3]);
    Some((said, drawn.collect()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_changed_pixel_is_found() {
        let before = vec![9; 4 * 5 * 3];
        assert!(between(&before, &before, 4).is_none());
        let mut after = before.clone();
        after[(2 * 4 + 1) * 3 + 2] = 14;
        let (said, drawn) = between(&before, &after, 4).unwrap();
        assert_eq!(said["at"], json!([1, 2]));
        assert_eq!(said["area"], json!([[1, 2], [1, 2]]));
        assert_eq!(
            (&said["largest"], &said["after"]),
            (&json!(5), &json!([9, 9, 14]))
        );
        assert_eq!(drawn.iter().filter(|&&value| value == 255).count(), 3);
        assert_eq!(
            between(&before, &before[12..], 4).unwrap().0["rows"],
            json!([5, 4])
        );
    }
}
