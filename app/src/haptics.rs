//! Click stops for sliders: each one matches something to see, like a step, the default or an end.

/// Vibrations, which Android tunes for the phone and mutes as the user likes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Haptic {
    /// A faint one, for steps that follow each other closely.
    Tick,
    /// For the default value.
    Firm,
    /// For the ends of a slider, where Android has nothing of its own.
    End,
    Confirm,
    Hold,
}

#[derive(Debug, Default)]
pub struct Stops {
    last: Option<i32>,
    ticked: f64,
    at_end: bool,
}

impl Stops {
    /// Forgets the last stop, so that the next one is where a drag starts.
    pub fn reset(&mut self) {
        self.last = None;
        self.at_end = false;
    }

    /// The slider reached `stop` out of `stops` at a time in seconds.
    pub fn step(
        &mut self,
        stop: i32,
        stops: i32,
        default: Option<i32>,
        every_is_firm: bool,
        time: f64,
    ) -> Option<Haptic> {
        // A tick plays for about 50 ms, and closer ones blur into a buzz.
        const GAP: f64 = 0.05;
        let last = self.last.replace(stop)?;
        if last == stop {
            return None;
        }
        if stop <= 0 || stop >= stops {
            return (!std::mem::replace(&mut self.at_end, true)).then_some(Haptic::End);
        }
        self.at_end = false;
        let crossed =
            |default| default != last && (last.min(stop)..=last.max(stop)).contains(&default);
        if every_is_firm || default.is_some_and(crossed) {
            return Some(Haptic::Firm);
        }
        (time - self.ticked >= GAP).then(|| {
            self.ticked = time;
            Haptic::Tick
        })
    }
}

/// For a value from 0 to 1 that moves over a grid with this many cells.
pub fn cross_lines(from: f32, to: f32, cells: usize, neutral: usize) -> Option<Haptic> {
    if from == to {
        return None;
    }
    if to <= 0.0 || to >= 1.0 {
        return (from > 0.0 && from < 1.0).then_some(Haptic::End);
    }
    let [low, high] = [from.min(to), from.max(to)].map(|v| v * cells as f32);
    // Reaching a line counts, and leaving it does not.
    let crossed = |line: usize| {
        let line = line as f32;
        if to > from {
            line > low && line <= high
        } else {
            line >= low && line < high
        }
    };
    let any = (1..cells).any(crossed);
    let firm = (1..cells).contains(&neutral) && crossed(neutral);
    match (firm, any) {
        (true, _) => Some(Haptic::Firm),
        (_, true) => Some(Haptic::Tick),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stops_click_once() {
        let mut stops = Stops::default();
        let mut step = |stop, time| stops.step(stop, 20, Some(10), false, time);
        assert_eq!(step(5, 0.0), None);
        assert_eq!(step(6, 1.0), Some(Haptic::Tick));
        assert_eq!(step(7, 1.01), None);
        assert_eq!(step(12, 1.02), Some(Haptic::Firm));
        assert_eq!(step(20, 1.03), Some(Haptic::End));
        assert_eq!(step(21, 1.04), None);
        assert_eq!(cross_lines(0.4, 0.55, 4, 2), Some(Haptic::Firm));
        assert_eq!(cross_lines(0.5, 0.55, 4, 2), None);
        assert_eq!(cross_lines(0.2, 0.3, 4, 2), Some(Haptic::Tick));
        assert_eq!(cross_lines(0.2, 0.0, 4, 2), Some(Haptic::End));
    }
}
