//! Springs and scrolling.

#[derive(Clone, Copy, Debug)]
pub struct Spring {
    pub value: f32,
    velocity: f32,
    pub target: f32,
    damping: f32,
    stiffness: f32,
}

impl Spring {
    pub fn new(value: f32, damping: f32, stiffness: f32) -> Self {
        Self {
            value,
            velocity: 0.0,
            target: value,
            damping,
            stiffness,
        }
    }

    pub fn jump(&mut self, value: f32) {
        self.value = value;
        self.target = value;
        self.velocity = 0.0;
    }

    /// Moves to the target from a finger that lifted at this speed.
    pub fn throw(&mut self, velocity: f32, target: f32) {
        self.velocity = velocity;
        self.target = target;
    }

    /// `small` is a distance too short to see.
    pub fn step(&mut self, seconds: f32, small: f32) {
        const STEP: f32 = 0.001;
        for _ in 0..(seconds / STEP).ceil() as u32 {
            let pull = self.stiffness * (self.target - self.value);
            let drag = 2.0 * self.damping * self.stiffness.sqrt() * self.velocity;
            self.velocity += (pull - drag) * STEP;
            self.value += self.velocity * STEP;
        }
        if (self.target - self.value).abs() < small && self.velocity.abs() < 20.0 * small {
            self.jump(self.target);
        }
    }

    pub fn moving(&self) -> bool {
        self.value != self.target
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Scroll {
    pub offset: f32,
    velocity: f32,
    /// The largest offset.
    pub limit: f32,
    /// Whether it glides back to the start.
    rising: bool,
}

impl Scroll {
    pub fn drag(&mut self, delta: f32, seconds: f32) {
        self.rising = false;
        self.offset = (self.offset - delta).clamp(0.0, self.limit);
        let speed = -delta / seconds.max(0.001);
        self.velocity = 0.6 * speed + 0.4 * self.velocity;
    }

    pub fn hold(&mut self) {
        self.velocity = 0.0;
        self.rising = false;
    }

    /// Glides to the start, from at most this far away.
    pub fn rise(&mut self, from: f32) {
        self.hold();
        self.offset = self.offset.min(from);
        self.rising = self.offset > 0.0;
    }

    pub fn step(&mut self, seconds: f32, small: f32) {
        if self.rising {
            self.offset *= (-10.0 * seconds).exp();
            if self.offset < 4.0 * small {
                self.offset = 0.0;
                self.rising = false;
            }
            return;
        }
        if self.velocity == 0.0 {
            // The limit may still be unknown, and the layout keeps to it.
            return;
        }
        self.offset = (self.offset + self.velocity * seconds).clamp(0.0, self.limit);
        self.velocity *= (-3.0 * seconds).exp();
        if self.velocity.abs() < 20.0 * small || self.offset == 0.0 || self.offset == self.limit {
            self.velocity = 0.0;
        }
    }

    pub fn moving(&self) -> bool {
        self.velocity != 0.0 || self.rising
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn springs_and_flings_come_to_rest() {
        let mut spring = Spring::new(0.0, 0.8, 500.0);
        spring.target = 100.0;
        let mut scroll = Scroll {
            limit: 5000.0,
            ..Default::default()
        };
        scroll.drag(-30.0, 0.008);
        for _ in 0..600 {
            spring.step(0.008, 0.1);
            scroll.step(0.008, 0.1);
        }
        assert!(!spring.moving() && spring.value == 100.0);
        assert!(!scroll.moving() && scroll.offset > 500.0);
    }
}
